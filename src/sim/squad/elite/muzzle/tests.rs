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
    squad.elite_after_tick(sim, HUMAN, &events);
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
                            clock: frame / 30.0,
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
