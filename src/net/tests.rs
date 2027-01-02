//! The server and its clients, run against each other on a pretend network and a pretend clock.

use crate::net::bot::Skill;
use crate::net::client::Status;
use crate::net::lab::{Game, Peer, demo_setup, spawn, team_setup};
use crate::net::link::Conditions;
use crate::net::proto::{LobbyCommand, PartyPlace, Setup};
use crate::net::round::{Outcome, Pause, Phase};
use crate::net::seats::{SeatKit, test_man};
use crate::net::record::{Change, ClientRecording, ServerRecording};
use crate::sim::{self, Event, Input, MAX_PLAYERS, Side, TICK};

fn setup() -> Setup {
    demo_setup()
}

fn run_key() -> Input {
    Input { run: true, ..Input::default() }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[test]
fn a_client_asks_to_join_and_is_given_a_place() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join(|_| run_key());
    game.run(1.0);
    assert_eq!(game.peers[a].client.status, Status::Connected);
    assert_eq!(game.peers[a].client.slot(), 0);
    assert_eq!(game.server.players(), 1);
    assert!(game.server.sim.players[0].active);
    // The client's copy of the game has them too
    assert!(game.sim_of(a).players[0].active);
    assert!(game.peers[a].client.snapshots > 10);
}

#[test]
fn a_client_that_asks_again_is_not_let_in_twice() {
    let mut game = Game::new(Conditions { loss: 0.6, ..Conditions::broadband() });
    let a = game.join(|_| run_key());
    game.run(10.0);
    assert_eq!(game.peers[a].client.status, Status::Connected);
    assert_eq!(game.server.players(), 1);
    assert_eq!(game.server.sim.players.iter().filter(|p| p.active).count(), 1);
}

#[test]
fn prediction_agrees_with_the_server_when_nothing_goes_wrong() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join(|t| {
        let mut i = Input { forward: (t / 90) % 2 == 0, left: (t / 50) % 3 == 0, run: true, ..Input::default() };
        i.set_look((t as f32 * 0.9) % 360.0, 0.0);
        i
    });
    let mut worst = 0.0f32;
    for _ in 0..600 {
        game.step();
        if game.peers[a].client.snapshots > 5 {
            worst = worst.max(game.peers[a].client.correction);
        }
    }
    // The server was never surprised by what the player did, so it never had to move them
    assert!(worst < 0.001, "the server moved the player by {worst} after prediction");
    // And it was not a standing player: they went somewhere
    assert!(distance(game.me(a), [-300.0, 0.0, -350.0]) > 100.0);
}

#[test]
fn prediction_survives_a_poor_connection() {
    let mut game = Game::new(Conditions::poor());
    let a = game.join(|t| {
        let mut i = Input { forward: (t / 70) % 2 == 0, right: (t / 40) % 3 == 0, run: true, ..Input::default() };
        i.set_look((t as f32 * 0.5) % 360.0, 0.0);
        i
    });
    game.run(30.0);
    // Then the player stops, and the last of the datagrams arrive
    game.peers[a].script = Box::new(|_| run_key());
    game.run(3.0);
    let (mine, theirs) = (game.me(a), game.server_pos(0));
    assert!(distance(mine, theirs) < 1.0, "the client thinks {mine:?} and the server {theirs:?}");
    assert_eq!(game.peers[a].client.status, Status::Connected);
}

#[test]
fn shooting_is_the_servers_to_decide() {
    let mut game = Game::new(Conditions::broadband());
    let a = game.join(|t| Input { fire: t > 60 && t < 140, run: true, ..Input::default() });
    game.run(1.0);
    assert_eq!(game.sim_of(a).players[0].ammo, 30);
    game.run(3.0);
    // The server fired the 18 rounds of a trigger held 80 ticks at 800 a minute and so, as far as anyone can see, did
    // the player
    let fired = 30 - game.server.sim.players[0].ammo;
    assert!((17..=19).contains(&fired), "{fired} rounds fired");
    assert_eq!(game.sim_of(a).players[0].ammo, game.server.sim.players[0].ammo);
    // The bullets hit the wall, and the client heard so
    let hits = game.peers[a].events.iter().filter(|e| matches!(e, Event::BulletHit { .. })).count();
    assert_eq!(hits as u32, fired);
}

#[test]
fn players_see_one_another_move() {
    let mut game = Game::new(Conditions::broadband());
    let a = game.join(|t| Input { forward: t > 30 && t < 130, run: true, ..Input::default() });
    let b = game.join(|_| run_key());
    game.run(0.5);
    // While A runs, B's copy of the game follows along, a little behind
    let slot_a = game.peers[a].client.slot();
    let mut lag = 0.0f32;
    for _ in 0..90 {
        game.step();
        let seen = game.sim_of(b).players[slot_a].player.pos;
        lag = lag.max(distance(seen, game.server_pos(slot_a)));
    }
    assert!(lag > 1.0 && lag < 150.0, "B sees A {lag} units behind at worst");
    // Once A has stopped, B sees them where they are
    game.run(2.0);
    let seen = game.sim_of(b).players[slot_a].player.pos;
    assert!(distance(seen, game.server_pos(slot_a)) < 0.01, "B sees A at {seen:?}, who is at {:?}", game.server_pos(slot_a));
    assert!(distance(seen, [-300.0, 0.0, -350.0]) > 300.0, "A has not gone anywhere");
    assert!(game.sim_of(b).players[game.peers[b].client.slot()].active);
}

/// What the shooter and another man hear of one pull of a burst in a server's game with seats, as the names of the
/// sounds; none without the game's kits
fn burst_heard_by(modern: bool) -> Option<[Vec<String>; 2]> {
    let setup = seated(&["pw_mp5.wpn"], &[])?;
    let mut game = seated_pair(setup, |t| Input { fire: (120..126).contains(&t), ..Input::default() });
    game.run(1.0);
    let slot = game.peers[0].client.slot();
    (game.server.sim.modern_handling, game.server.sim.trigger_rules, game.server.sim.held_auto) = (modern, true, true);
    for peer in &mut game.peers {
        peer.sim.as_mut().unwrap().modern_handling = modern;
    }
    let arms = &mut game.server.sim.players[slot].arms;
    arms.held[arms.current].mode = crate::weapon::Mode::Burst;
    game.run(3.0);
    let fired = game.server.sim.players[slot].arms.held[0].weapon.magazine - game.server.sim.players[slot].ammo;
    assert_eq!(fired, 3, "a burst left, modern {modern}");
    Some([0, 1].map(|peer| {
        let p = &game.peers[peer];
        let sim = p.sim.as_ref().unwrap();
        p.events.iter().filter(|e| matches!(e, Event::Shot { .. })).filter_map(|e| sim.heard_shot(e, p.client.slot(), false)).map(|(n, _)| n).collect()
    }))
}

#[test]
fn a_burst_sounds_once_in_a_servers_game_as_it_does_played_alone() {
    // (the shooter's and another man's, with the original handling and then the modern one)
    let (Some(original), Some(modern)) = (burst_heard_by(false), burst_heard_by(true)) else { return };
    assert_eq!([original, modern], [[["C_sbmp53.wav"]; 2]; 2].map(|men| men.map(|heard| heard.map(String::from).to_vec())));
}

#[test]
fn an_event_is_heard_once_even_when_the_network_loses_and_repeats_datagrams() {
    let mut game = Game::new(Conditions { latency: 0.05, jitter: 0.03, loss: 0.35, duplicate: 0.35, ..Conditions::NONE });
    let a = game.join(|t| match t {
        20 => Input { grenade: true, fire: true, run: true, ..Input::default() },
        // (the grenade is out only once the change to it is over)
        21..=125 => Input { fire: true, run: true, ..Input::default() },
        _ => run_key(),
    });
    game.run(10.0);
    let blasts = game.peers[a].events.iter().filter(|e| matches!(e, Event::Blast { .. })).count();
    let shakes = game.peers[a].events.iter().filter(|e| matches!(e, Event::PlayerBlast { .. })).count();
    assert_eq!((blasts, shakes), (1, 1), "events: {:?}", game.peers[a].events.iter().filter(|e| !matches!(e, Event::Sound { .. })).collect::<Vec<_>>());
}

#[test]
fn a_computer_switched_off_is_dropped_and_its_place_is_free_again() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join(|_| run_key());
    game.run(1.0);
    assert_eq!(game.server.players(), 1);
    game.peers[a].on = false;
    game.run(6.0);
    assert_eq!(game.server.players(), 0);
    assert!(!game.server.sim.players[0].active);
    let b = game.join(|_| run_key());
    game.run(1.0);
    assert_eq!(game.peers[b].client.slot(), 0);
    assert_eq!(game.server.players(), 1);
}

#[test]
fn a_client_that_says_goodbye_is_dropped_at_once() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join(|_| run_key());
    game.run(1.0);
    let peer = &mut game.peers[a];
    peer.client.leave(&mut peer.link);
    game.peers[a].on = false;
    game.run(0.1);
    assert_eq!(game.server.players(), 0);
}

#[test]
fn a_full_game_turns_the_next_player_away() {
    let mut game = Game::new(Conditions::NONE);
    let peers: Vec<usize> = (0..MAX_PLAYERS + 1).map(|_| game.join(|_| run_key())).collect();
    game.run(2.0);
    assert_eq!(game.server.players(), MAX_PLAYERS);
    let refused: Vec<&Peer> = game.peers.iter().filter(|p| matches!(p.client.status, Status::Refused(_))).collect();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].client.status, Status::Refused("the game is full".to_string()));
    let _ = peers;
}

#[test]
fn a_different_build_is_turned_away() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join_with("some other build", |_| run_key());
    game.run(1.0);
    match &game.peers[a].client.status {
        Status::Refused(why) => assert!(why.contains("build"), "{why}"),
        s => panic!("{s:?}"),
    }
    assert_eq!(game.server.players(), 0);
}

#[test]
fn a_server_that_goes_quiet_is_noticed() {
    let mut game = Game::new(Conditions::NONE);
    let a = game.join(|_| run_key());
    game.run(1.0);
    // The server stops hearing from anyone, and so stops answering: pull the plug on its link
    game.net.set_conditions(Conditions { loss: 1.0, ..Conditions::NONE });
    game.run(6.0);
    assert_eq!(game.peers[a].client.status, Status::Lost);
}

#[test]
fn a_full_game_of_busy_players_fits_in_the_datagrams() {
    // FakeLink refuses a datagram over the limit, so this fails if one is ever too big. The throws
    // are 18 ticks apart (they were 7): with the original's 4 s frag fuse, sixteen frags thrown
    // within two seconds are all in the air long enough to split some snapshots, which the next
    // test shows reach the clients in parts
    let mut game = Game::new(Conditions::broadband());
    for i in 0..MAX_PLAYERS {
        game.join(move |t| {
            let mut input = Input {
                forward: (t / 40 + i as u32) % 2 == 0, fire: (t / 25 + i as u32) % 3 == 0,
                grenade: t % 300 == i as u32 * 18, reload: t % 200 == 199, run: true, ..Input::default()
            };
            input.set_look((t as f32 * (1.0 + i as f32 * 0.2)) % 360.0, 0.0);
            input
        });
    }
    game.run(20.0);
    assert_eq!(game.server.players(), MAX_PLAYERS);
    // Snapshots go in one datagram, but for a few in full as players joined
    let split = game.server.snapshots_split;
    assert!(split <= MAX_PLAYERS as u64, "{split} of {} snapshots went in parts", game.server.snapshots_sent);
    // The grenades went off, and everyone heard
    for p in &game.peers {
        assert!(p.events.iter().any(|e| matches!(e, Event::Blast { .. })));
    }
}

#[test]
fn a_snapshot_too_big_for_a_datagram_reaches_the_clients_in_parts() {
    // Everyone throws grenade after grenade, more than one datagram can tell of
    let mut game = Game::with_setup(Conditions::poor(), Setup { grenades: 40, ..setup() });
    // The older, longer fuses keep that many in the air at once
    game.server.sim.blast_rules = false;
    for i in 0..MAX_PLAYERS {
        game.join(move |t| {
            let mut input = Input { grenade: t == 10, fire: t > 90 && t % 6 < 3, ..Input::default() };
            input.set_look(i as f32 * 22.5, 30.0);
            input
        });
    }
    // (this is about the size of a message: the quicker throw puts more grenades in the air at once)
    game.server.sim.throw_motion = false;
    // The most grenades in the air at once, on the server and as each client saw
    let mut most = 0;
    let mut seen = vec![0; MAX_PLAYERS];
    for _ in 0..(6.0 / TICK) as usize {
        game.step();
        most = most.max(game.server.sim.thrown.len());
        for (p, seen) in game.peers.iter().zip(seen.iter_mut()) {
            *seen = (*seen).max(p.sim.as_ref().map_or(0, |s| s.thrown.len()));
        }
    }
    assert!(game.server.snapshots_split > 100, "only {} snapshots went in parts", game.server.snapshots_split);
    assert!(seen.iter().all(|&n| n + 5 >= most), "{most} grenades at most, but the clients saw {seen:?}");
}

/// A server's tape holds the rule flags of the server's own game, not the defaults: a server started with men passing
/// each other off records it off, and one with it on records it on
#[test]
fn a_server_tape_takes_its_rule_flags_from_the_servers_game() {
    for on in [false, true] {
        let mut game = Game::with_setup(Conditions::poor(), team_setup());
        game.server.sim.human_collision = on;
        game.server.sim.fire_select = !on;
        game.server.record();
        let tape = game.server.recording().unwrap();
        assert_eq!(tape.flags.has(crate::recording::RuleFlags::HUMAN_COLLISION), on);
        assert_eq!(tape.start().unwrap().human_collision, on);
        assert_eq!(tape.flags.has(crate::recording::RuleFlags::FIRE_SELECTION), !on);
        assert_eq!(tape.start().unwrap().fire_select, !on);
    }
}

#[test]
fn the_server_aims_for_no_one_whatever_his_client_says() {
    let mut game = Game::new(Conditions::NONE);
    game.server.record();
    game.join(|_| Input { auto: 3, ..run_key() });
    game.run(1.0);
    let tape = game.server.recording().unwrap();
    let ran = tape.ticks.iter().flat_map(|t| &t.inputs).filter(|i| i.run).count();
    assert!(ran > 30, "{ran}");
    assert!(tape.ticks.iter().flat_map(|t| &t.inputs).all(|i| i.auto == 0));
}

/// A match on a poor connection with players coming and going, recorded by the server and by
/// one of the players
fn recorded_match() -> (Game, usize) {
    recorded_match_with(None)
}

/// `recorded_match` with the players' spread going as it did before it went by the way a man moves: for tapes whose
/// rule flags a test takes off, which replay the same only where the match was played without the rule
fn recorded_match_before_gait() -> (Game, usize) {
    recorded_match_with(Some(|sim| (sim.spread_by_gait, sim.motion_clock, sim.falls_hurt, sim.trigger_rules, sim.reload_rules, sim.throw_motion, sim.pace_rules, sim.hands_busy, sim.peek_rules, sim.world.rail_gaps, sim.gesture_arms) = (false, false, false, false, false, false, false, false, false, false, false)))
}

fn recorded_match_with(rules: Option<fn(&mut sim::Sim)>) -> (Game, usize) {
    // A team game, so that the recording has sides to play back too
    let mut game = Game::with_setup(Conditions::poor(), team_setup());
    game.client_rules = rules;
    if let Some(rules) = rules {
        rules(&mut game.server.sim);
    }
    game.server.record();
    game.join_bot(Skill::hard(), 3);
    let watcher = game.join_recorded(|t| {
        let mut i = Input { forward: (t / 90) % 2 == 0, fire: t % 70 < 20, run: true, ..Input::default() };
        i.set_look((t as f32 * 0.7) % 360.0, 0.0);
        i
    });
    game.run(3.0);
    let late = game.join_bot(Skill::normal(), 5);
    game.run(4.0);
    game.peers[late].on = false;
    game.run(8.0);
    game.join_bot(Skill::easy(), 7);
    game.run(5.0);
    (game, watcher)
}

#[test]
fn a_match_recorded_by_the_server_plays_back_the_same() {
    let (game, _) = recorded_match();
    let rec = game.server.recording().unwrap();
    let back = ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
    assert_eq!(back, rec);
    let size = rec.to_bytes().len() as f32 / rec.seconds();
    assert!(size < 1500.0, "{size:.0} bytes a second for four players");
    // Players came and went, and shots were judged against the past
    let changes: usize = rec.ticks.iter().map(|t| t.changes.iter().filter(|c| !matches!(c, Change::Session(_))).count()).sum();
    assert_eq!(changes, 5, "four joins and one leave");
    assert!(rec.ticks.iter().any(|t| t.rewind.iter().any(|&r| r > 5.0)));
    let sim = back.replay().unwrap();
    assert_eq!(sim.checksum(), game.server.sim.checksum());
    assert!(sim.players.iter().any(|p| p.deaths > 0), "nobody died, so the test shows little");
}

#[test]
fn a_server_recording_that_does_not_match_says_where() {
    let (game, _) = recorded_match();
    let mut rec = game.server.recording().unwrap();
    // The watcher turns back for a moment at 9 s
    for t in &mut rec.ticks[540..560] {
        t.inputs[1].forward = !t.inputs[1].forward;
    }
    let Err(err) = rec.replay() else { panic!("it played back the same") };
    let d = err.downcast_ref::<crate::recording::Desync>().expect("a desync");
    assert_eq!(d.tick, 600);
}

#[test]
fn a_player_records_what_they_saw_and_it_plays_back_the_same() {
    let (mut game, watcher) = recorded_match();
    let now = game.steps as f64 * TICK as f64;
    let p = &mut game.peers[watcher];
    p.recorder.as_mut().unwrap().mark(now - 2.0);
    let rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    let back = ClientRecording::from_bytes(&rec.to_bytes()).unwrap();
    // Small enough for a tester to send: about eight megabytes for ten minutes
    let size = rec.to_bytes().len() as f64 / rec.seconds();
    assert!(size < 16000.0, "{size:.0} bytes a second");
    assert_eq!(back, rec);
    assert_eq!(back.marks.len(), 1);
    // One from before the doors' aims were sent holds snapshots this build cannot read: refused
    let mut older = rec.to_bytes();
    assert_eq!(&older[..8], b"RRCLNT\0\x0e");
    older[7] = 8;
    assert!(ClientRecording::from_bytes(&older).is_err());
    let mut frames = Vec::new();
    let sim = back.replay(|_, frame, _, _| frames.push(frame.clone())).unwrap();
    assert_eq!(sim.checksum(), p.sim.as_ref().unwrap().checksum());
    // Every frame as it was shown, the others moving and all
    assert_eq!(frames.len(), p.frames.len());
    assert!(frames == p.frames, "the frames differ");
    assert!(frames.iter().any(|f| f.players.len() >= 3));
}

#[test]
fn the_whole_thing_is_repeatable() {
    let run = || {
        let mut game = Game::new(Conditions::poor());
        let a = game.join(|t| Input { forward: t % 100 < 60, fire: t % 70 < 20, grenade: t == 30, run: true, ..Input::default() });
        game.run(15.0);
        (game.server.sim.checksum(), game.me(a).map(f32::to_bits), game.peers[a].events.len())
    };
    assert_eq!(run(), run());
}

#[test]
fn a_player_shot_dead_is_dead_for_everyone_and_comes_back_where_the_server_says() {
    if crate::test_data_missing() {
        return;
    }
    let mut game = Game::new(Conditions::broadband());
    game.server.sim.pvp = true;
    // The shooter looks along the row the players start in, at the other one's head
    let shooter = game.join(|t| {
        let mut i = Input { fire: t > 30 && t < 40, run: true, ..Input::default() };
        i.set_look(90.0, 0.0);
        i
    });
    // The other stands still until they have been shot, and then tries to walk away
    let target = game.join(|t| Input { forward: t > 60, run: true, ..Input::default() });
    game.run(1.5);
    let (a, b) = (game.peers[shooter].client.slot(), game.peers[target].client.slot());
    assert_eq!(game.server.sim.players[b].deaths, 1, "{:?}", game.server.sim.players.iter().map(|p| (p.player.pos, p.look, p.ammo, p.hp)).collect::<Vec<_>>());
    assert_eq!(game.server.sim.players[a].kills, 1, "a={a} b={b} {:?}", game.server.sim.players.iter().map(|p| (p.kills, p.deaths, p.hp)).collect::<Vec<_>>());
    // Everyone's copy of the game says so, with the fall the server picked from when it began,
    // and the dead player did not walk on in their own
    let fall = game.server.sim.players[b].hit.expect("a fall");
    for peer in [shooter, target] {
        let seen = &game.sim_of(peer).players[b];
        assert!(seen.respawn_at.is_some() && seen.hp == 0.0, "peer {peer}: {:?} {}", seen.respawn_at, seen.hp);
        let hit = seen.hit.expect("a fall");
        assert!(hit.motion == fall.motion && (hit.start - fall.start).abs() < 0.001, "peer {peer}: {hit:?} against {fall:?}");
    }
    assert!(distance(game.me(target), game.server_pos(b)) < 1.0);
    // And everyone was told who killed whom
    for peer in [shooter, target] {
        let told = game.peers[peer].events.iter().filter(|e| matches!(e, Event::Kill { killer: Some(k), victim, .. } if (*k, *victim) == (a, b))).count();
        assert_eq!(told, 1, "peer {peer}");
    }
    game.run(sim::RESPAWN_SECONDS + 1.0);
    let server = &game.server.sim.players[b];
    assert!(server.respawn_at.is_none() && server.hp == sim::PLAYER_HP);
    assert_eq!(game.sim_of(target).players[b].hp, sim::PLAYER_HP);
    assert!(distance(game.me(target), game.server_pos(b)) < 1.0);
    assert_eq!(game.sim_of(shooter).players[a].kills, 1);
}

#[test]
fn a_bot_finds_a_player_standing_in_the_room_and_shoots_them_dead() {
    let mut game = Game::new(Conditions::broadband());
    game.server.sim.pvp = true;
    let bot = game.join_bot(Skill::normal(), 3);
    let target = game.join(|_| run_key());
    game.run(20.0);
    let (a, b) = (game.peers[bot].client.slot(), game.peers[target].client.slot());
    let server = &game.server.sim.players;
    assert!(server[a].kills >= 1 && server[b].deaths >= 1, "kills {} deaths {}", server[a].kills, server[b].deaths);
    // And the target never hurt it back (a bot that misses may still catch itself in its own grenade's blast)
    assert_eq!(server[b].kills, 0);
}

#[test]
fn a_bot_alone_keeps_walking_around_the_room() {
    let mut game = Game::new(Conditions::broadband());
    let bot = game.join_bot(Skill::normal(), 5);
    game.run(1.0);
    let start = game.me(bot);
    let (mut farthest, mut last) = (0.0f32, start);
    let mut still = 0;
    for _ in 0..30 {
        game.run(1.0);
        let here = game.me(bot);
        farthest = farthest.max(distance(here, start));
        if distance(here, last) < 30.0 {
            still += 1;
        }
        last = here;
    }
    assert!(farthest > 300.0, "it stayed within {farthest} of where it began");
    assert!(still <= 3, "it stood still for {still} of 30 seconds");
}

/// The lag meter's figures for a player walking about for ten seconds on a connection like this
fn metered(conditions: Conditions) -> crate::net::meter::Figures {
    let mut game = Game::new(conditions);
    let a = game.join(|t| Input { forward: (t / 60) % 2 == 0, run: true, ..Input::default() });
    for _ in 0..600 {
        game.step();
        let now = game.steps as f64 * TICK as f64;
        game.peers[a].client.view(now);
    }
    game.peers[a].client.meter.figures()
}

#[test]
fn the_lag_meter_reads_a_clean_connection_as_clean() {
    let f = metered(Conditions::NONE);
    // Nothing on the wire, so only the server's input queue and the wait for the next snapshot
    assert!(f.ping < 0.07, "{f:?}");
    assert!(f.jitter < 0.005, "{f:?}");
    assert_eq!(f.loss, 0.0, "{f:?}");
    assert_eq!(f.fixes, 0, "{f:?}");
    assert!(f.bytes_in > 0.0 && f.bytes_out > 0.0, "{f:?}");
}

#[test]
fn the_lag_meter_sees_the_latency_jitter_and_loss_of_a_bad_connection() {
    let clean = metered(Conditions::NONE);
    let f = metered(Conditions { latency: 0.08, jitter: 0.04, loss: 0.08, duplicate: 0.0, ..Conditions::NONE });
    // 80 ms each way, 20 more each way on average from the jitter, and the inputs the server
    // holds back so that a late one does not leave it with nothing (that lag is felt too)
    let added = f.ping - clean.ping;
    assert!((0.2..0.3).contains(&added), "{added} added to the ping: {f:?}");
    assert!((0.005..0.03).contains(&f.jitter), "{f:?}");
    assert!((0.03..0.15).contains(&f.loss), "{f:?}");
    // Other players are shown later than on a clean connection by at least the trip
    assert!(f.view - clean.view > 0.08, "{f:?} against {clean:?}");
}

#[test]
fn a_player_far_away_does_not_slow_the_ones_on_the_lan() {
    // Three players on the LAN with the server, and one over a poor internet connection
    let mut game = Game::new(Conditions::lan());
    let walk = |t: u32| Input { forward: (t / 60) % 2 == 0, run: true, ..Input::default() };
    let lan: Vec<usize> = (0..3).map(|_| game.join(walk)).collect();
    let far = game.join_over(Conditions::poor(), walk);
    for _ in 0..(10.0 / TICK) as usize {
        game.step();
        let now = game.steps as f64 * TICK as f64;
        for p in game.peers.iter_mut() {
            p.client.view(now);
        }
    }
    let far = game.peers[far].client.meter.figures();
    for &p in &lan {
        let f = game.peers[p].client.meter.figures();
        assert!(f.ping < 0.07, "{f:?}");
        assert_eq!(f.fixes, 0, "{f:?}");
        assert!(far.ping > f.ping + 0.2, "{far:?} against {f:?}");
    }
    assert!(far.loss > 0.02, "{far:?}");
}

#[test]
fn others_see_a_dead_player_fall_and_then_appear_where_they_come_back() {
    let mut game = Game::new(Conditions::broadband());
    game.server.sim.pvp = true;
    let bot = game.join_bot(Skill::hard(), 3);
    // Pacing to and fro, so that where they die is never a spawn point
    let target = game.join(|t| Input { forward: (t / 40) % 2 == 0, back: (t / 40) % 2 == 1, ..run_key() });
    let mut last: Option<([f32; 3], bool)> = None;
    let (mut died_at, mut comebacks) = (None, 0);
    for _ in 0..(25.0 / TICK) as usize {
        game.step();
        let now = game.steps as f64 * TICK as f64;
        let slot = game.peers[target].client.slot();
        let view = game.peers[bot].client.view(now);
        let Some(&crate::net::client::Seen { feet: pos, dead, .. }) = view.players.iter().find(|p| p.slot == slot) else { continue };
        match (last, dead.is_some()) {
            (Some((_, false)), true) => died_at = Some(pos),
            (Some((_, true)), false) => {
                // Not standing up where they fell, and not slid there from it
                let fell = died_at.expect("seen to die first");
                assert!(distance(pos, fell) > 1.0, "came back at {pos:?}, where they died");
                assert!((0..MAX_PLAYERS).any(|i| distance(pos, spawn(i)) < 30.0), "came back at {pos:?}, which is no spawn point");
                comebacks += 1;
            }
            (Some((before, false)), false) => assert!(distance(pos, before) < 50.0, "slid from {before:?} to {pos:?}"),
            _ => {}
        }
        last = Some((pos, dead.is_some()));
    }
    assert!(comebacks >= 1, "never seen to die and come back");
}

#[test]
fn the_lab_sees_the_server_agree_with_the_shooter_only_when_it_looks_back() {
    use crate::net::lab::{Tuning, internet, peek_with};
    // The shooter far away, the one they shoot at on the LAN
    let far = internet(0.15);
    let judged = peek_with(Tuning::default(), far, Conditions::lan(), 15.0);
    let now = peek_with(Tuning { lag_compensation: false, ..Tuning::default() }, far, Conditions::lan(), 15.0);
    assert!(judged.holder.shots > 50 && now.holder.shots > 50, "{judged:?}");
    // Judged where the shooter saw them, the hits on screen are hits
    assert!(judged.holder.agreement() > 0.95, "{judged:?}");
    // Judged where they are now, the peeker has moved on from where the shooter saw them
    assert!(now.holder.agreement() < 0.8, "{:?}", now.holder.agreement());
}

#[test]
fn the_one_peeking_sees_first_and_more_so_with_lag() {
    use crate::net::lab::{internet, peek};
    let lan = peek(Conditions::lan(), Conditions::lan(), 12.0);
    let far = peek(Conditions::lan(), internet(0.15), 12.0);
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    assert!(lan.advantage.len() >= 4 && far.advantage.len() >= 4);
    // Even on the LAN: the holder sees the others a little in the past
    assert!(mean(&lan.advantage) > 0.03, "{:?}", lan.advantage);
    assert!(mean(&far.advantage) > mean(&lan.advantage) + 0.05, "{:?} against {:?}", far.advantage, lan.advantage);
    // Shot as the holder saw them, the peeker is sometimes back behind the corner on their own screen
    assert!(far.peeker.behind > 0, "{far:?}");
}

#[test]
fn a_lab_fight_measures_players_on_the_lan_and_far_away() {
    use crate::net::lab::{fight, internet};
    let f = fight(4, 2, internet(0.1), 15.0);
    assert!(f.lan.shots > 0 && f.remote.shots > 0, "{f:?}");
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    // Far away, the news of a shot takes a round trip longer
    assert!(mean(&f.remote.shot_delays) > mean(&f.lan.shot_delays) + 0.08, "{f:?}");
    assert!(f.upload > 1000.0 && f.meters.len() == 6);
}

#[test]
fn a_player_whose_computer_freezes_stops_on_the_server_and_plays_on_after() {
    let mut game = Game::new(Conditions::lan());
    // Running forward and back, the trigger held
    let a = game.join(|t| Input { forward: (t / 60) % 2 == 0, back: (t / 60) % 2 == 1, fire: true, run: true, ..Input::default() });
    game.run(2.2);
    let slot = game.peers[a].client.slot();
    let (before, ammo) = (game.server_pos(slot), game.server.sim.players[slot].ammo + game.server.sim.players[slot].reserve);
    game.peers[a].frozen = Some((2.2, 4.2));
    game.run(1.9);
    // A moment's running and firing, and then nothing
    let moved = distance(game.server_pos(slot), before);
    let fired = ammo - game.server.sim.players[slot].ammo - game.server.sim.players[slot].reserve;
    assert!(moved < 260.0, "ran on {moved} units");
    assert!(fired <= 6, "fired {fired} rounds");
    game.run(2.0);
    assert_eq!(game.peers[a].client.status, Status::Connected);
    let after = game.server_pos(slot);
    game.run(0.5);
    assert!(distance(game.server_pos(slot), after) > 100.0, "not moving again");
}

/// A player walking about on broadband for `seconds`, with a clock that runs at `rate`: their
/// ping at the end, and the fixes to their prediction all along
fn drifting(rate: f64, seconds: f32) -> (f32, u32) {
    let mut game = Game::new(Conditions::broadband());
    let a = game.join(|t| Input { forward: (t / 50) % 2 == 0, right: (t / 70) % 2 == 0, run: true, ..Input::default() });
    game.peers[a].clock = rate;
    let mut fixes = 0;
    for _ in 0..(seconds / TICK) as usize {
        game.step();
        fixes += (game.peers[a].client.correction > 1.0) as u32;
    }
    (game.peers[a].client.meter.figures().ping, fixes)
}

#[test]
fn a_clock_that_runs_fast_does_not_pile_up_inputs_on_the_server() {
    let (true_ping, _) = drifting(1.0, 60.0);
    // A tenth of a millisecond a second fast, for ten minutes, and a clock that is far off
    for (rate, seconds) in [(1.0001, 600.0), (1.005, 60.0), (0.995, 60.0)] {
        let (ping, fixes) = drifting(rate, seconds);
        assert!(ping < true_ping + 0.012, "{ping} against {true_ping} at {rate}");
        assert!(fixes as f32 <= seconds / 10.0, "{fixes} fixes at {rate}");
    }
}

#[test]
fn players_on_wifi_keep_playing_through_its_bursts_and_stalls() {
    use crate::net::lab::fight;
    let f = fight(4, 2, Conditions::wifi(), 240.0);
    assert!(f.remote.shots > 10, "{f:?}");
    // Shots from a held trigger are judged as the shooter would have seen them; what is left is
    // a stall longer than the server looks back, and the shooter's own place mispredicted
    assert!(f.remote.agreement() > 0.9, "{:?}", f.remote.agreement());
    assert!(f.lan.agreement() > 0.97, "{:?}", f.lan.agreement());
}

/// Where a side's players start in the box room
fn starts(side: Side) -> Vec<[f32; 3]> {
    team_setup().bases[side.index()].clone()
}

#[test]
fn players_join_on_alternate_sides_and_start_in_their_own_base() {
    let mut game = Game::with_setup(Conditions::lan(), team_setup());
    for _ in 0..4 {
        game.join(|_| Input::default());
        game.run(0.3);
    }
    game.run(0.5);
    let sides: Vec<Option<Side>> = (0..4).map(|i| game.server.sim.players[i].side).collect();
    assert_eq!(sides, [Some(Side::Blue), Some(Side::Gold), Some(Side::Blue), Some(Side::Gold)]);
    // A side's first two at its base's opposite corners
    for (slot, side, k) in [(0, Side::Blue, 0), (1, Side::Gold, 0), (2, Side::Blue, 1), (3, Side::Gold, 1)] {
        assert!(distance(game.server_pos(slot), starts(side)[k]) < 1.0, "player {slot} at {:?}", game.server_pos(slot));
    }
    // And every client knows who is on which side
    for p in 0..4 {
        let seen: Vec<Option<Side>> = (0..4).map(|i| game.sim_of(p).players[i].side).collect();
        assert_eq!(seen, sides);
    }
}

#[test]
fn a_player_gets_the_side_they_ask_for_unless_it_has_more() {
    let mut game = Game::with_setup(Conditions::lan(), team_setup());
    for side in [Side::Gold, Side::Gold, Side::Gold, Side::Blue] {
        game.join_on(side, |_| Input::default());
        game.run(0.3);
    }
    let sides: Vec<Option<Side>> = (0..4).map(|i| game.server.sim.players[i].side).collect();
    // The second to ask for Gold is turned to Blue, which has fewer; then Gold is level again
    assert_eq!(sides, [Some(Side::Gold), Some(Side::Blue), Some(Side::Gold), Some(Side::Blue)]);
}

#[test]
fn without_friendly_fire_a_side_cannot_hurt_its_own() {
    for friendly_fire in [true, false] {
        let mut game = Game::with_setup(Conditions::lan(), Setup { friendly_fire, ..team_setup() });
        // Two on Blue at their base's opposite corners, one firing at the other's head, and
        // one on Gold so that sides stay even
        let (from, to) = (starts(Side::Blue)[0], starts(Side::Blue)[1]);
        let yaw = (-(to[0] - from[0])).atan2(to[2] - from[2]).to_degrees();
        let shooter = game.join_on(Side::Blue, move |t| {
            let mut i = Input { fire: t > 60 && t < 70, ..Input::default() };
            i.set_look(yaw, 0.0);
            i
        });
        game.run(0.3);
        game.join_on(Side::Gold, |_| Input::default());
        game.run(0.3);
        let target = game.join_on(Side::Blue, |_| Input::default());
        game.run(1.5);
        assert_eq!(game.server.sim.players[game.peers[target].client.slot()].side, Some(Side::Blue));
        let slot = game.peers[target].client.slot();
        let hurt = game.server.sim.players[slot].hp < sim::PLAYER_HP || game.server.sim.players[slot].deaths > 0;
        assert_eq!(hurt, friendly_fire, "friendly fire {friendly_fire}: {:?} shot at {:?}", game.server_pos(game.peers[shooter].client.slot()), game.server_pos(slot));
    }
}

#[test]
fn bots_fight_only_the_other_side() {
    let mut game = Game::with_setup(Conditions::lan(), Setup { friendly_fire: false, reserve: 3000, ..team_setup() });
    for i in 0..4 {
        game.join_bot(crate::net::bot::Skill::hard(), 50 + i);
        game.run(0.2);
    }
    game.run(30.0);
    let side = |i: usize| game.server.sim.players[i].side;
    let kills: Vec<(usize, usize)> = game.peers[0].events.iter()
        .filter_map(|e| match *e { Event::Kill { killer: Some(k), victim, .. } => Some((k, victim)), _ => None }).collect();
    assert!(!kills.is_empty(), "nobody was killed");
    assert!(kills.iter().all(|&(k, v)| side(k) != side(v)), "{kills:?}");
}

/// A client tape from before a body walked against the walls of its own rooms was checked with the old checksum: it replays with
/// that rule off, and one written now with it on; each keeps its own format when written again
#[test]
fn a_client_tape_of_the_old_format_replays_without_the_body_rooms_rule() {
    if crate::test_data_missing() {
        return;
    }
    let (game, watcher) = recorded_match_before_gait();
    let p = &game.peers[watcher];
    let rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    assert_eq!(rec.version, 14);
    let new = ClientRecording::from_bytes(&rec.to_bytes()).unwrap();
    assert!(new.replay(|_, _, _, _| {}).unwrap().body_rooms, "a tape made now keeps the rule");
    // The same tape as the writer of an older format made it: the rule flags (format 11) follow the build
    let as_format = |magic: u8| {
        let mut bytes = rec.to_bytes();
        let at = 8 + 2 + rec.build.len();
        bytes.drain(at..at + 16);
        bytes[7] = magic;
        bytes
    };
    let old = ClientRecording::from_bytes(&as_format(9)).unwrap();
    assert_eq!(old.version, 9);
    assert_eq!(&old.to_bytes()[..8], b"RRCLNT\0\x09", "written again as the old format");
    assert!(!old.replay(|_, _, _, _| {}).unwrap().body_rooms, "an old tape replays with the rule off");
}

/// A client tape holds the rule flags of the client's own game from format 11; one of format 9 or 10 has none, so its game is built
/// with the fire mode and men passing each other off, as the tapes before them were played
#[test]
fn a_client_tape_takes_its_rule_flags_from_the_clients_game_and_formats_9_and_10_have_none() {
    if crate::test_data_missing() {
        return;
    }
    use crate::recording::RuleFlags;
    let (game, watcher) = recorded_match_before_gait();
    let p = &game.peers[watcher];
    let live = p.sim.as_ref().unwrap();
    assert!(live.fire_select && live.human_collision, "the game under test has the rules");
    let rec = p.recorder.as_ref().unwrap().recording(live);
    assert_eq!(rec.flags.bits(), RuleFlags::OBJECT_LINKS | RuleFlags::HOSTAGES_HOLD_BACK | RuleFlags::ESCORT_FOLLOW | RuleFlags::FOLLOWERS_RUN | RuleFlags::MISSION_VERDICTS | RuleFlags::OWN_STATS | RuleFlags::OPERATING_DOOR | RuleFlags::LOST_ENEMY_ZONES | RuleFlags::TERRORIST_CLIMB | RuleFlags::BLAST_SENSES | RuleFlags::HOSTAGE_STRIP_WAYS | RuleFlags::TERRORIST_LEGS | RuleFlags::BLOOM_ON_SPRINT | RuleFlags::SMALL_SOUNDS | RuleFlags::TIMED_GOALS | RuleFlags::FRAG_FRAGMENTS | RuleFlags::FRAG_DOORS | RuleFlags::LADDER_MOTIONS | RuleFlags::VIEWER_RAY | RuleFlags::SQUEEZE_OUT | RuleFlags::TERRORIST_CROSSFIRE | RuleFlags::REAL_FRAGS | RuleFlags::QUIET_RIFLES | RuleFlags::HELD_AUTO | RuleFlags::FIGHT_ON_THE_MOVE | RuleFlags::HUMAN_COLLISION | RuleFlags::FIRE_SELECTION | RuleFlags::GUN_HANDLING | RuleFlags::TERRORIST_PACE | RuleFlags::TAP_GROWTH | RuleFlags::BULLET_SIGHT | RuleFlags::EYE_HEIGHTS | RuleFlags::SOUND_LAYERS | RuleFlags::AIM_REOPENS | RuleFlags::SHOT_THROUGH_GLASS | RuleFlags::DOOR_DESTROYED | RuleFlags::BLAST_RULES | RuleFlags::LAUNCHED_ROUNDS | RuleFlags::RAINBOW_DEATHS | RuleFlags::OBJECT_SHAPES | RuleFlags::LINK_FLOOR | RuleFlags::HOSTAGE_LADDERS | RuleFlags::VEHICLES | RuleFlags::VEHICLE_DAMAGE | RuleFlags::CLIMB_FIRST | RuleFlags::CHARGE_RULES | RuleFlags::FOLLOW_FLOOR | RuleFlags::OBJECTS_BREAK | RuleFlags::MAP_OBJECTS | RuleFlags::LOAD_PACE | RuleFlags::CHOSEN_AMMO | RuleFlags::FILE_STARTS | RuleFlags::OBJECTS_FALL | RuleFlags::STOCK_AI_LEFTOVERS | RuleFlags::HOSTAGE_FRIGHT | RuleFlags::BULLET_STUN | RuleFlags::HOSTAGE_BACKS_OUT | RuleFlags::CLIMB_FRONT | RuleFlags::DOUBLE_DOORS | RuleFlags::TEAM_FOLLOW | RuleFlags::TERRORIST_POSTS | RuleFlags::TEAM_PACE | RuleFlags::HOSTAGE_RETURNS | RuleFlags::STOCK_AI_REST | RuleFlags::ROUND_ROOMS | RuleFlags::BLOOM_BY_SPEED | RuleFlags::THROUGH_PEOPLE | RuleFlags::YIELD_LEGS | RuleFlags::OBJECTIVE_OBJECTS);
    let back = ClientRecording::from_bytes(&rec.to_bytes()).unwrap();
    assert_eq!(back.flags, rec.flags);
    let sim = back.replay(|_, _, _, _| {}).unwrap();
    assert!(sim.fire_select && sim.human_collision);
    assert!(live.team_pace && live.hostage_returns && sim.team_pace && sim.hostage_returns, "the client's game and its playback agree");
    // A tape with the bit clear replays with the rule off
    let clear = ClientRecording { flags: RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION).unwrap(), ..rec.clone() };
    assert!(!ClientRecording::from_bytes(&clear.to_bytes()).unwrap().flags.has(RuleFlags::FIRE_SELECTION));
    // An old format reads as no flags
    for magic in [9u8, 10] {
        let mut bytes = rec.to_bytes();
        let at = 8 + 2 + rec.build.len();
        bytes.drain(at..at + 16);
        bytes[7] = magic;
        let old = ClientRecording::from_bytes(&bytes).unwrap();
        assert_eq!((old.version, old.flags.bits()), (magic, 0));
        let sim = old.replay(|_, _, _, _| {}).unwrap();
        assert!(!sim.fire_select && !sim.human_collision, "format {magic}");
    }
}

/// From format 13 a client tape's rule flags are eight bytes and from 14 sixteen; one of format 12 or 13 reads as before
/// and is written again so
#[test]
fn a_client_tape_of_format_12_or_13_holds_its_own_width_of_rule_flags_and_one_made_now_sixteen_bytes() {
    let (game, watcher) = recorded_match();
    let p = &game.peers[watcher];
    let rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    let at = 8 + 2 + rec.build.len();
    let bytes = rec.to_bytes();
    assert_eq!((bytes[7], bytes[at..at + 16].to_vec()), (14, rec.flags.bits().to_le_bytes().to_vec()));
    for (format, width) in [(13u8, 8usize), (12, 4)] {
        let mut old_bytes = bytes.clone();
        old_bytes.drain(at + width..at + 16);
        old_bytes[7] = format;
        let old = ClientRecording::from_bytes(&old_bytes).unwrap();
        // A narrow word cannot hold the rules past its last bit
        assert_eq!((old.version, old.flags.bits()), (format, rec.flags.bits() & (u128::MAX >> (128 - 8 * width))));
        assert_eq!(old.to_bytes(), old_bytes);
    }
    let mut unknown = bytes.clone();
    unknown[at + 15] = 0x80;
    assert!(ClientRecording::from_bytes(&unknown).unwrap_err().to_string().contains("does not know"));
}

/// A client tape replays with gun handling by its own bit 3, as a server tape does: the live setup has it on, so a tape of format 9 or 10, which has
/// no flags, and one of format 11 with the bit clear must have it taken off
#[test]
fn a_client_tape_replays_with_gun_handling_only_by_its_bit_review() {
    if crate::test_data_missing() {
        return;
    }
    use crate::recording::RuleFlags;
    let (game, watcher) = recorded_match_before_gait();
    let p = &game.peers[watcher];
    let live = p.sim.as_ref().unwrap();
    assert!(live.gun_handling, "the game under test has the rule");
    let rec = p.recorder.as_ref().unwrap().recording(live);
    assert!(rec.flags.has(RuleFlags::GUN_HANDLING));
    assert!(rec.replay(|_, _, _, _| {}).unwrap().gun_handling);
    let clear = ClientRecording { flags: RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION | RuleFlags::FIRE_SELECTION).unwrap(), ..rec.clone() };
    assert!(!clear.replay(|_, _, _, _| {}).unwrap().gun_handling, "format 11 with bit 3 clear");
    for magic in [9u8, 10] {
        let mut bytes = rec.to_bytes();
        let at = 8 + 2 + rec.build.len();
        bytes.drain(at..at + 16);
        bytes[7] = magic;
        let old = ClientRecording::from_bytes(&bytes).unwrap();
        assert!(!old.replay(|_, _, _, _| {}).unwrap().gun_handling, "format {magic}");
    }
}

/// A tape of format 11 made before protocol 33 holds the server's messages stamped 32: a replay reads them (a live client does not)
#[test]
fn a_format_11_tape_with_protocol_32_messages_replays_review() {
    // (a tape of that protocol is from before the spread went by the way of moving, whose marks its messages lack)
    let (game, watcher) = recorded_match_before_gait();
    let p = &game.peers[watcher];
    let mut rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    assert_eq!(rec.version, 14);
    let (mut stamped, mut known) = (0, std::collections::HashMap::new());
    for step in &mut rec.steps {
        for packet in &mut step.received {
            if packet.len() > 2 {
                *packet = crate::net::proto::ToClient::as_before_rounds(packet, &mut known);
                packet[2] = 32;
                stamped += 1;
            }
        }
    }
    assert!(stamped > 0, "the tape holds messages");
    if let Err(e) = rec.replay(|_, _, _, _| {}) {
        panic!("a replay reads the protocol before: {e}");
    }
}

/// A tape of format 10 with a saved lobby call (Ready) holds the call as a packet of the protocol before the fire mode was sent: the
/// file reads, and a live server would still refuse that packet
#[test]
fn a_client_tape_of_format_10_with_a_lobby_call_of_protocol_31_loads() {
    use crate::net::proto::{LobbyCommand, ToServer};
    let (game, watcher) = recorded_match();
    let p = &game.peers[watcher];
    let mut rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    rec.steps.push(crate::net::record::Step { now: 1.0e6, call: crate::net::record::Call::Lobby(LobbyCommand::Ready(true)), received: Vec::new() });
    let mut bytes = rec.to_bytes();
    // As the writer of format 10 made it: no flags, and the call's packet in protocol 31
    let at = 8 + 2 + rec.build.len();
    bytes.drain(at..at + 16);
    bytes[7] = 10;
    let packet = ToServer::Lobby { token: 0, seq: 0, generation: 0, command: LobbyCommand::Ready(true) }.encode();
    let mut old = packet.clone();
    old[2] = 31;
    let place = bytes.windows(packet.len()).position(|w| w == &packet[..]).expect("the call's packet is in the file");
    bytes[place..place + packet.len()].copy_from_slice(&old);
    assert!(ToServer::decode(&old).is_err(), "the packet is the old protocol's");
    let back = ClientRecording::from_bytes(&bytes).expect("the tape loads");
    assert_eq!((back.version, back.flags.bits()), (10, 0));
    assert!(matches!(back.steps.last().map(|s| &s.call), Some(crate::net::record::Call::Lobby(LobbyCommand::Ready(true)))));
}

/// A tape of format 11 or 10 read and written again keeps no newer protocol's lobby call under its old header: format 11 comes out as
/// the current format (its rules and messages read the same), format 10 keeps its format with the call's packet in protocol 31
#[test]
fn an_old_client_tape_written_again_holds_no_lobby_call_of_a_newer_protocol_than_its_format() {
    use crate::net::proto::{LobbyCommand, ToServer};
    let (game, watcher) = recorded_match();
    let p = &game.peers[watcher];
    let mut rec = p.recorder.as_ref().unwrap().recording(p.sim.as_ref().unwrap());
    rec.steps.push(crate::net::record::Step { now: 1.0e6, call: crate::net::record::Call::Lobby(LobbyCommand::Ready(true)), received: Vec::new() });
    let packet = ToServer::Lobby { token: 0, seq: 0, generation: 0, command: LobbyCommand::Ready(true) }.encode();
    let with_packet_of = |bytes: &mut Vec<u8>, protocol: u8| {
        let mut old = packet.clone();
        old[2] = protocol;
        let place = bytes.windows(packet.len()).position(|w| w == &packet[..]).expect("the call's packet is in the file");
        bytes[place..place + packet.len()].copy_from_slice(&old);
        old
    };
    // Format 11, the call in protocol 32: four bytes of rule flags
    let mut bytes = rec.to_bytes();
    let at = 8 + 2 + rec.build.len();
    bytes.drain(at + 4..at + 16);
    bytes[7] = 11;
    with_packet_of(&mut bytes, 32);
    let back = ClientRecording::from_bytes(&bytes).unwrap();
    assert_eq!(back.version, 11);
    let again = back.to_bytes();
    assert_eq!(again[7], 14, "written as the current format");
    assert!(again.windows(packet.len()).any(|w| w == &packet[..]), "its call in the current protocol");
    assert_eq!(ClientRecording::from_bytes(&again).unwrap().version, 14);
    // Format 10, the call in protocol 31
    let mut bytes = rec.to_bytes();
    let at = 8 + 2 + rec.build.len();
    bytes.drain(at..at + 16);
    bytes[7] = 10;
    let old = with_packet_of(&mut bytes, 31);
    let back = ClientRecording::from_bytes(&bytes).unwrap();
    let again = back.to_bytes();
    assert_eq!(again[7], 10);
    assert!(again.windows(old.len()).any(|w| w == &old[..]), "its call in protocol 31, as it was");
    assert!(!again.windows(packet.len()).any(|w| w == &packet[..]));
}

/// Why the old client tapes need the rule off: with a body in the game, the rule changes the checksum from the first tick, before
/// anything has moved
#[test]
fn with_a_body_in_the_game_the_body_rooms_rule_changes_the_checksum_from_the_start() {
    let (map, mission) = ("data/map/CR02/cr02.map", "data/mission/CR02_ASLMed.mdf");
    if !std::path::Path::new(map).exists() || !std::path::Path::new(mission).exists() {
        return;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), mission: Some(mission.to_string()), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).unwrap();
    sim.add_player([30310.0, 32803.0, 35990.0]).unwrap();
    sim.tick(&[Input::default()], TICK);
    assert!(!sim.npcs.is_empty(), "the mission put no one in the game");
    let on = sim.checksum();
    sim.body_rooms = false;
    assert_ne!(on, sim.checksum());
}

/// Two real tapes, recorded by a build from before a body walked against the walls of its own rooms (a client tape of format 9 and
/// a server tape of format 13), on CR02 with a body in the game: they replay exactly on this code. Kept in `data/golden-tapes`
/// (git-ignored, like the game's data). A run given the game data (RR_DATA set) must have both: one missing fails the test;
/// only with no game data does the test say SKIPPED and pass
#[test]
fn real_tapes_made_before_the_body_rooms_rule_replay_exactly_on_this_code() {
    let dir = std::path::Path::new("data/golden-tapes");
    let (client, server) = (dir.join("client-v9.rrc"), dir.join("server-v13.rrs"));
    if !client.is_file() || !server.is_file() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and data/golden-tapes lacks client-v9.rrc or server-v13.rrs: record them with a build of fba7b2d");
        eprintln!("SKIPPED: no game data (RR_DATA unset) and no old tapes in data/golden-tapes (client-v9.rrc, server-v13.rrs)");
        return;
    }
    let rec = ClientRecording::from_bytes(&std::fs::read(&client).unwrap()).unwrap();
    assert_eq!(rec.version, 9);
    let sim = rec.replay(|_, _, _, _| {}).expect("the old client tape no longer replays exactly");
    assert!(!sim.body_rooms, "an old tape replays with the rule off");
    assert!(!sim.npcs.is_empty(), "a body was in the game");
    let rec = ServerRecording::from_bytes(&std::fs::read(&server).unwrap()).unwrap();
    assert_eq!(rec.version, 13);
    rec.replay().expect("the old server tape no longer replays exactly");

    // The negative control: with the rule forced on, the same tapes stop matching at their first checksum (it is the format
    // number that turns the rule off, and nothing else about the newer format makes them fail)
    let desync = |e: anyhow::Error| *e.downcast_ref::<crate::recording::Desync>().unwrap_or_else(|| panic!("not a checksum desync: {e:#}"));
    let mut forced = std::fs::read(&client).unwrap();
    forced[7] = 10;
    let on = ClientRecording::from_bytes(&forced).unwrap();
    let first = on.checks.first().expect("the client tape has checksums").0;
    let d = desync(on.replay(|_, _, _, _| {}).err().expect("the old client tape replayed with the rule on: the tape does not test it"));
    assert_eq!(d.tick, first, "the client tape stopped matching at tick {}, not at its first checksum", d.tick);
    let mut forced = std::fs::read(&server).unwrap();
    forced[7] = 14;
    let on = ServerRecording::from_bytes(&forced).unwrap();
    let first = on.checks.first().expect("the server tape has checksums").0;
    let d = desync(on.replay().err().expect("the old server tape replayed with the rule on: the tape does not test it"));
    assert_eq!(d.tick, first, "the server tape stopped matching at tick {}, not at its first checksum", d.tick);
}

/// The demo room with a ledge 300 up north of z = -100 and a ladder strip up its face, under `ladder_motions`
fn ladder_up_a_ledge(sim: &mut crate::sim::Sim) {
    sim.world.add_wall(-100.0, 300.0, 490.0);
    // (long enough that a man who walks on from the top never comes to its far edge: a fall from there is not the ladder's)
    sim.world.add_room_floor(1, 300.0, -100.0, 5000.0);
    let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-50.0, -100.0], to: [50.0, -100.0], normal: [0.0, -1.0] };
    let world = &sim.world;
    let ladder = crate::ladder::Ladder::from_wall("test", &wall, world.params().height, crate::ladder::StripMotions::fallback(), true, |x, z, y| world.ground_at(x, z, y)).unwrap();
    sim.set_strip_ladders(Some(vec![ladder]));
    sim.set_ladder_walls(true);
    sim.ladder_motions = true;
}

// Online with a delay, the player's own computer climbs as the server does: it is put on the ladder at each snapshot and runs
// the ladder's tick for the keys the server has not used yet. Another player's computer sees the begin and end motions
#[test]
fn a_climber_on_a_slow_line_is_not_thrown_about_on_the_ladder() {
    if crate::ladder::LadderMotions::get(false).is_none() {
        return;
    }
    for lets_go in [false, true] {
        let mut game = Game::with_spawns(Conditions::broadband(), crate::net::lab::demo_setup(), (0..crate::sim::MAX_PLAYERS).map(|i| if i == 0 { [0.0, 0.0, -130.0] } else { [250.0, 0.0, -350.0] }).collect());
        ladder_up_a_ledge(&mut game.server.sim);
        game.client_rules = Some(ladder_up_a_ledge);
        let a = game.join(move |t| {
            let mut input = Input { run: true, use_key: (200..206).contains(&t) || (lets_go && (440..446).contains(&t)), forward: t >= 200 && !(lets_go && t >= 410), ..Input::default() };
            input.set_look(0.0, 0.0);
            input
        });
        // The climber joins first: he is at the first spawn, in slot 0
        game.run(0.5);
        let b = game.join(|_| Input::default());
        let (mut worst, mut mounted_at, mut seen) = (0.0f32, None, std::collections::BTreeSet::new());
        for _ in 0..1100 {
            game.step();
            if game.peers[a].client.snapshots < 5 || game.peers[b].client.snapshots < 5 {
                continue;
            }
            let on = game.sim_of(a).players[0].ladder;
            if on.is_some() && mounted_at.is_none() {
                mounted_at = Some(game.steps);
            }
            // (at the mount he is put at the wall at once, as the original does it)
            if mounted_at.is_some_and(|at| game.steps > at + 6) {
                worst = worst.max(game.peers[a].client.correction);
            }
            if let Some(on) = game.sim_of(b).players[0].ladder {
                seen.insert(match on.phase { crate::ladder::Phase::Begin { .. } => "begin", crate::ladder::Phase::End { .. } => "end", crate::ladder::Phase::StepOff { .. } => "let go", _ => "climb" });
            }
        }
        assert_eq!(game.peers[a].client.slot(), 0);
        assert!(mounted_at.is_some(), "never on it: {:?}", game.server.sim.players[0].player.pos);
        assert!(game.server.sim.players[0].ladder.is_none(), "still on: {:?}", game.server.sim.players[0].ladder);
        assert!(worst < 6.0, "lets go {lets_go}: thrown {worst}");
        assert!(distance(game.me(a), game.server_pos(0)) < 1.0, "{:?} against {:?}", game.me(a), game.server_pos(0));
        assert!(seen.contains("begin") && seen.contains(if lets_go { "let go" } else { "end" }), "the other saw {seen:?}");
    }
}

// A use key still held when the snapshot of the mount comes back is no fresh press to the player's own computer, which
// goes on up as the server does
#[test]
fn a_use_key_held_through_the_mount_is_no_second_press_on_a_slow_line() {
    if crate::ladder::LadderMotions::get(false).is_none() {
        return;
    }
    let mut game = Game::with_spawns(Conditions::broadband(), crate::net::lab::demo_setup(), (0..crate::sim::MAX_PLAYERS).map(|i| if i == 0 { [0.0, 0.0, -130.0] } else { [250.0, 0.0, -350.0] }).collect());
    ladder_up_a_ledge(&mut game.server.sim);
    game.client_rules = Some(ladder_up_a_ledge);
    let a = game.join(|t| {
        let mut input = Input { run: true, use_key: (200..320).contains(&t), ..Input::default() };
        input.set_look(0.0, 0.0);
        input
    });
    let mut on = false;
    for _ in 0..600 {
        game.step();
        if game.peers[a].client.snapshots < 5 {
            continue;
        }
        let ladder = game.sim_of(a).players[0].ladder;
        on |= ladder.is_some();
        assert!(!ladder.is_some_and(|l| matches!(l.phase, crate::ladder::Phase::StepOff { .. })), "let go on his own computer at step {}", game.steps);
    }
    assert!(on && game.server.sim.players[0].ladder.is_some(), "never on it");
}

// The inputs a client plays again take their time on a ladder, and in and after the tick that takes him off it
#[test]
fn replay_time_goes_on_after_the_tick_that_takes_him_off_the_ladder() {
    if crate::ladder::LadderMotions::get(false).is_none() {
        return;
    }
    let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
    ladder_up_a_ledge(&mut sim);
    sim.add_player([0.0, 0.0, -130.0]);
    sim.time = 100.0;
    sim.players[0].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::StepOff { base: [0.0, 0.0, -122.5], start: 0.0 }, lateral: 0.0, going_up: true });
    crate::net::client::replay(&mut sim, 0, &[Input::default(); 3], false);
    assert!(sim.players[0].ladder.is_none(), "still on");
    assert!((sim.time - 100.0 - 3.0 * TICK).abs() < 1e-3, "{} s went by", sim.time - 100.0);
}

// With a delay, the inputs played again must start from the turning rate they started from the first time, or the
// client's crosshair runs wide of the server's bullets
#[test]
fn inputs_played_again_start_from_the_same_turning_rate() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let rules: fn(&mut sim::Sim) = |sim| (sim.modern_handling, sim.tap_growth, sim.bloom_by_speed) = (true, true, true);
    let mut game = Game::new(Conditions { loss: 0.0, jitter: 0.0, ..Conditions::broadband() });
    rules(&mut game.server.sim);
    game.client_rules = Some(rules);
    let sent: Rc<RefCell<Vec<Input>>> = Rc::default();
    let record = sent.clone();
    let a = game.join(move |t| {
        let mut i = Input::default();
        i.set_look(if t > 240 { ((t - 240).min(120) as f32 * 3.0) % 360.0 } else { 0.0 }, 0.0);
        record.borrow_mut().push(i);
        i
    });
    let (mut reference, mut seen, mut worst, mut top) = (sim::aim::Aim::default(), 0, 0.0f32, 0.0f32);
    let gun = sim::aim::MP5K;
    for _ in 0..600 {
        game.step();
        let inputs = sent.borrow();
        for i in &inputs[seen..] {
            let motion = sim::aim::Motion { yaw: i.yaw, pitch: i.pitch, ..Default::default() };
            reference.step_by_speed(&gun, &sim::aim::Handling::MODERN, 1.0, motion, TICK);
        }
        seen = inputs.len();
        if game.peers[a].client.snapshots > 5 {
            let mine = game.sim_of(a).players[0].aim.turn;
            worst = worst.max((mine - reference.turn).abs());
            top = top.max(reference.turn);
        }
    }
    assert!(top > 1.0, "no turn: {top}");
    assert!(worst < 0.01 * top, "the turning rate is out by {worst} of {top}");
}

/// A player of a PC with several: his party, his place there and the side he would like
fn join_from(game: &mut Game, party: u32, place: u8, side: Option<Side>) -> usize {
    let peer = game.join(|_| run_key());
    game.peers[peer].client.come_with(PartyPlace { party, place });
    game.peers[peer].client.ask_side(side);
    game.run(0.3);
    peer
}

fn sides(game: &Game, players: usize) -> Vec<Option<Side>> {
    (0..players).map(|i| game.server.sim.players[i].side).collect()
}

#[test]
fn a_second_player_for_the_same_place_is_refused() {
    let mut game = Game::new(Conditions::lan());
    join_from(&mut game, 7, 1, None);
    let twin = join_from(&mut game, 7, 1, None);
    let other = join_from(&mut game, 8, 1, None);
    assert_eq!(game.peers[twin].client.status, Status::Refused("that place is taken".to_string()));
    assert_eq!(game.peers[other].client.status, Status::Connected, "the same place in another party is free");
    assert_eq!(game.server.place_of(0), Some(PartyPlace { party: 7, place: 1 }));
    assert_eq!((game.server.players(), game.server.place_of(2)), (2, None));
}

#[test]
fn a_party_of_two_joins_one_side_when_others_play() {
    let mut game = Game::with_setup(Conditions::lan(), team_setup());
    game.join_on(Side::Blue, |_| run_key());
    game.run(0.3);
    join_from(&mut game, 7, 0, Some(Side::Gold));
    // Blue is no larger, and he asks for it: he still goes where his party is
    join_from(&mut game, 7, 1, Some(Side::Blue));
    assert_eq!(sides(&game, 3), [Some(Side::Blue), Some(Side::Gold), Some(Side::Gold)]);
}

#[test]
fn one_party_alone_may_play_against_itself() {
    let mut game = Game::with_setup(Conditions::lan(), team_setup());
    for (place, side) in [(0, Side::Gold), (1, Side::Gold), (2, Side::Gold), (3, Side::Blue)] {
        join_from(&mut game, 7, place, Some(side));
    }
    assert_eq!(sides(&game, 4), [Some(Side::Gold), Some(Side::Gold), Some(Side::Gold), Some(Side::Blue)]);
}

#[test]
fn the_game_stands_still_until_all_have_loaded() {
    let mut game = Game::new(Conditions::lan());
    game.server.wait_for(2);
    let a = join_from(&mut game, 7, 0, None);
    let still = game.server.sim.time;
    game.run(1.0);
    assert_eq!(game.server.sim.time, still);
    assert_eq!(game.peers[a].client.status, Status::Connected, "he is told of the game while it waits");
    join_from(&mut game, 7, 1, None);
    game.run(1.0);
    assert!(game.server.sim.time > still + 0.9);
}

#[test]
fn a_hunt_that_goes_on_takes_no_one_more() {
    let mut game = couch_pair();
    let late = join_from(&mut game, 7, 2, None);
    assert_eq!(game.peers[late].client.status, Status::Refused("the hunt has begun".to_string()));
}

#[test]
fn a_player_whose_window_is_gone_no_longer_holds_the_game() {
    let mut game = couch_pair();
    game.peers[1].client.lobby(LobbyCommand::Pause);
    game.run(0.3);
    game.server.gone(1);
    game.run(0.3);
    assert_eq!((game.server.players(), game.server.round().paused), (1, None));
}

#[test]
fn a_game_that_waits_for_a_player_who_never_comes_goes_on_without_him() {
    let mut game = Game::new(Conditions::lan());
    game.server.wait_for(2);
    join_from(&mut game, 7, 0, None);
    game.run(crate::net::server::LOAD_TIMEOUT + 1.0);
    assert!(game.server.sim.time > 0.0);
}

#[test]
fn a_recording_of_a_game_that_waited_plays_back() {
    let mut game = Game::new(Conditions::lan());
    game.server.record();
    game.server.wait_for(2);
    join_from(&mut game, 7, 0, None);
    game.run(0.5);
    join_from(&mut game, 7, 1, None);
    game.run(1.0);
    let rec = game.server.recording().unwrap();
    assert!(rec.seconds() < 2.0, "only what was played is on it");
    assert_eq!(rec.replay().unwrap().checksum(), game.server.sim.checksum());
}

/// A game of two players who each lead a team of the plan, in its places, with these guns and this gear
fn seated(guns: &[&str], gear: &[(&str, u32)]) -> Option<Setup> {
    let kit = std::path::Path::new("data/kit");
    if guns.iter().chain(gear.iter().map(|(f, _)| f)).any(|f| !kit.join(f).exists()) {
        return None;
    }
    let seat = |k: usize| SeatKit { team: k as u32 + 1, man: test_man(["Ann", "Bob"][k], guns, gear), at: [400.0 * k as f32, 0.0, -400.0], yaw: 0.0 };
    Some(Setup { seats: vec![seat(0), seat(1)], pvp: false, ..setup() })
}

/// Two players of one PC in a game with seats: the first plays by `script`, and the other stands
fn seated_pair(setup: Setup, script: impl FnMut(u32) -> Input + 'static) -> Game {
    let mut game = Game::with_setup(Conditions::lan(), setup);
    let a = game.join(script);
    game.peers[a].client.come_with(PartyPlace { party: 7, place: 0 });
    let b = game.join(|_| run_key());
    game.peers[b].client.come_with(PartyPlace { party: 7, place: 1 });
    game
}

#[test]
fn each_player_comes_as_the_man_of_his_place() {
    let Some(setup) = seated(&["pw_mp5.wpn", "pw_m4.wpn"], &[("ex_flash.eq", 3)]) else { return };
    let mut game = Game::with_setup(Conditions::lan(), setup.clone());
    // The second place first: a place is a slot, whoever comes first
    join_from(&mut game, 7, 1, None);
    assert_eq!(game.peers[0].client.slot(), 1);
    assert_eq!(game.server.sim.players[1].player.pos[0], 400.0);
    join_from(&mut game, 7, 0, None);
    assert_eq!(game.peers[1].client.slot(), 0);
    let third = join_from(&mut game, 7, 2, None);
    assert_eq!(game.peers[third].client.status, Status::Refused("the game is full".to_string()));
    for sim in [&game.server.sim, game.sim_of(0), game.sim_of(1)] {
        for p in &sim.players[..2] {
            assert_eq!(p.arms.held.len(), 2);
            assert_eq!(p.grenade_counts(), [3]);
        }
    }
}

#[test]
fn changing_guns_shows_on_both_clients() {
    let Some(setup) = seated(&["pw_mp5.wpn", "pw_m4.wpn"], &[]) else { return };
    // Some rounds of the first, then the other gun
    let mut game = seated_pair(setup, |t| Input { fire: (60..90).contains(&t), gun: t == 120, ..run_key() });
    game.run(1.7);
    let fired = game.server.sim.players[0].carried()[0];
    assert!(fired.0 < game.server.sim.players[0].arms.held[0].weapon.magazine, "he fired");
    game.run(1.0);
    for sim in [&game.server.sim, game.sim_of(0), game.sim_of(1)] {
        assert_eq!(sim.players[0].arms.current, 1);
        assert_eq!(sim.players[1].arms.current, 0);
    }
    assert_eq!(game.sim_of(0).players[0].carried(), game.server.sim.players[0].carried(), "he knows what is left in both");
}

#[test]
fn a_smoke_grenade_thrown_online_is_smoke() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[("ex_smoke.eq", 2)]) else { return };
    // The cloud is the host's setting
    let setup = Setup { smoke_cloud: true, ..setup };
    let mut game = seated_pair(setup, |t| {
        let mut i = Input { grenade: t == 30, fire: (90..110).contains(&t), ..run_key() };
        i.set_look(180.0, 0.0);
        i
    });
    game.run(8.0);
    assert_eq!(game.server.sim.players[0].grenade_counts(), [1]);
    assert_eq!(game.sim_of(0).players[0].grenade_counts(), [1]);
    for sim in [&game.server.sim, game.sim_of(0), game.sim_of(1)] {
        assert_eq!(sim.canisters.len(), 1, "it smokes");
    }
}

#[test]
fn a_heartbeat_sensor_works_on_a_client() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[("ex_hbsensor.eq", 1)]) else { return };
    let mut game = seated_pair(setup, |t| Input { item: t == 60, fire: (90..120).contains(&t), ..run_key() });
    game.run(2.5);
    let (server, mine, theirs) = (&game.server.sim, game.sim_of(0), game.sim_of(1));
    assert!(server.gadgets.in_hand(0));
    assert_eq!(server.players[0].ammo, server.players[0].arms.held[0].weapon.magazine, "the button is the sensor's now, not the gun's");
    assert!(mine.gadget_view(0).sensor.is_some(), "his screen has it");
    assert_eq!(mine.sensed(0), server.sensed(0));
    assert!(theirs.gadgets.in_hand(0), "the other sees it in his hand");
}

#[test]
fn a_charge_put_down_online_is_there_for_everyone() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[("ex_c4.eq", 1)]) else { return };
    let mut game = seated_pair(setup, |t| {
        let mut i = Input { item: t == 30, fire: (60..700).contains(&t), ..run_key() };
        i.set_look(180.0, -60.0);
        i
    });
    game.run(1.5);
    assert!(game.server.sim.gadgets.hold_of(0).is_some(), "he is putting it down");
    assert!(game.sim_of(0).gadgets.hold_of(0).is_some(), "his own screen has the bar");
    assert!(game.sim_of(1).gadgets.hold_of(0).is_none());
    game.run(10.0);
    let placed = |sim: &sim::Sim| sim.gadgets.placed.iter().map(|c| (c.kind, c.by, c.pos.map(f32::to_bits), c.model.clone())).collect::<Vec<_>>();
    assert_eq!(placed(&game.server.sim).len(), 1);
    assert_eq!(placed(game.sim_of(0)), placed(&game.server.sim));
    assert_eq!(placed(game.sim_of(1)), placed(&game.server.sim));
}

#[test]
fn a_recording_of_a_game_with_seats_plays_back() {
    let Some(setup) = seated(&["pw_mp5.wpn", "pw_m4.wpn"], &[("ex_smoke.eq", 2), ("ex_hbsensor.eq", 1)]) else { return };
    let mut game = seated_pair(setup, |t| Input { gun: t == 60, item: t == 200, grenade: t == 260, fire: t % 40 < 20, forward: true, ..run_key() });
    game.server.record();
    game.run(8.0);
    let rec = game.server.recording().unwrap();
    let rec = ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
    assert_eq!(rec.setup.seats.len(), 2);
    assert_eq!(rec.replay().unwrap().checksum(), game.server.sim.checksum());
}

#[test]
fn a_setup_without_seats_plays_as_before() {
    let mut game = Game::new(Conditions::lan());
    game.join(|t| Input { item: t == 30, fire: t % 20 < 10, ..run_key() });
    game.run(2.0);
    assert!(game.server.sim.seats.is_empty() && !game.server.sim.gadgets.in_hand(0));
    assert_eq!(game.server.sim.players[0].arms.held.len(), 0, "the one gun of a game without a plan");
    assert!(game.sim_of(0).players[0].kills == 0 && game.server.sim.players[0].ammo < 30);
}

/// Puts the man in `slot` down, as a grenade of his own would
fn put_down(game: &mut Game, slot: usize) {
    game.server.sim.put_down(slot);
    assert!(game.server.sim.players[slot].respawn_at.is_some(), "he is down");
}

#[test]
fn he_does_not_come_back_before_his_fall_is_over() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[("ex_flash.eq", 3)]) else { return };
    // The key held from before his death until 6 s after it, then pressed again
    let mut game = seated_pair(setup, |t| Input { use_key: t < 7 * 60 || t > 8 * 60, ..run_key() });
    game.run(1.0);
    game.server.sim.players[0].ammo = 3;
    game.server.sim.players[0].grenades_left = 1;
    game.server.sim.players[0].player.pos[2] += 200.0;
    put_down(&mut game, 0);
    game.run(6.5);
    assert!(game.server.sim.players[0].respawn_at.is_some(), "a held key does not count");
    game.run(2.0);
    let p = &game.server.sim.players[0];
    assert!(p.respawn_at.is_none(), "a fresh press after the fall brings him back");
    assert_eq!((p.player.pos[0], p.player.pos[2]), (0.0, -400.0), "at his start place");
    assert_eq!((p.ammo, p.grenade_counts()), (p.arms.held[0].weapon.magazine, vec![3]), "with all he started with");
}

#[test]
fn a_press_while_he_falls_does_not_bring_him_back() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    let mut game = seated_pair(setup, |t| Input { use_key: t % 20 == 0 && t < 4 * 60, ..run_key() });
    game.run(1.0);
    put_down(&mut game, 0);
    game.run(9.0);
    assert!(game.server.sim.players[0].respawn_at.is_some());
}

#[test]
fn someone_on_his_start_place_does_not_share_it() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    let mut game = seated_pair(setup, |t| Input { use_key: t > 6 * 60 && t % 20 == 0, ..run_key() });
    game.run(1.0);
    put_down(&mut game, 0);
    game.server.sim.players[1].player.pos = [0.0, 0.0, -400.0];
    game.run(7.0);
    let sim = &game.server.sim;
    assert!(sim.players[0].respawn_at.is_none());
    let (a, b) = (sim.players[0].player.pos, sim.players[1].player.pos);
    assert!((a[0] - b[0]).hypot(a[2] - b[2]) >= 150.0, "{a:?} and {b:?}");
    assert!(sim.players[0].player.on_ground);
}

#[test]
fn todays_network_games_bring_players_back_after_3_7_seconds() {
    let mut game = Game::new(Conditions::lan());
    game.join(|_| run_key());
    game.run(1.0);
    put_down(&mut game, 0);
    game.run(3.6);
    assert!(game.server.sim.players[0].respawn_at.is_some());
    game.run(0.3);
    assert!(game.server.sim.players[0].respawn_at.is_none());
}

/// One terrorist up, whom the hunt goes on for
fn a_terrorist(game: &mut Game) {
    let mut one = sim::characters::Npc { terrorist: true, pos: [5000.0, 0.0, 5000.0], ..Default::default() };
    one.health.hp = 100.0;
    game.server.sim.npcs = vec![one];
}

/// Two players of one screen in a hunt with one terrorist, both walking
fn couch_pair() -> Game {
    let mut game = Game::with_setup(Conditions::lan(), Setup { pvp: false, ..setup() });
    game.server.wait_for(2);
    game.server.set_couch();
    a_terrorist(&mut game);
    for place in 0..2 {
        let k = game.join(|_| Input { forward: true, ..run_key() });
        game.peers[k].client.come_with(PartyPlace { party: 7, place });
        game.peers[k].client.set_couch();
    }
    game.run(1.0);
    game
}

#[test]
fn a_paused_game_stands_still_and_nobody_is_dropped() {
    let mut game = couch_pair();
    game.peers[0].client.lobby(LobbyCommand::Pause);
    game.run(0.5);
    let me = game.peers[0].client.slot() as u8;
    assert_eq!(game.peers[1].client.round.paused, Some(Pause::Menu(me)), "the other is told who paused");
    let (time, at) = (game.server.sim.time, game.server.sim.players[1].player.pos);
    game.run(60.0);
    assert_eq!((game.server.sim.time, game.server.sim.players[1].player.pos), (time, at));
    assert_eq!(game.sim_of(1).players[1].player.pos, at, "nor does he see himself move");
    assert_eq!(game.server.players(), 2);
    game.peers[0].client.lobby(LobbyCommand::Resume);
    game.run(1.0);
    assert!(game.server.round().paused.is_none() && game.server.sim.time > time);
    assert_ne!(game.server.sim.players[1].player.pos, at);
}

#[test]
fn only_the_one_who_paused_resumes() {
    let mut game = couch_pair();
    game.peers[0].client.lobby(LobbyCommand::Pause);
    game.run(0.3);
    game.peers[1].client.lobby(LobbyCommand::Resume);
    game.peers[1].client.lobby(LobbyCommand::PadBack);
    game.run(0.5);
    assert!(game.server.round().paused.is_some());
}

#[test]
fn a_lost_controller_pauses_until_it_is_back() {
    let mut game = couch_pair();
    let slot = game.peers[1].client.slot() as u8;
    game.peers[1].client.ask_once(LobbyCommand::PadLost);
    game.run(0.3);
    assert_eq!(game.server.round().paused, Some(Pause::PadLost(slot)));
    game.peers[1].client.ask_once(LobbyCommand::PadBack);
    game.run(0.3);
    assert_eq!(game.server.round().paused, None);
}

#[test]
fn a_paused_player_who_leaves_ends_his_pause() {
    let mut game = couch_pair();
    game.peers[0].client.lobby(LobbyCommand::Pause);
    game.run(0.3);
    assert!(game.server.round().paused.is_some());
    let peer = &mut game.peers[0];
    peer.client.leave(&mut peer.link);
    game.run(0.3);
    assert_eq!((game.server.round().paused, game.server.players()), (None, 1));
}

#[test]
fn a_player_who_died_before_the_pause_can_still_come_back() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    // The key is pressed again and again from 20 s on, long after the pause
    let mut game = seated_pair(setup, |t| Input { use_key: t > 20 * 60 && t % 20 == 0, ..run_key() });
    game.server.wait_for(2);
    game.server.set_couch();
    a_terrorist(&mut game);
    game.run(1.0);
    put_down(&mut game, 0);
    game.peers[1].client.lobby(LobbyCommand::Pause);
    game.run(10.0);
    game.peers[1].client.lobby(LobbyCommand::Resume);
    game.run(6.0);
    assert!(game.server.sim.players[0].respawn_at.is_some());
    game.run(5.0);
    assert!(game.server.sim.players[0].respawn_at.is_none());
}

#[test]
fn a_network_game_cannot_be_paused() {
    let mut game = Game::new(Conditions::lan());
    game.join(|_| run_key());
    game.run(1.0);
    for c in [LobbyCommand::Pause, LobbyCommand::PadLost, LobbyCommand::Again, LobbyCommand::EndHunt] {
        game.peers[0].client.lobby(c);
    }
    game.run(1.0);
    assert!(game.server.round().paused.is_none() && game.server.ended().is_none());
}

#[test]
fn a_hunt_whose_last_terrorist_has_given_up_is_won() {
    let mut game = couch_pair();
    let mut mind = crate::sim::terrorist::Mind::test_new();
    mind.test_give_up();
    game.server.sim.npcs[0].mind = Some(mind);
    game.server.sim.npcs[0].stance = Some(crate::mission::Stance::Kneel);
    game.run(1.0);
    assert!(game.server.sim.npcs[0].health.hp > 0.0);
    assert_eq!(game.server.round().last, Some(Outcome::HuntWon));
    let down = game.server.hunt_record().map(|r| r.terrorists);
    assert!(down.is_none_or(|t| (t.total, t.down, t.surrendered) == (1, 1, 1)), "{down:?}");
    // And said so to the windows, apart from one who kneels
    assert!(crate::net::proto::Snapshot::capture(&game.server.sim, 0, 0, 0).npcs[0].gave_up);
}

#[test]
fn the_last_terrorist_down_ends_the_hunt_with_a_row_for_each_player() {
    let mut game = couch_pair();
    assert_eq!(game.server.round().phase, Phase::Open);
    game.server.sim.npcs[0].health.hp = 0.0;
    game.run(1.0);
    assert_eq!(game.server.round().last, Some(Outcome::HuntWon));
    assert_eq!(game.server.results().map(|r| r.rows.len()), Some(2));
    // Nobody is asked anything: the end is seen, then the game is over
    assert!(game.server.ended().is_none());
    game.peers[1].client.lobby(LobbyCommand::Again);
    game.run(crate::net::server::RESULTS);
    assert!(game.server.ended().is_some() && !game.server.again());
    let r = game.server.hunt_record().expect("the launcher shows it");
    assert_eq!((r.outcome, r.terrorists.total, r.terrorists.down), (crate::results_file::Outcome::Complete, 1, 1));
}

#[test]
fn a_split_screens_results_have_every_man_of_the_places_and_say_who_was_a_players() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    let seats = setup.seats.clone();
    let mut game = seated_pair(setup, |_| run_key());
    game.server.wait_for(2);
    game.server.set_couch();
    a_terrorist(&mut game);
    game.run(1.0);
    put_down(&mut game, 0);
    game.run(0.5);
    assert!(game.server.hunt_record().is_none(), "it goes on");
    game.peers[1].client.lobby(LobbyCommand::EndHunt);
    game.run(0.5);
    let r = game.server.hunt_record().unwrap().clone();
    assert_eq!(r.outcome, crate::results_file::Outcome::Aborted, "it was not decided");
    let men: Vec<_> = r.men.iter().map(|m| (m.name.clone(), m.team, m.was_player, m.health == crate::results_file::Health::Dead)).collect();
    let want: Vec<_> = seats.iter().enumerate().take(men.len()).map(|(i, s)| (s.man.name.clone(), s.team, i < 2, i == 0)).collect();
    assert_eq!(men, want);
    assert_eq!(men.len(), 2, "the players are in it, though they have gone");
    assert_eq!(crate::results_file::Results::from_json(&r.to_json()), Some(r), "the starter reads it back");
}

#[test]
fn ending_a_hunt_sends_everyone_away_and_asks_for_no_other() {
    let mut game = couch_pair();
    game.peers[1].client.lobby(LobbyCommand::Pause);
    game.peers[1].client.lobby(LobbyCommand::EndHunt);
    game.run(0.5);
    assert!(game.server.ended().is_some() && !game.server.again());
    assert!(matches!(game.peers[0].client.status, Status::SentAway(_)));
}

/// The view of a man who is down goes with the head of his body, so his body must not turn with his view: each would turn
/// the other, round and round
#[test]
fn a_dead_players_body_does_not_turn_with_his_view() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    // He turns all the time
    let mut game = seated_pair(setup, |t| Input { yaw: (t * 300) as u16, ..Input::default() });
    game.run(1.0);
    put_down(&mut game, 0);
    game.run(0.5);
    let look = game.server.sim.players[0].look;
    for _ in 0..60 {
        game.step();
        assert!(game.sim_of(0).players[0].respawn_at.is_some());
        assert_eq!(game.sim_of(0).players[0].look, look, "he lies as he fell in his own copy too");
    }
}

#[test]
fn each_players_reason_to_pause_holds_until_he_ends_it() {
    let mut game = couch_pair();
    let [a, b] = [0, 1].map(|k: usize| game.peers[k].client.slot() as u8);
    let mut ask = |k: usize, c| {
        game.peers[k].client.lobby(c);
        game.run(0.3);
        game.server.round().paused
    };
    assert_eq!(ask(0, LobbyCommand::Pause), Some(Pause::Menu(a)));
    // His controller goes while the other's menu is open: that is what must be put right first
    assert_eq!(ask(1, LobbyCommand::PadLost), Some(Pause::PadLost(b)));
    assert_eq!(ask(0, LobbyCommand::Resume), Some(Pause::PadLost(b)), "the game does not go on without him");
    assert_eq!(ask(1, LobbyCommand::PadBack), None);
    assert_eq!(ask(0, LobbyCommand::Pause), Some(Pause::Menu(a)));
    assert_eq!(ask(1, LobbyCommand::Pause), Some(Pause::Menu(a)));
    assert_eq!(ask(0, LobbyCommand::Resume), Some(Pause::Menu(b)));
    assert_eq!(ask(1, LobbyCommand::Resume), None);
}

#[test]
fn the_first_answer_after_a_hunt_counts() {
    for (first, again) in [(LobbyCommand::Again, true), (LobbyCommand::EndHunt, false)] {
        let mut game = couch_pair();
        let second = if again { LobbyCommand::EndHunt } else { LobbyCommand::Again };
        // Both press at the same moment
        game.peers[0].client.lobby(first);
        game.peers[1].client.lobby(second);
        game.run(0.5);
        assert!(game.server.ended().is_some());
        assert_eq!(game.server.again(), again);
    }
}

#[test]
fn a_hunts_results_play_back_from_its_tape() {
    let mut game = Game::with_setup(Conditions::lan(), Setup { pvp: false, npcs: Vec::new(), ..setup() });
    game.server.record();
    game.server.wait_for(2);
    game.server.set_couch();
    // No terrorist is left from the start: the hunt ends as it begins, with a row for each
    for place in 0..2 {
        join_from(&mut game, 7, place, None);
    }
    game.run(2.0);
    assert_eq!(game.server.results().map(|r| r.rows.len()), Some(2));
    let rec = game.server.recording().unwrap();
    let rec = ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
    assert_eq!(rec.replay().map(|s| s.checksum()).map_err(|e| e.to_string()), Ok(game.server.sim.checksum()));
}

#[test]
fn he_does_not_come_back_onto_a_terrorist() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    let mut game = seated_pair(setup, |t| Input { use_key: t > 6 * 60 && t % 20 == 0, ..run_key() });
    game.run(1.0);
    put_down(&mut game, 0);
    let mut one = sim::characters::Npc { terrorist: true, pos: [0.0, 0.0, -400.0], ..Default::default() };
    one.health.hp = 100.0;
    game.server.sim.npcs = vec![one];
    game.run(7.0);
    let sim = &game.server.sim;
    assert!(sim.players[0].respawn_at.is_none());
    let (a, b) = (sim.players[0].player.pos, sim.npcs[0].pos);
    assert!((a[0] - b[0]).hypot(a[2] - b[2]) >= 100.0, "{a:?} and {b:?}");
}

#[test]
fn two_players_alone_on_two_machines_may_have_the_same_number() {
    let mut game = Game::new(Conditions::lan());
    let peers = [0, 1].map(|_| {
        let k = game.join(|_| run_key());
        game.peers[k].client = crate::net::client::Client::new(game.server_link.addr(), 9, crate::net::lab::BUILD);
        k
    });
    game.run(0.5);
    assert!(peers.iter().all(|&k| game.peers[k].client.status == Status::Connected));
    assert_ne!(game.server.place_of(0), game.server.place_of(1), "each is a party of his own");
}

#[test]
fn a_key_held_while_the_game_is_paused_is_no_press_when_it_goes_on() {
    let Some(setup) = seated(&["pw_mp5.wpn"], &[]) else { return };
    let down = std::rc::Rc::new(std::cell::Cell::new(false));
    let key = down.clone();
    let mut game = seated_pair(setup, move |_| Input { use_key: key.get(), ..run_key() });
    game.server.wait_for(2);
    game.server.set_couch();
    a_terrorist(&mut game);
    game.run(1.0);
    put_down(&mut game, 0);
    game.run(6.0);
    game.peers[1].client.lobby(LobbyCommand::Pause);
    game.run(0.5);
    down.set(true);
    game.run(0.5);
    game.peers[1].client.lobby(LobbyCommand::Resume);
    game.run(1.0);
    assert!(game.server.sim.players[0].respawn_at.is_some(), "he held it since before the game went on");
    down.set(false);
    game.run(0.3);
    down.set(true);
    game.run(0.3);
    assert!(game.server.sim.players[0].respawn_at.is_none(), "pressed anew it counts");
}

/// Two players of one screen in the box room, each with two men of the AI behind him, and a team of two nobody leads.
/// The first player walks forward from 1 s on, and both press use now and then from 8 s on
fn pair_seats() -> Vec<SeatKit> {
    let at = |x: f32, z: f32| [x, 0.0, z];
    let seat = |team: u32, name: &str, at: [f32; 3]| SeatKit { team, man: test_man(name, &[], &[]), at, yaw: 180.0 };
    vec![
        seat(1, "Ann", at(-300.0, -200.0)), seat(2, "Cid", at(300.0, -200.0)),
        seat(1, "Bob", at(-300.0, -300.0)), seat(1, "Bea", at(-300.0, -400.0)),
        seat(2, "Dot", at(300.0, -300.0)), seat(2, "Eve", at(300.0, -400.0)),
        seat(3, "Fay", at(0.0, -350.0)), seat(3, "Gil", at(0.0, -430.0)),
    ]
}

fn led_pair() -> Game {
    let seats = pair_seats();
    let mut game = Game::with_setup(Conditions::lan(), Setup { seats: seats.clone(), pvp: false, ..setup() });
    let nav = crate::net::tactics::Navigation::for_map(&game.server.sim, "demo", None);
    let squad = crate::net::seats::raise(&mut game.server.sim, Some(nav), &seats, 2, &[]);
    game.server.set_squad(squad, 2);
    game.server.wait_for(2);
    game.server.set_couch();
    a_terrorist(&mut game);
    let press = |t: u32| t > 8 * 60 && t % 30 < 3;
    for place in 0..2 {
        let k = game.join(move |t| {
            let mut i = Input { forward: place == 0 && (60..300).contains(&t), use_key: press(t), run: false, ..run_key() };
            i.set_look(180.0, 0.0);
            i
        });
        game.peers[k].client.come_with(PartyPlace { party: 7, place });
        game.peers[k].client.set_couch();
    }
    game
}

// Elite men with a terrorist in plain view: no round before a player has done anything, and rounds after
#[test]
fn a_split_screens_elite_men_fire_only_once_a_player_acts() {
    let seats = pair_seats();
    let mut game = Game::with_setup(Conditions::lan(), Setup { seats: seats.clone(), pvp: false, ..setup() });
    let nav = crate::net::tactics::Navigation::for_map(&game.server.sim, "demo", None);
    let mut squad = crate::net::seats::raise(&mut game.server.sim, Some(nav), &seats, 2, &[]);
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 3);
    game.server.set_squad(squad, 2);
    game.server.wait_for(2);
    game.server.set_couch();
    // One each way, whichever way they look; they stand however often they are hit and never fire
    let stands = |at: [f32; 3]| {
        let mut npc = crate::sim::squad::tests::terrorist_at(at);
        npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
        npc.mind.as_mut().unwrap().sight = 1.0;
        npc.health.hp = f32::MAX;
        npc.terrorist = true;
        npc
    };
    game.server.sim.npcs = vec![stands([0.0, 0.0, 100.0]), stands([0.0, 0.0, -480.0])];
    for place in 0..2 {
        let k = game.join(move |t| {
            let mut i = Input { forward: place == 0 && t >= 6 * 60, run: false, ..run_key() };
            i.set_look(180.0, 0.0);
            i
        });
        game.peers[k].client.come_with(PartyPlace { party: 7, place });
        game.peers[k].client.set_couch();
    }
    let rounds = |game: &Game| (2..seats.len()).map(|s| game.server.sim.players[s].ammo as u32).sum::<u32>();
    game.run(0.5);
    let full = rounds(&game);
    game.run(5.0);
    assert_eq!(rounds(&game), full, "a round before any player did anything");
    game.run(3.0);
    assert!(rounds(&game) < full, "no round after a player walked");
}

#[test]
fn a_split_screen_start_waits_for_a_player_before_the_teams_fire() {
    let mut game = led_pair();
    let waits = |game: &Game| game.server.squad().expect("the men of the AI").waits_for_players();
    // The first player walks from 1 s on
    game.run(0.5);
    assert!(waits(&game), "no player has done anything yet");
    game.run(3.0);
    assert!(!waits(&game), "a player walked and the teams still wait");
}

#[test]
fn a_hunts_record_says_where_every_man_is_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("split-1.jsonl");
    let mut with = led_pair();
    with.server.log_to(&path).unwrap();
    with.run(6.0);
    let mut without = led_pair();
    without.run(6.0);
    assert_eq!(with.server.sim.checksum(), without.server.sim.checksum(), "the record changes nothing in the game");
    with.server.flush_log();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    // Every man once a second, the players and the AI's men alike, and the terrorist
    for id in ["p0", "p1", "p2", "p4", "n0"] {
        let lines = text.lines().filter(|l| l.contains(&format!("\"man\":\"{id}\""))).count();
        assert!((5..=8).contains(&lines), "{id}: {lines} lines\n{text}");
    }
    let line = text.lines().find(|l| l.contains("\"man\":\"p0\"")).unwrap();
    for field in ["\"at\":[", "\"face\":", "\"hp\":", "\"gun\":", "\"rounds\":"] {
        assert!(line.contains(field), "{field}: {line}");
    }
    assert!(text.lines().any(|l| l.contains("\"event\":\"team_orders\"")), "{text}");
    assert!(without.server.sim.trace.is_empty() && !without.server.sim.trace_on);
}

#[test]
fn the_men_of_a_hunt_follow_their_player_on_every_client() {
    let mut game = led_pair();
    game.run(6.0);
    let at = |sim: &crate::sim::Sim, k: usize| sim.players[k].player.pos;
    let far = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    let sim = &game.server.sim;
    assert!(far(at(sim, 0), [-300.0, 0.0, -200.0]) > 200.0, "the first player has walked: {:?}", at(sim, 0));
    for man in [2, 3] {
        assert!(far(at(sim, man), at(sim, 0)) < 300.0, "man {man} came with him: {:?}", at(sim, man));
    }
    for (man, from) in [(4, -300.0), (5, -400.0)] {
        assert!(far(at(sim, man), at(sim, 1)) < 300.0, "the other's men stay with him: {man}, from {from}");
    }
    for k in 0..2 {
        assert_eq!(game.sim_of(k).players.iter().filter(|p| p.active).count(), 8, "client {k} sees them all");
        for man in 2..8 {
            assert!(far(at(game.sim_of(k), man), at(sim, man)) < 60.0, "client {k}, man {man}");
        }
    }
    assert_eq!(game.server.players(), 2);
}

#[test]
fn after_his_fall_a_player_goes_on_as_the_next_man_and_the_hunt_is_lost_when_all_are_down() {
    let mut game = led_pair();
    game.run(2.0);
    put_down(&mut game, 0);
    game.run(2.0);
    assert_eq!(game.server.squad().unwrap().led_by(0), Some(1), "he lies where he fell");
    game.run(6.0);
    let squad = game.server.squad().unwrap();
    assert_eq!((squad.led_by(0), squad.led_by(2), squad.led_by(1)), (None, Some(1), Some(2)));
    assert!(game.server.sim.players[0].respawn_at.is_some(), "nobody comes back");
    assert_eq!(game.server.round().phase, Phase::Open);
    for man in 1..8 {
        put_down(&mut game, man);
    }
    game.run(1.0);
    assert_eq!(game.server.round().last, Some(Outcome::HuntLost));
}

#[test]
fn the_results_count_every_man_a_player_was() {
    let mut game = led_pair();
    game.run(2.0);
    put_down(&mut game, 0);
    game.run(8.0);
    put_down(&mut game, 2);
    game.run(8.0);
    let third = game.peers[0].client.slot();
    assert!(third > 2, "he goes on once more: {third}");
    game.peers[1].client.lobby(LobbyCommand::EndHunt);
    game.run(0.5);
    let r = game.server.hunt_record().unwrap();
    let played: Vec<usize> = r.men.iter().filter(|m| m.was_player).map(|m| m.slot).collect();
    assert_eq!(played, [0, 1, 2, third]);
}

#[test]
fn his_own_copy_of_the_game_goes_on_with_the_man_the_server_gave_him() {
    let mut game = led_pair();
    game.run(2.0);
    assert_eq!([0, 1].map(|k: usize| game.peers[k].client.slot()), [0, 1]);
    put_down(&mut game, 0);
    game.run(8.0);
    assert_eq!([0, 1].map(|k: usize| game.peers[k].client.slot()), [2, 1], "he plays the next man, the other his own still");
    // What he does now moves the new man, in his own copy at once and on the server alike
    let from = game.server.sim.players[2].player.pos;
    game.peers[0].script = Box::new(|_| {
        let mut i = Input { forward: true, ..Input::default() };
        i.set_look(180.0, 0.0);
        i
    });
    game.run(1.0);
    let (there, here) = (game.server.sim.players[2].player.pos, game.sim_of(0).players[2].player.pos);
    assert!((there[2] - from[2]).abs() > 50.0, "{from:?} to {there:?}");
    assert!((there[2] - here[2]).abs() < 30.0, "{there:?} against {here:?}");
}

#[test]
fn what_he_held_down_as_the_man_who_fell_is_not_done_by_the_next() {
    let mut game = led_pair();
    game.run(2.0);
    put_down(&mut game, 0);
    game.run(1.0);
    game.peers[0].script = Box::new(|t| {
        let mut i = Input { forward: true, fire: true, use_key: t % 30 < 3, ..Input::default() };
        i.set_look(75.0, 0.0);
        i
    });
    let mut ticks = 0;
    while game.peers[0].client.slot() != 2 {
        game.run(crate::sim::TICK);
        ticks += 1;
        assert!(ticks < 900, "he goes on");
    }
    assert_ne!(game.sim_of(0).players[2].look.0, crate::sim::quantize(75.0), "the next man still looks his own way");
}

#[test]
fn the_man_he_goes_on_as_has_his_scope_down() {
    let mut game = led_pair();
    game.run(2.0);
    put_down(&mut game, 0);
    game.run(1.0);
    let server = &mut game.server.sim;
    server.gadgets.loadout(2).cycle_zoom_legacy(&[4.0]);
    assert_eq!(server.gadgets.loadout(2).target_magnification(&[4.0]), 4.0);
    game.run(7.0);
    assert_eq!(game.server.squad().unwrap().led_by(2), Some(1));
    assert_eq!(game.server.sim.gadgets.loadout(2).target_magnification(&[4.0]), 1.0);
}

#[test]
fn the_men_have_the_voices_and_the_skills_of_their_actors() {
    let mut game = led_pair();
    let sim = &mut game.server.sim;
    let ann = crate::actor::parse("ann", "\"Ann\"\t// Actor Name\n\"FEMALE\"\t// Sex, MALE or FEMALE\n87\t// Stealth\n");
    std::rc::Rc::make_mut(&mut sim.seats[2]).actor = Some(ann);
    let seats = pair_seats();
    let squad = crate::net::seats::raise(&mut game.server.sim, None, &seats, 2, &[]);
    assert_eq!((squad.sex_of(2), squad.sex_of(3)), (crate::actor::Sex::Female, crate::actor::Sex::Male));
    assert_eq!(squad.stealth_of(2), Some(87.0));
}

#[test]
fn a_crouched_player_sees_from_as_low_as_the_server_has_him() {
    let mut game = Game::with_setup(Conditions::lan(), setup());
    game.join(|t| Input { crouch: t > 60, ..Input::default() });
    game.run(0.5);
    game.server.sim.set_eye_heights(true);
    game.peers[0].sim.as_mut().unwrap().set_eye_heights(true);
    game.run(4.0);
    let (there, here) = (game.server.sim.players[0].eye_drop, game.sim_of(0).players[0].eye_drop);
    assert!(there > 0.0, "the server has him low");
    assert_eq!(here, there, "and so has his own screen");
}

#[test]
fn everyone_sees_the_empty_hands_of_one_who_threw_his_last_grenade() {
    let mut game = led_pair();
    game.run(1.0);
    game.server.sim.players[0].equipped_grenade = true;
    game.server.sim.players[0].grenades_left = 1;
    game.run(0.5);
    assert!(game.sim_of(1).players[0].shows_grenade(), "one is left");
    game.server.sim.players[0].grenades_left = 0;
    game.run(0.5);
    assert!(!game.server.sim.players[0].shows_grenade());
    assert!(game.sim_of(1).players[0].equipped_grenade && !game.sim_of(1).players[0].shows_grenade());
}

#[test]
fn an_order_goes_from_the_client_to_the_team_he_leads() {
    use crate::sim::squad::{Command, Order};
    let mut game = led_pair();
    game.run(2.0);
    let order = |game: &Game, number: u32| game.server.squad().unwrap().team_numbered(number).unwrap().order();
    game.peers[1].client.lobby(LobbyCommand::Order(Command::Hold, None, None));
    game.run(0.5);
    assert_eq!((order(&game, 1) == Order::Follow, order(&game, 2) == Order::Follow), (true, false));
    // To change men is no order: only a fall does it
    for change in [Command::Next, Command::TeamNext, Command::TeamPrev, Command::Observe] {
        game.peers[1].client.lobby(LobbyCommand::Order(change, None, None));
    }
    game.run(0.5);
    assert_eq!(game.server.squad().unwrap().led_by(1), Some(2));
    // Nor does one who has fallen give any
    put_down(&mut game, 0);
    game.run(1.0);
    game.peers[0].client.lobby(LobbyCommand::Order(Command::Hold, None, None));
    game.run(0.5);
    assert!(order(&game, 1) == Order::Follow);
}

#[test]
fn one_who_leaves_leaves_his_man_and_his_team_to_the_ai() {
    let mut game = led_pair();
    game.run(2.0);
    let peer = &mut game.peers[1];
    peer.client.leave(&mut peer.link);
    game.run(1.0);
    assert_eq!(game.server.players(), 1);
    assert!(game.server.sim.players[1].active && game.server.sim.players[1].ai_played);
    assert_eq!(game.server.squad().unwrap().led_by(1), None);
}

#[test]
fn a_place_whose_player_never_came_is_played_by_the_ai() {
    let mut game = led_pair();
    game.peers.pop();
    game.run(40.0);
    assert_eq!(game.server.players(), 1);
    assert!(game.server.sim.players[1].active && game.server.sim.players[1].ai_played);
}

#[test]
fn the_results_give_the_man_of_a_player_who_never_came_to_the_ai() {
    let mut game = led_pair();
    game.peers.pop();
    game.run(crate::net::server::LOAD_TIMEOUT + 3.0);
    game.peers[0].client.lobby(LobbyCommand::EndHunt);
    game.run(0.5);
    let r = game.server.hunt_record().expect("the hunt began without him");
    let played: Vec<usize> = r.men.iter().filter(|m| m.was_player).map(|m| m.slot).collect();
    assert_eq!(played, [0]);
}

#[test]
fn each_player_is_told_of_his_own_team_and_what_the_others_do() {
    use crate::sim::squad::Command;
    let mut game = led_pair();
    game.run(2.0);
    let team = |game: &Game, k: usize| game.peers[k].client.team.clone().expect("a team");
    let (one, two) = (team(&game, 0), team(&game, 1));
    assert_eq!((one.number, one.operator.as_deref(), &one.men[..]), (1, Some("Ann"), &[0, 2, 3][..]));
    assert_eq!((two.number, two.operator.as_deref(), &two.men[..]), (2, Some("Cid"), &[1, 4, 5][..]));
    let others = |t: &crate::team_view::TeamView| t.others.iter().map(|o| (o.number, o.men.clone())).collect::<Vec<_>>();
    assert_eq!(others(&one), [(2, vec![1, 4, 5]), (3, vec![6, 7])]);
    assert_eq!(others(&two), [(1, vec![0, 2, 3]), (3, vec![6, 7])]);
    assert_eq!(one.order, "FOLLOWING");
    game.peers[1].client.lobby(LobbyCommand::Order(Command::Hold, None, None));
    game.run(0.5);
    assert_eq!(team(&game, 1).caption.as_deref(), Some("ALL HOLD"));
    assert_eq!((team(&game, 0).caption, team(&game, 0).order.as_str()), (None, "FOLLOWING"), "the other's order is not his");
    game.run(8.0);
    assert_eq!((team(&game, 1).caption, team(&game, 1).order.as_str()), (None, "HOLDING"));
}

#[test]
fn an_order_is_answered_to_the_one_who_gave_it() {
    use crate::sim::squad::Command;
    use crate::voice::Line;
    let mut game = led_pair();
    game.run(2.0);
    let heard = |game: &Game, k: usize, what: Line| game.peers[k].events.iter().filter(|e| matches!(e, Event::Radio { said, .. } if said.line == what)).count();
    game.peers[1].client.lobby(LobbyCommand::Order(Command::Hold, None, None));
    game.run(0.5);
    assert_eq!((heard(&game, 0, Line::Hold), heard(&game, 1, Line::Hold)), (0, 1));
}

#[test]
fn a_player_with_no_man_left_is_told_so_and_the_other_plays_on() {
    let mut game = led_pair();
    game.run(2.0);
    // His own men and the team no player leads, then himself
    for man in [4, 5, 6, 7, 1] {
        put_down(&mut game, man);
    }
    game.run(6.0);
    let left_out = |game: &Game, k: usize| game.peers[k].client.team.as_ref().unwrap().left_out;
    assert_eq!((left_out(&game, 0), left_out(&game, 1)), (false, true));
}

// A lean over a slow line (and so in split screen, which plays over the same path): the client's own man leans tick for
// tick as the server has him a little later, through a lean, a hold, a let go, a tap and a walk off, and another man
// sees his head only where the server had it
#[test]
fn a_lean_is_the_same_on_the_client_as_on_the_server_and_as_another_man_sees_it() {
    let mut game = Game::new(Conditions { latency: 0.08, ..Conditions::NONE });
    let a = game.join(|t| Input { peek_right: (200..300).contains(&t) || (380..470).contains(&t) || (600..612).contains(&t), forward: (470..500).contains(&t), ..Input::default() });
    let b = game.join(|_| Input::default());
    let (mut mine, mut servers, mut seen) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..760 {
        game.step();
        if game.peers[a].client.snapshots > 0 && game.peers[b].client.snapshots > 0 {
            let slot = game.peers[a].client.slot();
            assert!(game.server.sim.peek_rules && game.sim_of(a).peek_rules);
            mine.push(game.sim_of(a).peek_offset(slot));
            servers.push(game.server.sim.peek_offset(slot));
            seen.push(game.sim_of(b).peek_offset(slot));
        }
    }
    let same = |x: [f32; 3], y: [f32; 3]| distance(x, y) < 0.01;
    let far = |v: &[[f32; 3]]| v.iter().map(|&v| distance(v, [0.0; 3])).fold(0.0, f32::max);
    assert!(far(&mine) > 40.0, "he leaned {} (server {}, {} ticks)", far(&mine), far(&servers), mine.len());
    let apart = (0..40).map(|late| mine.iter().zip(&servers[late..]).filter(|(x, y)| !same(**x, **y)).count()).min().unwrap();
    assert_eq!(apart, 0, "ticks at which the client's own lean is not the server's");
    let strange = seen.iter().filter(|&&v| !servers.iter().any(|&s| same(s, v))).count();
    assert_eq!(strange, 0, "ticks at which another man sees a head the server never had");
}
