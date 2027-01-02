use super::super::super::Squad;
use super::super::engage::line_blockers;
use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::Player;
use crate::mission::Alertness;
use crate::net::bot::{sub, yaw_of};
use crate::sim::Event;
use crate::sim::aim::MP5K;
use crate::sim::characters::{Characters, Npc};
use crate::sim::movement::Movement;
use crate::sim::squad::Command;
use crate::sim::squad::tests::{HUMAN, room, stand, terrorist_at};
use crate::sim::terrorist::Mind;
use crate::util::unit3;
use crate::weapon::Mode;
use std::rc::Rc;

/// A gun with every fire mode, as the MP5's file has it
fn gun() -> Rc<crate::weapon::Weapon> {
    Rc::new(crate::weapon::parse(gun_text()).unwrap())
}

/// The MP5's file, as the test gun has it
fn gun_text() -> &'static str {
    "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n"
}

/// A terrorist that sees nothing and so never fires, standing at `at`
fn silent_at(at: V3) -> Npc {
    let mut n = terrorist_at(at);
    n.mind = Some(Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3));
    n
}

/// The demo room with one armed elite member at `feet` and the player (a friend) out of the way
/// in the corner; the only terrorist far outside the room, where no one sees him. The member's slot.
fn scene(feet: V3) -> (Sim, Squad, usize) {
    scene_with(feet, Switches::default())
}

/// `scene` with the elite parts `switches`
fn scene_with(feet: V3, switches: Switches) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = room(1);
    sim.arm(HUMAN, &[(gun(), 3)]);
    let slot = squad.members()[0].slot;
    sim.arm(slot, &[(gun(), 3)]);
    sim.players[slot].player = Player::new(feet);
    sim.players[HUMAN].player = Player::new([-420.0, 0.0, -420.0]);
    sim.npcs = vec![silent_at([0.0, 0.0, 6000.0])];
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(switches);
    (sim, squad, slot)
}

/// Across the floor: the unit way from `a` to `b`, and the one a quarter turn from it
fn axes(a: V3, b: V3) -> (V3, V3) {
    let f = unit3([b[0] - a[0], 0.0, b[2] - a[2]]);
    (f, [f[2], 0.0, -f[0]])
}

/// The place `ahead` along `f` and `aside` along `s` from `feet`
fn off(feet: V3, f: V3, s: V3, ahead: f32, aside: f32) -> V3 {
    [feet[0] + f[0] * ahead + s[0] * aside, feet[1], feet[2] + f[2] * ahead + s[2] * aside]
}

/// Runs `seconds`, the player standing; `each` before each tick (to pin someone in place). Every
/// shot of `slot`'s: (time, start, end).
fn play(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32, mut each: impl FnMut(&mut Sim, &mut Squad)) -> Vec<(f32, V3, V3)> {
    let mut shots = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        each(sim, squad);
        let input = stand(sim);
        for e in squad.tick(sim, HUMAN, input) {
            if let Event::Shot { player, start, end, .. } = e {
                if player == slot {
                    shots.push((sim.time, start, end));
                }
            }
        }
    }
    shots
}

/// A shot of the unseen terrorist's from `origin` that passes the member's head, as the game's
/// tick gives it to the squad
fn volley(sim: &Sim, squad: &mut Squad, slot: usize, origin: V3) {
    let eye = sim.eye(slot);
    let on = unit3(sub(eye, origin));
    let events = [Event::CharacterShot { npc: 0, start: origin, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] }];
    squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
}

// The owner's run of 2026-12-11 (bt02, easy), 26.75 s: p3, answering a shooter he did not see
// (n7, 543 away), killed p4 with a head shot 2 units from his eye. p4 stood 38 behind him and 25
// to his side, 45.5 from his eye: just outside the 45 the line to the shots' place was checked
// for, yet his posed head reached the eye, and the round went 10 degrees off that line as the gun
// turned. No round may go with a friend pressed against him, whichever way the gun faces.
#[test]
fn a_member_suppressing_never_fires_with_a_friend_pressed_behind_him() {
    let feet = [0.0, 0.0, -300.0];
    // The old rule, with the `friends` part left out
    let (mut sim, mut squad, slot) = scene_with(feet, Switches { friends: false, ..Switches::default() });
    let origin = [100.0, 150.0, 420.0];
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    play(&mut sim, &mut squad, slot, 0.2, |_, _| {});
    let (f, s) = axes(feet, origin);
    // The player stands where p4 stood of p3, kept there however the member moves
    let pin = |sim: &mut Sim, slot: usize| {
        let at = sim.players[slot].player.pos;
        let p = off(at, f, s, -38.0, 25.0);
        sim.players[HUMAN].player = Player::new(p);
    };
    pin(&mut sim, slot);
    let eye = sim.eye(slot);
    let gap = ((sim.players[HUMAN].player.pos[0] - eye[0]).powi(2) + (sim.players[HUMAN].player.pos[2] - eye[2]).powi(2)).sqrt();
    assert!((gap - 45.5).abs() < 0.5, "{gap}");
    // The line to the shots' place passes him by more than the old check's 45
    assert_eq!(line_blockers(&sim, slot, eye, origin), (false, false));
    let mut next = 0.0;
    let shots = play(&mut sim, &mut squad, slot, 4.0, |sim, squad| {
        pin(sim, slot);
        if sim.time >= next {
            volley(sim, squad, slot, origin);
            next += 1.0;
        }
    });
    assert!(shots.is_empty(), "he fired with a friend against him: {shots:?}");
    // He still keeps where the shots come from, and away from the friend he does fire
    assert_eq!(squad.elite.as_ref().unwrap().minds[0].shooter.origin(), Some(origin));
    sim.players[HUMAN].player = Player::new([-420.0, 0.0, -420.0]);
    next = sim.time;
    let shots = play(&mut sim, &mut squad, slot, 3.0, |sim, squad| {
        if sim.time >= next {
            volley(sim, squad, slot, origin);
            next += 1.0;
        }
    });
    assert!(!shots.is_empty(), "with the friend gone he never fired");
}

// The same run, 36.00 s: p7, fighting n12 (525 away, in view), killed p5 with a head shot 12
// units from his eye. p5 stood 18 ahead along the line to n12 and 45.7 to its side: outside the
// 45 of the line checks, inside the reach of his posed body.
#[test]
fn a_member_fighting_never_fires_with_a_friend_beside_his_muzzle() {
    let feet = [0.0, 0.0, -300.0];
    // The old rule, with the `friends` part left out
    let (mut sim, mut squad, slot) = scene_with(feet, Switches { friends: false, ..Switches::default() });
    let at = [-68.0, 0.0, 222.0];
    sim.npcs = vec![silent_at(at)];
    let (f, s) = axes(feet, at);
    let pin = |sim: &mut Sim, slot: usize| {
        let me = sim.players[slot].player.pos;
        sim.players[HUMAN].player = Player::new(off(me, f, s, 18.0, 45.7));
    };
    pin(&mut sim, slot);
    let eye = sim.eye(slot);
    let chest = [at[0], 0.65 * sim.world.params().body_height(false), at[2]];
    assert_eq!(line_blockers(&sim, slot, eye, chest), (false, false));
    let shots = play(&mut sim, &mut squad, slot, 4.0, |sim, _| {
        pin(sim, slot);
        sim.npcs[0].health = crate::combat::Health::new();
    });
    assert!(squad.members()[0].target.is_some(), "he never took the terrorist on");
    assert!(shots.is_empty(), "he fired with a friend beside his muzzle: {shots:?}");
    // Left alone, the friend standing still, he steps aside from him and fights
    let shots = play(&mut sim, &mut squad, slot, 4.0, |sim, _| sim.npcs[0].health = crate::combat::Health::new());
    assert!(!shots.is_empty(), "he never stepped away and fired");
    let (me, friend) = (sim.eye(slot), sim.players[HUMAN].player.pos);
    assert!(((me[0] - friend[0]).powi(2) + (me[2] - friend[2]).powi(2)).sqrt() >= CROWD_REACH, "he fired still against him");
}

// While he turns the gun is well off the line to what he aims at: the round goes the gun's way.
// A friend 400 away, 20 degrees off the line to the aim, is 137 from that line (clear by the line
// check) but right on the way the gun faces.
#[test]
fn the_round_is_judged_along_the_gun_not_the_line_to_the_aim() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, _squad, slot) = scene(feet);
    let eye = sim.eye(slot);
    let aim = [eye[0], eye[1], eye[2] + 600.0];
    let turned = 20f32.to_radians();
    let way = [turned.sin(), 0.0, turned.cos()];
    sim.players[HUMAN].player = Player::new([eye[0] + way[0] * 400.0, 0.0, eye[2] + way[2] * 400.0]);
    assert_eq!(line_blockers(&sim, slot, eye, aim), (false, false), "the line to the aim is clear");
    let keys = |to: V3| {
        let mut input = Input { fire: true, ..Input::default() };
        let d = sub(to, eye);
        input.set_look(yaw_of(d), crate::net::bot::pitch_of(d));
        input
    };
    let toward = [eye[0] + way[0] * 600.0, eye[1], eye[2] + way[2] * 600.0];
    assert!(round_endangers(&sim, slot, &keys(toward)), "the gun faces the friend");
    assert!(!round_endangers(&sim, slot, &keys(aim)), "the gun on the aim is clear of him");
    // A spread as wide as a gun's widest takes him in too, the gun on the aim
    sim.players[slot].aim.angle = 0.2618;
    assert!(round_endangers(&sim, slot, &keys(aim)), "the spread reaches him");
    // A wall between: the round stops before him
    sim.players[slot].aim.angle = 0.0;
    sim.players[HUMAN].player = Player::new([eye[0], 0.0, eye[2] + 20000.0]);
    assert!(!round_endangers(&sim, slot, &keys(aim)), "a friend past the walls is safe");
}

// A burst goes on without the trigger: one under way when a friend steps against him is cut
// short, by the selector, and its next round never leaves
#[test]
fn a_burst_under_way_is_cut_short_when_a_friend_comes_against_him() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene_with(feet, Switches { friends: false, ..Switches::default() });
    // A gun that fires bursts only, so nothing else presses its selector
    let text = gun_text().replace("\n1\t1\t1\t1\n", "\n1\t0\t1\t0\n");
    sim.arm(slot, &[(Rc::new(crate::weapon::parse(&text).unwrap()), 3)]);
    play(&mut sim, &mut squad, slot, 0.3, |_, _| {});
    assert!(!squad.inputs[slot].firemode);
    let p = &mut sim.players[slot];
    assert_eq!(p.arms.mode(), Some(Mode::Burst));
    p.arms.burst = 2;
    p.next_shot = 0.0;
    let me = sim.players[slot].player.pos;
    sim.players[HUMAN].player = Player::new([me[0] + 30.0, 0.0, me[2]]);
    let shots = play(&mut sim, &mut squad, slot, TICK, |_, _| {});
    assert!(shots.is_empty(), "a round of the burst went: {shots:?}");
    assert!(squad.inputs[slot].firemode, "the selector was not pressed");
    assert_eq!(sim.players[slot].arms.burst, 0);
}

// What the gate's reaches stand on: the team's posed model, standing at ease, reaches no further
// from the line up through its feet than `CROWD_REACH`, and in every pose a player's body takes no
// further than the game's own bound for a body a bullet can hit (`POSED_REACH`), within which the
// gate tries the posed body itself. Needs the game's data.
#[test]
fn a_posed_body_stays_within_body_reach() {
    let Some(chars) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
    let Some(rig) = chars.rig.as_ref() else { return };
    let movements = [
        Movement::Idle, Movement::Walk, Movement::Run, Movement::Back, Movement::RunBack, Movement::StrafeLeft, Movement::StrafeRight,
        Movement::WalkLeft, Movement::WalkRight, Movement::Fire, Movement::Reload, Movement::Throw,
    ];
    let (mut ease, mut far) = (0.0f32, (0.0f32, String::new()));
    for movement in movements {
        for crouched in [false, true] {
            for firing in [false, true] {
                for peek in [None, Some(false), Some(true)] {
                    for frame in (0..60).step_by(3) {
                        let frame = frame as f32;
                        let peek = peek.map(|right| crate::sim::peek::Peek { right, crouched, frame, returning: false });
                        let doing = crate::body::Doing {
                            movement, frame, crouched, limp: false, reloading: None, firing, flinch: None, peek, hip_turn: 0.0, changing: None, shuffle: None,
                            clock: frame / 30.0, launcher: false, throw: None,
                        };
                        let Some(pose) = crate::body::pose(&chars.player, &rig.skeleton, &doing) else { continue };
                        let verts = rig.skin.apply(&rig.skeleton.pose([0.0, pose.root[1], 0.0], &pose.rotations));
                        for (i, v) in verts.iter().enumerate() {
                            let r = (v[0] * v[0] + v[2] * v[2]).sqrt();
                            if movement == Movement::Idle && !crouched && !firing && peek.is_none() {
                                ease = ease.max(r);
                            }
                            if r > far.0 {
                                let bone = rig.skin.bone.get(i).and_then(|&b| rig.skeleton.bones.get(b)).map_or("?", |b| b.name.as_str());
                                far = (r, format!("{bone} in {movement:?} crouched {crouched} firing {firing} peek {peek:?} frame {frame}"));
                            }
                        }
                    }
                }
            }
        }
    }
    println!("the posed body reaches {ease:.1} at ease, {:.1} at the most: {}", far.0, far.1);
    assert!(ease > 0.0 && ease <= CROWD_REACH, "{ease}");
    assert!(far.0 <= crate::sim::POSED_REACH, "{far:?}");
}

// Elite: a friend pressed against a suppressing member does not hold his fire, and his rounds
// hurt no one on his side.
#[test]
fn an_elite_member_suppressing_fires_with_a_friend_pressed_behind_him() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene(feet);
    let origin = [100.0, 150.0, 420.0];
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    play(&mut sim, &mut squad, slot, 0.2, |_, _| {});
    let (f, s) = axes(feet, origin);
    let pin = |sim: &mut Sim, slot: usize| {
        let at = sim.players[slot].player.pos;
        sim.players[HUMAN].player = Player::new(off(at, f, s, -38.0, 25.0));
    };
    pin(&mut sim, slot);
    let mut next = 0.0;
    let shots = play(&mut sim, &mut squad, slot, 5.0, |sim, squad| {
        if sim.time < 4.0 {
            pin(sim, slot);
        }
        if sim.time >= next {
            volley(sim, squad, slot, origin);
            next += 1.0;
        }
    });
    assert!(shots.iter().any(|s| s.0 < 4.1), "he held his fire for a friend: {shots:?}");
    assert!(sim.players[slot].passes_friends);
    assert_eq!(sim.players[HUMAN].hp, crate::sim::PLAYER_HP, "his rounds hurt the friend");
}

// Elite: a friend beside the muzzle does not stop a member who fights; he fires, and the friend
// is unhurt.
#[test]
fn an_elite_member_fighting_fires_with_a_friend_beside_his_muzzle() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene(feet);
    let at = [-68.0, 0.0, 222.0];
    sim.npcs = vec![silent_at(at)];
    let (f, s) = axes(feet, at);
    let pin = |sim: &mut Sim, slot: usize| {
        let me = sim.players[slot].player.pos;
        sim.players[HUMAN].player = Player::new(off(me, f, s, 18.0, 45.7));
    };
    pin(&mut sim, slot);
    let shots = play(&mut sim, &mut squad, slot, 4.0, |sim, _| {
        pin(sim, slot);
        sim.npcs[0].health = crate::combat::Health::new();
    });
    assert!(squad.members()[0].target.is_some(), "he never took the terrorist on");
    assert!(!shots.is_empty(), "he held his fire for a friend");
    assert_eq!(sim.players[HUMAN].hp, crate::sim::PLAYER_HP, "his rounds hurt the friend");
}

// Elite: a hostage beside the muzzle still holds him.
#[test]
fn an_elite_member_still_holds_fire_for_a_hostage_beside_his_muzzle() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene(feet);
    let at = [-68.0, 0.0, 222.0];
    let (f, s) = axes(feet, at);
    let me = sim.players[slot].player.pos;
    let hostage = crate::sim::characters::Npc { pos: off(me, f, s, 18.0, 45.7), floor: 0.0, stance: Some(crate::mission::Stance::Stand), ..Default::default() };
    sim.npcs = vec![silent_at(at), hostage];
    let shots = play(&mut sim, &mut squad, slot, 3.0, |sim, _| {
        sim.npcs[0].health = crate::combat::Health::new();
        let me = sim.players[slot].player.pos;
        sim.npcs[1].pos = off(me, f, s, 18.0, 45.7);
    });
    assert!(shots.is_empty(), "he fired with a hostage against him: {shots:?}");
}

// Elite: a friend (the stack at a door) in the line to the target: the man fires while he steps
// aside, never waiting for the step (the reported standoff).
#[test]
fn an_elite_member_with_a_friend_in_his_line_fires_and_steps_aside_at_once() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene(feet);
    let at = [0.0, 0.0, 300.0];
    sim.npcs = vec![silent_at(at)];
    let pin = |sim: &mut Sim, slot: usize| {
        let me = sim.players[slot].player.pos;
        sim.players[HUMAN].player = Player::new([me[0] + 20.0, me[1], me[2] + 120.0]);
    };
    pin(&mut sim, slot);
    let start = sim.players[slot].player.pos;
    let (mut moved, mut fired_moving) = (false, false);
    for _ in 0..(5.0 / TICK) as usize {
        pin(&mut sim, slot);
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        let p = sim.players[slot].player.pos;
        moved |= (p[0] - start[0]).abs() > 5.0;
        fired_moving |= events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == slot));
    }
    assert!(moved, "he never stepped aside");
    assert!(fired_moving, "he held his fire while he stepped");
    assert_eq!(sim.players[HUMAN].hp, crate::sim::PLAYER_HP);
}

// Watching: the team the stand-in plays passes friends the same.
#[test]
fn an_observed_elite_team_passes_friends_too() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, mut squad, slot) = scene(feet);
    squad.observe(&mut sim, HUMAN);
    // The settings reach the stand-in's team as they do each frame
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(Switches::default());
    play(&mut sim, &mut squad, slot, 0.2, |_, _| {});
    assert!(squad.observing());
    assert!(sim.players[slot].passes_friends);
}

// With the gun handling rule an elite man's rounds and blasts obey the friendly fire setting as the player's and the original AI's do: with it
// on he spares no friend, with it off he spares them as before; his stepping aside and firing on the move stay as the `friends` part
// has them either way, watched or not; and without the rule nothing changes
#[test]
fn with_gun_handling_the_elite_man_spares_friends_only_when_friendly_fire_is_off_and_still_strafes_review() {
    for (gun_handling, friendly_fire, watching, spares) in [(true, true, false, false), (true, false, false, true), (true, true, true, false), (true, false, true, true), (false, true, false, true), (false, true, true, true)] {
        let feet = [0.0, 0.0, -300.0];
        let (mut sim, mut squad, slot) = scene(feet);
        sim.gun_handling = gun_handling;
        sim.friendly_fire = friendly_fire;
        if watching {
            squad.observe(&mut sim, HUMAN);
            squad.set_ai(RainbowAi::Elite, 3);
            squad.set_switches(Switches::default());
        }
        play(&mut sim, &mut squad, slot, 0.2, |_, _| {});
        let who = format!("rule {gun_handling}, friendly fire {friendly_fire}, watching {watching}");
        assert_eq!(sim.players[slot].spares_friends, spares, "{who}");
        assert!(sim.players[slot].passes_friends, "his movement is the part's, whatever the rounds do: {who}");
        if !watching {
            assert!(!sim.players[HUMAN].spares_friends && !sim.players[HUMAN].passes_friends);
        }
    }
}

// Shots, blasts, the muzzle gate and the step aside each follow their own field
#[test]
fn an_elite_mans_shots_blasts_gate_and_step_aside_follow_separate_fields_review() {
    let feet = [0.0, 0.0, -300.0];
    let (mut sim, _squad, slot) = scene(feet);
    sim.gun_handling = true;
    sim.friendly_fire = true;
    (sim.god, sim.pvp, sim.coop) = (false, false, true);
    // The player stands a little ahead of him, in his line
    let to = [feet[0], feet[1], feet[2] + 150.0];
    sim.players[HUMAN].player = Player::new(to);
    sim.gunfire = None;
    // A moment for the bodies to be where they are in the past the shot looks back to
    for _ in 0..30 {
        sim.tick(&[Input::default(), Input::default()], crate::sim::TICK);
    }
    let mut input = Input::default();
    input.set_look(yaw_of(sub(to, feet)), 0.0);
    // Movement only: passes_friends on, spares_friends off
    (sim.players[slot].passes_friends, sim.players[slot].spares_friends) = (true, false);
    assert!(round_endangers(&sim, slot, &input), "a friend in the line holds him");
    let mut d = Decision::default();
    assert!(step_off(&sim, slot, yaw_of(sub(to, feet)), to, &mut d));
    assert!(d.strafe, "he still strafes");
    // Bullets hurt
    let before = sim.players[HUMAN].hp;
    let mut ev = Vec::new();
    let eye = sim.eye(slot);
    let dir = unit3(sub([to[0], to[1] + 100.0, to[2]], eye));
    sim.bullet(eye, dir, crate::sim::Shooter::Player(slot), &mut ev);
    assert!(sim.players[HUMAN].hp < before, "his bullet hurts a friend");
    // The other way round: spares, so his rounds pass the friend and the gate is open
    (sim.players[slot].passes_friends, sim.players[slot].spares_friends) = (true, true);
    assert!(!round_endangers(&sim, slot, &input), "a friend he spares does not hold him");
    let before = sim.players[HUMAN].hp;
    sim.bullet(eye, dir, crate::sim::Shooter::Player(slot), &mut ev);
    assert_eq!(sim.players[HUMAN].hp, before, "and his bullet goes through");
}

// A side step is walked straight, with no route: none is taken that the level holds him from
#[test]
fn an_elite_man_takes_no_step_aside_into_a_strips_end() {
    // rm15: a wall strip ends just west of here, and holds a body from the point a step that way
    let (feet, to) = ([23264.0, 28447.0, 32627.0], [23205.0, 28447.0, 32637.0]);
    let Some((mut sim, spawns)) = crate::sim::squad::tests::level("rm15") else { return };
    sim.npcs.retain(|n| n.mind.is_none());
    let path = std::path::Path::new("data/map/rm15/rm15.map");
    let read = crate::map::read(path).unwrap();
    sim.sht = Some(crate::sht::read_with_planes(path, &read).unwrap());
    (sim.wall_strips, sim.squeeze_out) = (true, true);
    let mut squad = Squad::new(None);
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 1).len(), 1);
    let slot = squad.members()[0].slot;
    sim.players[slot].player = Player { on_ground: true, ..Player::new(feet) };
    // A friend pressed against him on the other side: straight away from that one is the step
    let (away, _) = axes(to, feet);
    sim.players[HUMAN].player = Player::new([feet[0] + away[0] * 40.0, feet[1], feet[2] + away[2] * 40.0]);
    let mut d = Decision::default();
    assert!(!step_off(&sim, slot, 0.0, [to[0], to[1] + 100.0, to[2]], &mut d), "he is sent to {:?}", d.goal);
}

/// A man does not walk across the line of a man who has just fired
#[test]
fn he_does_not_step_into_the_fire_of_a_man_who_has_just_fired() {
    let (mut sim, squad) = room(1);
    let (shooter, man) = (HUMAN, squad.members[0].slot);
    sim.players[shooter].player = Player::new([0.0, 0.0, 0.0]);
    sim.players[man].player = Player::new([-90.0, 0.0, 200.0]);
    let mut look = Input::default();
    look.set_look(yaw_of([0.0, 0.0, 1.0]), 0.0);
    sim.players[shooter].look = (look.yaw, look.pitch);
    let mut keys = Input { forward: true, ..Input::default() };
    keys.set_look(yaw_of([1.0, 0.0, 0.0]), 0.0);
    let mut held = keys;
    keep_out_of_fire(&sim, man, &[shooter], &mut held);
    assert!(held.forward, "no one has fired");
    sim.players[shooter].fired_at = sim.time;
    keep_out_of_fire(&sim, man, &[shooter], &mut held);
    assert!(!held.forward, "across his line");
}

/// The world step the keys of `input` ask for, across the floor
fn asked(input: &Input) -> V3 {
    let yaw = input.look().0;
    let flat = |v: [f32; 3]| [v[0], 0.0, -v[2]];
    let (f, r) = (flat(crate::sim::movement::forward(yaw, 0.0)), flat(crate::sim::movement::right(yaw)));
    let (a, b) = (i32::from(input.forward) - i32::from(input.back), i32::from(input.right) - i32::from(input.left));
    [f[0] * a as f32 + r[0] * b as f32, 0.0, f[2] * a as f32 + r[2] * b as f32]
}

/// The player at the middle looking +z, having just fired; the member at `at`, keys `walk` toward +x
fn under_fire_from_the_player(at: V3) -> (Sim, usize, Input) {
    let (mut sim, squad) = room(1);
    let man = squad.members[0].slot;
    sim.players[HUMAN].player = Player::new([0.0, 0.0, 0.0]);
    sim.players[man].player = Player::new(at);
    let mut look = Input::default();
    look.set_look(yaw_of([0.0, 0.0, 1.0]), 0.0);
    sim.players[HUMAN].look = (look.yaw, look.pitch);
    sim.players[HUMAN].fired_at = sim.time;
    let mut keys = Input::default();
    keys.set_look(yaw_of([1.0, 0.0, 0.0]), 0.0);
    (sim, man, keys)
}

#[test]
fn a_man_already_in_the_line_steps_out_to_the_nearer_side() {
    for x in [20.0f32, -20.0] {
        let (sim, man, mut keys) = under_fire_from_the_player([x, 0.0, 200.0]);
        keep_out_of_fire(&sim, man, &[HUMAN], &mut keys);
        assert!(asked(&keys)[0] * x > 0.0 && asked(&keys)[2].abs() < 0.5, "at x {x}: {:?}", asked(&keys));
    }
}

#[test]
fn a_dead_man_a_wall_another_floor_and_a_ladder_hold_no_one() {
    let walking = |sim: &Sim, man: usize, mut keys: Input| {
        keys.forward = true;
        let before = keys;
        keep_out_of_fire(sim, man, &[HUMAN], &mut keys);
        keys.forward == before.forward && keys.left == before.left && keys.right == before.right
    };
    let (mut sim, man, keys) = under_fire_from_the_player([-90.0, 0.0, 200.0]);
    assert!(!walking(&sim, man, keys), "the control: held");
    sim.players[HUMAN].respawn_at = Some(sim.time + 9.0);
    assert!(walking(&sim, man, keys), "a dead man's line");
    let (mut sim, man, keys) = under_fire_from_the_player([0.0, 0.0, 200.0]);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-600.0, 0.0, 90.0], [600.0, 500.0, 110.0])]);
    assert!(walking(&sim, man, keys), "a wall between");
    let (mut sim, man, keys) = under_fire_from_the_player([0.0, 0.0, 200.0]);
    sim.players[man].player = Player::new([0.0, 400.0, 200.0]);
    assert!(walking(&sim, man, keys), "another floor");
    let (mut sim, man, keys) = under_fire_from_the_player([0.0, 0.0, 200.0]);
    sim.players[man].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
    assert!(walking(&sim, man, keys), "on a ladder");
}

/// A gun with no automatic fire, cut short mid burst with the fire mode the player's to pick, is never left on safe
#[test]
fn a_cut_burst_never_leaves_the_gun_on_safe() {
    for modes in ["\n1\t0\t1\t0\n", "\n1\t1\t1\t0\n"] {
        let (mut sim, mut squad, slot) = scene_with([0.0, 0.0, -300.0], Switches::default());
        sim.fire_select = true;
        let text = gun_text().replace("\n1\t1\t1\t1\n", modes);
        sim.arm(slot, &[(Rc::new(crate::weapon::parse(&text).unwrap()), 3)]);
        sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
        let keep = |sim: &mut Sim, _: &mut Squad| sim.npcs[0].health = Default::default();
        assert!(!play(&mut sim, &mut squad, slot, 3.0, keep).is_empty(), "he never fired");
        let open = std::mem::replace(&mut sim.world, crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-600.0, 0.0, -160.0], [600.0, 500.0, -140.0])]));
        sim.players[slot].arms.burst = 2;
        sim.players[slot].next_shot = 0.0;
        play(&mut sim, &mut squad, slot, TICK, |_, _| {});
        sim.world = open;
        let shots = play(&mut sim, &mut squad, slot, 3.0, keep);
        assert!(sim.players[slot].arms.mode() != Some(Mode::Safety), "left on safe, {modes:?}");
        assert!(!shots.is_empty(), "he never fired again, {modes:?}");
    }
}

/// A burst at no one he has in view is judged by its own line, not by the last man's
#[test]
fn the_line_of_an_old_fight_is_forgotten() {
    let (mut sim, mut squad, slot) = scene_with([0.0, 0.0, -300.0], Switches::default());
    sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
    assert!(!play(&mut sim, &mut squad, slot, 3.0, |sim, _| sim.npcs[0].health = Default::default()).is_empty());
    sim.npcs.clear();
    sim.players[slot].arms.burst = 0;
    play(&mut sim, &mut squad, slot, 0.5, |_, _| {});
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-600.0, 0.0, -160.0], [600.0, 500.0, -140.0])]);
    let mind = &squad.elite.as_ref().unwrap().minds[0];
    assert!(!mind.engage.walled(&sim, slot), "the old line is still checked");
}

/// The rounds left of a burst do not go into a wall that has come between the gun and what it was fired at
#[test]
fn a_burst_under_way_is_cut_short_when_the_line_is_no_longer_clear() {
    let (mut sim, mut squad, slot) = scene_with([0.0, 0.0, -300.0], Switches::default());
    let text = gun_text().replace("\n1\t1\t1\t1\n", "\n1\t0\t1\t0\n");
    sim.arm(slot, &[(Rc::new(crate::weapon::parse(&text).unwrap()), 3)]);
    sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
    let shots = play(&mut sim, &mut squad, slot, 3.0, |sim, _| sim.npcs[0].health = Default::default());
    assert!(!shots.is_empty(), "he never fired: the scene does not test the burst");
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-600.0, 0.0, -160.0], [600.0, 500.0, -140.0])]);
    let p = &mut sim.players[slot];
    p.arms.burst = 2;
    p.next_shot = 0.0;
    let shots = play(&mut sim, &mut squad, slot, TICK, |_, _| {});
    assert!(shots.is_empty(), "a round of the burst went into the wall: {shots:?}");
    assert_eq!(sim.players[slot].arms.burst, 0);
}

/// The man watched keeps his team's mark
#[test]
fn a_watched_elite_man_keeps_his_teams_mark() {
    let (mut sim, mut squad, slot) = scene([0.0, 0.0, -300.0]);
    squad.observing = true;
    let input = stand(&sim);
    squad.tick(&mut sim, slot, input);
    assert!(sim.players[slot].elite_played);
}

/// With his fire rules off and the fire mode the player's to pick, a gun left on safe still comes off it, whichever
/// tick it is left so on
#[test]
fn a_gun_on_safe_comes_off_it_with_a_target_and_the_fire_rules_off() {
    for off in 0..4 {
        let (mut sim, mut squad, slot) = scene_with([0.0, 0.0, -300.0], Switches { fire: false, ..Switches::default() });
        sim.fire_select = true;
        sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
        let keep = |sim: &mut Sim, _: &mut Squad| sim.npcs[0].health = Default::default();
        play(&mut sim, &mut squad, slot, 1.0 + off as f32 * TICK, keep);
        let current = sim.players[slot].arms.current;
        sim.players[slot].arms.held[current].mode = Mode::Safety;
        let shots = play(&mut sim, &mut squad, slot, 3.0, keep);
        assert!(sim.players[slot].arms.mode() != Some(Mode::Safety), "left on safe, {off}");
        assert!(!shots.is_empty(), "he never fired, {off}");
    }
}

/// The cone a friend is looked for in, as a loaded man sets off at a run, is that of his own sprint, not of a whole
/// unloaded run he cannot make
#[test]
fn the_cone_of_a_loaded_man_setting_off_is_that_of_his_own_sprint() {
    let (mut sim, _, slot) = scene([0.0, 0.0, 0.0]);
    (sim.modern_handling, sim.bloom_by_speed, sim.bloom_on_sprint, sim.load_pace) = (true, true, true, true);
    let mut w = (*gun()).clone();
    w.gun.as_mut().expect("a gun").moving = [1.9, 1.9, 1.9, 1.9, 3000.0];
    sim.arm(slot, &[(Rc::new(w), 3)]);
    sim.players[slot].armor_load = 1000;
    assert!(sim.own_paces(slot).sprint <= 0.75);
    let still = sim.players[slot].aim.angle;
    let run = Input { forward: true, run: true, ..Input::default() };
    let at = spread_next(&sim, slot, &run);
    assert!(at <= still.max(0.01) * 1.5, "{at} from {still}");
}

// Rounds that go through people (`Sim::through_people`): a hostage behind a terrorist can die of one

/// 9mm ball spends 0.1 a unit of a person's thickness, the hollow point 10
const THROUGH_CHART: &str = "BeginList
    9mmP(FMJ) 0 0  0.1  1000 0  100 100  0 0 0  0 0  BeginList EndList
    9mmP(JHP) 0 0  10   1000 0  100 100  0 0 0  0 0  BeginList EndList
    EndList
    BeginChart 0 2000 BeginList EndList EndChart
    BeginChart 1 2000 0 BeginList
        head BeginList wounded 1 100 EndList
        chest BeginList wounded 1 100 EndList
        abdomen BeginList wounded 1 100 EndList
        legs BeginList wounded 1 100 EndList
        arms BeginList wounded 1 100 EndList
    EndList EndChart";

/// The member 300 short of a terrorist in view, a hostage 100 behind him, the gun firing `round`; `wall` stands
/// between the two
fn behind(rule: bool, round: &str, wall: bool, ai: RainbowAi) -> (Sim, Squad, usize) {
    let (mut sim, mut squad, slot) = scene_with([0.0, 0.0, -300.0], Switches::default());
    squad.set_ai(ai, 3);
    let text = gun_text().replace("9mmP(FMJ)", round);
    sim.arm(slot, &[(Rc::new(crate::weapon::parse(&text).unwrap()), 3)]);
    sim.gunfire = Some(crate::gfcm::parse(THROUGH_CHART).unwrap());
    sim.through_people = rule;
    let mut hostage = terrorist_at([0.0, 0.0, 100.0]);
    hostage.mind = None;
    sim.npcs = vec![silent_at([0.0, 0.0, 0.0]), hostage];
    if wall {
        sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-150.0, 0.0, 45.0], [150.0, 300.0, 55.0])]);
    }
    (sim, squad, slot)
}

/// What the member's look along the line to the terrorist's chest finds: a friend, a hostage
fn line_at_him(rule: bool, round: &str, wall: bool) -> (bool, bool) {
    let (sim, _, slot) = behind(rule, round, wall, RainbowAi::Elite);
    let chest = [0.0, 0.65 * sim.world.params().body_height(false), 0.0];
    line_blockers(&sim, slot, sim.eye(slot), chest)
}

#[test]
fn a_member_holds_his_fire_for_a_hostage_his_round_would_go_through_to() {
    assert_eq!(line_at_him(true, "9mmP(FMJ)", false), (false, true), "ball goes through: she is in his line");
    assert_eq!(line_at_him(true, "9mmP(JHP)", false), (false, false), "a hollow point stops in him");
    assert_eq!(line_at_him(false, "9mmP(FMJ)", false), (false, false), "without the rule the look ends short of him");
    assert_eq!(line_at_him(false, "9mmP(JHP)", false), (false, false));
    assert_eq!(line_at_him(true, "9mmP(FMJ)", true), (false, false), "a wall between that stops the round");
}

/// The teammate's shots in 4 s at the terrorist with the hostage behind, both kept whole
fn shots_in_4s(rule: bool, ai: RainbowAi) -> usize {
    let (mut sim, mut squad, slot) = behind(rule, "9mmP(FMJ)", false, ai);
    play(&mut sim, &mut squad, slot, 4.0, |sim, _| {
        for n in &mut sim.npcs {
            n.health = crate::combat::Health::new();
        }
    })
    .len()
}

#[test]
fn a_stock_teammate_fires_with_a_hostage_behind_his_target() {
    for rule in [false, true] {
        assert!(shots_in_4s(rule, RainbowAi::Original) > 0, "rule {rule}");
    }
}

#[test]
fn a_members_round_goes_through_a_terrorist_and_leaves_the_friend_behind_unhurt() {
    for spares in [true, false] {
        let (mut sim, _squad, slot) = scene([0.0, 0.0, -300.0]);
        sim.gunfire = Some(crate::gfcm::parse(THROUGH_CHART).unwrap());
        sim.characters = Some(crate::sim::characters::limb_tests::solid_puppet());
        sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
        (sim.through_people, sim.coop, sim.friendly_fire) = (true, true, true);
        sim.players[slot].spares_friends = spares;
        // The friend is the player's man, 150 past the terrorist
        sim.players[HUMAN].player = Player::new([0.0, 0.0, 150.0]);
        let mut ev = Vec::new();
        sim.bullet([0.0, 130.0, -300.0], [0.0, 0.0, 1.0], crate::sim::Shooter::Player(slot), &mut ev);
        assert!(ev.iter().any(|e| matches!(e, Event::BodyHit { npc: 0, .. })), "spares {spares}: {ev:?}");
        let friend = ev.iter().any(|e| matches!(e, Event::OperativeHit { player: HUMAN, .. } | Event::ManHit { player: HUMAN, .. }));
        assert_eq!(friend, !spares, "spares {spares}: {ev:?}");
    }
}

// Where no round meets a man and no hostage stands behind a target, every member does the same bit for bit with
// the rule and without
#[test]
fn a_member_with_nothing_behind_his_target_does_the_same_with_the_rule() {
    let run = |rule: bool| {
        let feet = [0.0, 0.0, -300.0];
        let (mut sim, mut squad, slot) = scene(feet);
        sim.gunfire = Some(crate::gfcm::parse(THROUGH_CHART).unwrap());
        sim.through_people = rule;
        let origin = [100.0, 150.0, 420.0];
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        play(&mut sim, &mut squad, slot, 0.2, |_, _| {});
        let (mut next, mut seen) = (sim.time, Vec::new());
        let shots = play(&mut sim, &mut squad, slot, 4.0, |sim, squad| {
            seen.push(sim.checksum());
            if sim.time >= next {
                volley(sim, squad, slot, origin);
                next += 1.0;
            }
        });
        (shots, seen)
    };
    let (with, without) = (run(true), run(false));
    assert!(!with.0.is_empty(), "he fired");
    assert_eq!(with, without);
}
