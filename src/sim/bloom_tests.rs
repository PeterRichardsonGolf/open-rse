//! The modern handling's spread by speed (`recording::Rules::bloom_by_speed`)

use super::aim::{Aim, Gun, Handling, MP5K, Motion, PLAYER_SKILL, Pace, floor_by_speed, settled};
use super::*;
use std::path::Path;

const H: &Handling = &Handling::MODERN;

fn base() -> f32 {
    Aim::skill_part(PLAYER_SKILL)
}

fn motion(speed: f32) -> Motion {
    Motion { speed, pace: if speed > 0.0 { Pace::Run } else { Pace::Stopped }, ..Motion::default() }
}

/// `a` stepped `ticks` times in `m`
fn run(a: &mut Aim, gun: &Gun, m: Motion, ticks: u32) {
    for _ in 0..ticks {
        a.step_by_speed(gun, H, base(), m, TICK);
    }
}

/// The spread after a second in `m`
fn steady(gun: &Gun, m: Motion) -> f32 {
    let mut a = Aim::default();
    run(&mut a, gun, m, 120);
    a.angle
}

fn floor(gun: &Gun, speed: f32, crouched: bool, wounded: bool) -> f32 {
    floor_by_speed(gun, H, base(), speed, crouched, wounded, false)
}

/// The guns of the loaded game's kit folder, else the built-in one alone
fn guns() -> Vec<(String, Gun)> {
    let mut all = vec![("built in".to_string(), MP5K)];
    let mods = std::fs::read_dir("mods").into_iter().flatten().flatten().map(|m| m.path().join("kit"));
    for entry in std::iter::once(std::path::PathBuf::from("data/kit")).chain(mods).flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()) {
        if entry.path().extension().is_some_and(|e| e == "wpn") {
            if let Ok(w) = crate::weapon::read(&entry.path()) {
                if let Some(g) = w.gun {
                    all.push((w.file, g));
                }
            }
        }
    }
    all
}

fn gun(file: &str) -> Option<Gun> {
    crate::weapon::read(Path::new(&format!("data/kit/{file}.wpn"))).ok()?.gun
}

#[test]
fn for_every_gun_faster_is_never_tighter_crouched_never_wider_wounded_never_tighter_and_standing_is_as_before() {
    for (name, g) in guns() {
        for (crouched, wounded) in [(false, false), (true, false), (false, true), (true, true)] {
            let still = settled(&g, H, PLAYER_SKILL, Pace::Stopped, crouched, wounded);
            assert_eq!(floor(&g, 0.0, crouched, wounded).to_bits(), still.to_bits(), "{name} {crouched} {wounded}");
            assert_eq!(steady(&g, Motion { crouched, wounded, ..motion(0.0) }).to_bits(), still.to_bits(), "{name}");
        }
        let mut last = 0.0;
        for step in 0..=100 {
            let u = step as f32 / 100.0;
            let (standing, crouched, wounded) = (floor(&g, u, false, false), floor(&g, u, true, false), floor(&g, u, false, true));
            assert!(standing >= last, "{name} at {u}: {standing} under {last}");
            assert!(crouched <= standing && wounded >= standing, "{name} at {u}: {crouched} {standing} {wounded}");
            last = standing;
        }
        if g.moving[4] > g.moving[0] {
            assert!(floor(&g, 1.0, false, false) > floor(&g, 0.0, false, false), "{name}");
        }
    }
}

#[test]
fn a_silenced_p90_is_as_wide_as_was_said_on_the_run_after_a_stop_standing_and_creeping() {
    let Some(g) = gun("pw_p90sd") else { return };
    let deg = |a: f32| a.to_degrees();
    let mut a = Aim::default();
    run(&mut a, &g, motion(0.0), 60);
    assert!((deg(a.angle) - 0.13).abs() < 0.005, "standing {}", deg(a.angle));
    run(&mut a, &g, motion(1.0), 180);
    assert!((deg(a.angle) - 6.95).abs() < 0.05, "running {}", deg(a.angle));
    run(&mut a, &g, motion(0.0), 12);
    assert!((deg(a.angle) - 0.92).abs() < 0.05, "0.2 s after stopping {}", deg(a.angle));
    assert!((deg(steady(&g, motion(0.25))) - 0.40).abs() < 0.005, "creeping {}", deg(steady(&g, motion(0.25))));
}

#[test]
fn the_spread_widens_smoothly_and_stopping_slowing_or_crouching_never_widens_it() {
    let mut a = Aim::default();
    run(&mut a, &MP5K, motion(0.0), 60);
    let still = a.angle;
    // A tap of one tick: a tenth of the way, not the whole of it
    run(&mut a, &MP5K, motion(1.0), 1);
    let gap = floor(&MP5K, 1.0, false, false) - still;
    assert!(a.angle > still && a.angle - still < 0.11 * gap, "{} of {gap}", a.angle - still);
    run(&mut a, &MP5K, motion(1.0), 120);
    for m in [motion(0.6), motion(0.2), Motion { crouched: true, ..motion(0.2) }, Motion { crouched: true, ..motion(0.0) }] {
        for _ in 0..30 {
            let was = a.angle;
            run(&mut a, &MP5K, m, 1);
            assert!(a.angle <= was, "{m:?}: {was} to {}", a.angle);
        }
    }
    run(&mut a, &MP5K, Motion { crouched: true, ..motion(0.0) }, 120);
    assert_eq!(a.angle.to_bits(), floor(&MP5K, 0.0, true, false).to_bits(), "it arrives");
}

#[test]
fn standing_up_and_turning_widen_it_and_it_settles_again() {
    let mut a = Aim::default();
    let crouched = Motion { crouched: true, ..motion(0.0) };
    run(&mut a, &MP5K, crouched, 60);
    run(&mut a, &MP5K, motion(0.0), 1);
    let still = floor(&MP5K, 0.0, false, false);
    assert!(a.angle > a.to && a.to == still, "{} {}", a.angle, a.to);
    for (yaw, pitch) in [(400, 0), (0, 400)] {
        let mut a = Aim::default();
        run(&mut a, &MP5K, motion(0.0), 60);
        for t in 1..=30u16 {
            run(&mut a, &MP5K, Motion { yaw: t * yaw, pitch: t * pitch, ..motion(0.0) }, 1);
        }
        assert!(a.angle > 2.0 * still, "turning {yaw} {pitch}: {}", a.angle);
        let at = Motion { yaw: 30 * yaw, pitch: 30 * pitch, ..motion(0.0) };
        run(&mut a, &MP5K, at, 180);
        assert!((a.angle - still).abs() < 1e-5, "{}", a.angle);
    }
}

#[test]
fn only_a_gun_going_off_holds_the_spread_and_a_fresh_gun_has_its_own() {
    let mut a = Aim::default();
    run(&mut a, &MP5K, motion(1.0), 120);
    let wide = a.angle;
    a.fired();
    let fired = a.angle;
    run(&mut a, &MP5K, Motion { held: true, ..motion(0.0) }, 60);
    assert_eq!(a.angle.to_bits(), fired.to_bits(), "held it stays");
    assert!(a.growth < 1.0 + (MP5K.recoil - 1.0) * H.recoil);
    run(&mut a, &MP5K, motion(0.0), 6);
    assert!(a.angle < wide);
    // A gun being drawn or reloaded is where it closes to, with its whole first-shot growth
    let mut b = a;
    b.fired();
    run(&mut b, &MP5K, Motion { fresh: true, ..motion(0.0) }, 1);
    assert_eq!((b.angle, b.growth), (floor(&MP5K, 0.0, false, false), 1.0 + (MP5K.recoil - 1.0) * H.recoil));
    // As is the gun taken back after a grenade
    let mut c = a;
    c.step_by(&super::aim::GRENADE, &Handling::HAND, base(), Pace::Run, false, false, false, 0, TICK);
    c.hand = true;
    run(&mut c, &MP5K, motion(0.0), 1);
    assert_eq!((c.angle, c.growth, c.hand), (floor(&MP5K, 0.0, false, false), 1.0 + (MP5K.recoil - 1.0) * H.recoil, false));
}

/// The demo room, the player standing in it under the modern handling, with the rule on or off
fn man(rule: bool) -> Sim {
    let mut sim = tests::demo();
    sim.modern_handling = true;
    sim.tap_growth = true;
    sim.bloom_by_speed = rule;
    sim
}

fn play(sim: &mut Sim, input: Input, ticks: u32) {
    for _ in 0..ticks {
        sim.tick(&[input], TICK);
    }
}

fn spread(sim: &Sim) -> f32 {
    sim.players[0].aim.angle
}

#[test]
fn a_man_pushing_against_a_wall_is_as_tight_as_standing_still() {
    let mut sim = man(true);
    play(&mut sim, Input::default(), 60);
    let still = spread(&sim);
    let push = Input { forward: true, run: true, ..Input::default() };
    play(&mut sim, push, 20);
    assert!(sim.players[0].moved_speed > 100.0 && spread(&sim) > 3.0 * still, "{} {}", sim.players[0].moved_speed, spread(&sim));
    play(&mut sim, push, 600);
    assert!(sim.players[0].moved_speed < 1.0, "not at the wall: {}", sim.players[0].moved_speed);
    assert!((spread(&sim) - still).abs() < 1e-5, "{} {still}", spread(&sim));
}

#[test]
fn the_spread_is_that_of_his_speed_whichever_keys_give_it() {
    for keys in [Input { forward: true, ..Input::default() }, Input { left: true, run: true, ..Input::default() }, Input { back: true, run: true, ..Input::default() }] {
        let mut sim = man(true);
        // Room to go every way
        sim.players[0].player.pos = [0.0, 0.0, 0.0];
        play(&mut sim, Input::default(), 30);
        play(&mut sim, keys, 30);
        let p = &sim.players[0];
        let u = p.moved_speed / (super::movement::ground_speed(super::movement::Movement::Run) * crate::motion::scale(sim.motion_clock));
        assert!(u > 0.3, "{u}");
        let at = floor_by_speed(&p.arms.gun(), H, base(), u, false, false, false);
        assert!((p.aim.to - at).abs() < 1e-5, "{keys:?}: {} {at}", p.aim.to);
    }
}

#[test]
fn a_trigger_held_on_single_or_on_an_empty_magazine_does_not_keep_the_spread_open() {
    for (mode, ammo) in [(Mode::Single, 30), (Mode::Auto, 0)] {
        let mut sim = man(true);
        play(&mut sim, Input::default(), 30);
        let still = spread(&sim);
        sim.players[0].arms.bare = mode;
        (sim.players[0].ammo, sim.players[0].reserve) = (ammo, 0);
        play(&mut sim, Input { fire: true, ..Input::default() }, 2);
        play(&mut sim, Input { fire: true, ..Input::default() }, 90);
        assert!((spread(&sim) - still).abs() < 1e-5, "{mode:?} {ammo}: {} {still}", spread(&sim));
    }
}

#[test]
fn a_gun_taken_back_after_a_grenade_starts_with_its_own_spread_and_growth() {
    let mut sim = man(true);
    sim.blast_rules = true;
    sim.players[0].equipped_grenade = true;
    play(&mut sim, Input::default(), 30);
    assert!(sim.players[0].aim.hand, "the grenade's own spread");
    play(&mut sim, Input { gun: true, ..Input::default() }, 1);
    let p = &sim.players[0];
    let gun = p.arms.gun();
    assert_eq!((p.equipped_grenade, p.aim.hand, p.aim.angle, p.aim.growth), (false, false, floor(&gun, 0.0, false, false), 1.0 + (gun.recoil - 1.0) * H.recoil));
}

#[test]
fn without_the_rule_the_spread_goes_by_the_keys_as_before() {
    let mut sim = man(false);
    play(&mut sim, Input::default(), 60);
    let p = &sim.players[0];
    let run = settled(&p.arms.gun(), H, PLAYER_SKILL, Pace::Run, false, false);
    play(&mut sim, Input { forward: true, run: true, ..Input::default() }, 600);
    assert_eq!(spread(&sim).to_bits(), run.to_bits(), "wide against the wall, as it was");
}

#[test]
fn a_shots_line_says_how_the_man_who_fired_it_stood() {
    let mut sim = man(true);
    sim.trace_on = true;
    play(&mut sim, Input::default(), 30);
    play(&mut sim, Input { crouch: true, fire: true, ..Input::default() }, 2);
    let line = std::mem::take(&mut sim.trace).into_iter().find_map(|t| matches!(t, crate::eventlog::Trace::Shot { line: Some(_), .. }).then(|| t.to_json()));
    let line = line.expect("a shot with its line");
    for part in ["\"speed\":0", "\"stance\":\"crouched\"", "\"lean\":0", "\"floor\":"] {
        assert!(line.contains(part), "{part} not in {line}");
    }
}

/// The spread (degrees) of each gun as the keys give it and as the speed does, for reading
#[test]
#[ignore]
fn bloom_table() {
    let walk = super::movement::ground_speed(super::movement::Movement::Walk) / super::movement::ground_speed(super::movement::Movement::Run);
    let by_keys = |g: &Gun, a: &mut Aim, pace: Pace, crouched: bool, ticks: u32| {
        for _ in 0..ticks {
            a.step(g, H, PLAYER_SKILL, pace, crouched, false, false, 0, TICK);
        }
        a.angle.to_degrees()
    };
    let by_speed = |g: &Gun, a: &mut Aim, m: Motion, ticks: u32| {
        run(a, g, m, ticks);
        a.angle.to_degrees()
    };
    println!("TABLE gun, rule: stand creep walk run | 0.1 0.2 0.3 s after a run | just crouched | crouched run");
    for name in ["pw_m4", "pw_mp5", "pw_p90sd", "pw_psg1", "pw_spas12", "sw_45", "pw_m249"] {
        let Some(g) = gun(name) else { continue };
        let fresh = Aim::default;
        let mut before = Vec::new();
        for pace in [Pace::Stopped, Pace::Shuffle, Pace::Shuffle, Pace::Run] {
            let mut a = fresh();
            by_keys(&g, &mut a, Pace::Stopped, false, 120);
            before.push(by_keys(&g, &mut a, pace, false, 180));
        }
        for t in [6, 12, 18] {
            let mut a = fresh();
            by_keys(&g, &mut a, Pace::Run, false, 180);
            before.push(by_keys(&g, &mut a, Pace::Stopped, false, t));
        }
        let mut a = fresh();
        by_keys(&g, &mut a, Pace::Stopped, false, 120);
        before.push(by_keys(&g, &mut a, Pace::Stopped, true, 1));
        before.push(by_keys(&g, &mut fresh(), Pace::Run, true, 180));
        let mut after = Vec::new();
        for speed in [0.0, 0.25, walk, 1.0] {
            let mut a = fresh();
            by_speed(&g, &mut a, motion(0.0), 120);
            after.push(by_speed(&g, &mut a, motion(speed), 180));
        }
        for t in [6, 12, 18] {
            let mut a = fresh();
            by_speed(&g, &mut a, motion(1.0), 180);
            after.push(by_speed(&g, &mut a, motion(0.0), t));
        }
        let mut a = fresh();
        by_speed(&g, &mut a, motion(0.0), 120);
        after.push(by_speed(&g, &mut a, Motion { crouched: true, ..motion(0.0) }, 1));
        let crouched_run = super::movement::crouched_speed(super::movement::Movement::Run) / super::movement::ground_speed(super::movement::Movement::Run);
        after.push(by_speed(&g, &mut fresh(), Motion { crouched: true, ..motion(crouched_run) }, 180));
        let row = |v: &[f32]| v.iter().map(|d| format!("{d:.2}")).collect::<Vec<_>>().join(" ");
        println!("TABLE {name} before: {}", row(&before));
        println!("TABLE {name} after:  {}", row(&after));
    }
}

/// `man` after `ticks` with no key held, from where `place` puts him
fn off_his_feet(ticks: u32, place: impl FnOnce(&mut Sim)) -> (Sim, f32) {
    let mut sim = man(true);
    play(&mut sim, Input::default(), 60);
    place(&mut sim);
    play(&mut sim, Input::default(), ticks);
    let run = floor_by_speed(&sim.players[0].arms.gun(), H, base(), 1.0, false, false, false);
    (sim, run)
}

#[test]
fn a_man_in_the_air_spreads_as_at_a_whole_run() {
    let (sim, run) = off_his_feet(40, |sim| (sim.players[0].player.pos[1], sim.players[0].player.on_ground) = (2000.0, false));
    assert!(!sim.players[0].player.on_ground, "landed");
    assert!(spread(&sim) > 0.9 * run, "falling: {} of {run}", spread(&sim));
    let (sim, run) = off_his_feet(40, |sim| {
        (sim.players[0].player.pos[1], sim.players[0].player.on_ground) = (2000.0, false);
        let from = sim.players[0].player.pos;
        sim.players[0].plunge.air = Some(crate::sim::airfall::Air { vel: [0.0; 3], since: sim.time, from });
    });
    assert!(spread(&sim) > 0.9 * run, "plunging: {} of {run}", spread(&sim));
}

#[test]
fn a_man_climbing_a_ledge_spreads_as_at_a_whole_run_and_no_step_is_a_jump() {
    let (mut sim, run) = off_his_feet(0, |sim| {
        let from = sim.players[0].player.pos;
        sim.players[0].climbing = Some(Climb { from, to: [from[0], from[1] + 100.0, from[2]], start: sim.time, ledge: None });
    });
    let (mut last, mut widest, mut biggest) = (spread(&sim), 0.0f32, 0.0f32);
    for _ in 0..180 {
        sim.tick(&[Input::default()], TICK);
        widest = widest.max(spread(&sim));
        biggest = biggest.max((spread(&sim) - last).abs());
        last = spread(&sim);
    }
    assert!(widest > 0.9 * run, "climbing: {widest} of {run}");
    assert!(biggest < 0.4 * run, "a jump of {biggest} in a tick, of {run}");
}

/// A gun whose figures fall on the run never gets tighter for going faster
#[test]
fn a_gun_whose_figures_fall_with_speed_is_no_tighter_faster() {
    let g = Gun { moving: [1.0, 2.0, 4.0, 6.0, 1.0], ..MP5K };
    let mut last = 0.0;
    for step in 0..=100 {
        let at = floor(&g, step as f32 / 100.0, false, false);
        assert!(at >= last, "at {step}: {at} under {last}");
        last = at;
    }
}

// Only a sprint blooms (`recording::Rules::bloom_on_sprint`)

use super::movement::{Movement, loaded_pace};

/// The ways of moving that are no sprint: (what, the movement, crouched, the stick's share, how the Original handling
/// has the way)
const SLOW_WAYS: [(&str, Movement, bool, f32, Pace); 12] = [
    ("standing", Movement::Idle, false, 0.0, Pace::Stopped),
    ("creeping", Movement::Walk, false, 0.2, Pace::Walk),
    ("walking", Movement::Walk, false, 1.0, Pace::Walk),
    ("a side step", Movement::WalkRight, false, 1.0, Pace::Shuffle),
    ("a side run", Movement::StrafeRight, false, 1.0, Pace::WalkFast),
    ("backing", Movement::Back, false, 1.0, Pace::Walk),
    ("a back run", Movement::RunBack, false, 1.0, Pace::WalkFast),
    ("crouched", Movement::Idle, true, 0.0, Pace::Stopped),
    ("a crouched walk", Movement::Walk, true, 1.0, Pace::Walk),
    ("a crouched side step", Movement::WalkRight, true, 1.0, Pace::Shuffle),
    ("backing crouched", Movement::Back, true, 1.0, Pace::Walk),
    ("a crouched run", Movement::Run, true, 1.0, Pace::Run),
];

/// A man's state: unhurt, wounded, wounded in the leg, and a loaded man
const STATES: [(&str, f32, u8, u8, bool); 4] = [("unhurt", 100.0, 0, 0, false), ("wounded", 50.0, 1, 0, false), ("limping", 50.0, 1, 1, false), ("loaded", 100.0, 0, 0, true)];

/// The man of `man` with only a sprint blooming, in `state`
fn sprinter(state: (&str, f32, u8, u8, bool)) -> Sim {
    let mut sim = man(true);
    (sim.bloom_on_sprint, sim.load_pace) = (true, state.4);
    let p = &mut sim.players[0];
    (p.hp, p.wounds, p.leg_wounds) = (state.1, state.2, state.3);
    if state.4 {
        p.armor_load = 200;
    }
    sim
}

/// The speed he goes at by `way`, a share of a whole unloaded run
fn share(sim: &Sim, way: Movement, crouched: bool, stick: f32) -> f32 {
    let p = &sim.players[0];
    if way == Movement::Idle {
        return 0.0;
    }
    let load = sim.paced_load(crate::sim::Actor::Player(0));
    loaded_pace(way, crouched, load, p.wounds, p.leg_wounds, false) * stick / super::movement::ground_speed(Movement::Run)
}

/// Where `gun`'s spread settles for him going at `speed`
fn settles(sim: &Sim, gun: &Gun, speed: f32, crouched: bool) -> f32 {
    let motion = sim.spread_motion(0, &Input::default(), speed, Pace::Stopped, crouched);
    let mut a = Aim::default();
    for _ in 0..3 {
        a.step_by_speed(gun, H, base(), motion, 1.0);
    }
    a.angle
}

#[test]
fn below_a_sprint_no_gun_is_wider_than_the_original_handling_has_it_and_a_sprint_is_as_wide_as_before() {
    let all = guns();
    println!("{} guns", all.len());
    for state in STATES {
        let sim = sprinter(state);
        let wounded = state.1 < 100.0;
        for (name, g) in &all {
            for (what, way, crouched, stick, pace) in SLOW_WAYS {
                let at = settles(&sim, g, share(&sim, way, crouched, stick), crouched);
                let original = settled(g, &Handling::ORIGINAL, PLAYER_SKILL, pace, crouched, wounded);
                assert!(at <= original.max(settled(g, H, PLAYER_SKILL, Pace::Stopped, crouched, wounded)) * 1.0001, "{name} {what} {}: {at}, the original {original}", state.0);
            }
            let sprint = settles(&sim, g, share(&sim, Movement::Run, false, 1.0), false);
            let before = floor_by_speed(g, H, base(), share(&sim, Movement::Run, false, 1.0), false, wounded, false);
            assert!((sprint - before).abs() < 1e-5, "{name} sprinting {}: {sprint}, before {before}", state.0);
        }
    }
}

#[test]
fn faster_is_never_tighter_and_no_speed_is_a_jump_when_only_a_sprint_blooms() {
    for state in STATES {
        let sim = sprinter(state);
        for (name, g) in guns() {
            let top = share(&sim, Movement::Run, false, 1.0);
            let (mut last, mut biggest) = (settles(&sim, &g, 0.0, false), 0.0f32);
            let end = settles(&sim, &g, top, false);
            for k in 1..=200 {
                let at = settles(&sim, &g, top * k as f32 / 200.0, false);
                assert!(at >= last - 1e-7, "{name} {} at {k}: {at} under {last}", state.0);
                biggest = biggest.max(at - last);
                last = at;
            }
            assert!(biggest <= 0.05 * end, "{name} {}: a jump of {biggest} of {end}", state.0);
        }
    }
}

#[test]
fn standing_up_from_a_crouch_opens_no_wider_than_where_it_settles() {
    let sim = sprinter(STATES[0]);
    let g = MP5K;
    let mut a = Aim::default();
    let crouched = sim.spread_motion(0, &Input::default(), 0.0, Pace::Stopped, true);
    let standing = sim.spread_motion(0, &Input::default(), 0.0, Pace::Stopped, false);
    run(&mut a, &g, crouched, 60);
    let still = settles(&sim, &g, 0.0, false);
    for _ in 0..30 {
        run(&mut a, &g, standing, 1);
        assert!(a.angle <= still * 1.0001, "{} over {still}", a.angle);
    }
}

/// The keys of a walk and of a sprint, played: a loaded man's walk stays as tight as the original's and his sprint blooms
#[test]
fn a_loaded_mans_walk_stays_tight_and_his_sprint_blooms() {
    for state in [STATES[0], STATES[3]] {
        let mut sim = sprinter(state);
        sim.players[0].player.pos = [0.0, 0.0, -400.0];
        play(&mut sim, Input::default(), 60);
        let gun = sim.players[0].arms.gun();
        play(&mut sim, Input { forward: true, ..Input::default() }, 60);
        assert!(sim.players[0].moved_speed > 100.0, "not walking");
        let walk = spread(&sim);
        assert!(walk <= settled(&gun, &Handling::ORIGINAL, PLAYER_SKILL, Pace::Walk, false, false), "{} walking: {walk}", state.0);
        play(&mut sim, Input { back: true, run: true, ..Input::default() }, 60);
        play(&mut sim, Input { forward: true, run: true, ..Input::default() }, 60);
        let before = floor_by_speed(&gun, H, base(), share(&sim, Movement::Run, false, 1.0), false, false, false);
        assert!(spread(&sim) > 0.95 * before, "{} sprinting: {} of {before}, at {} from {:?}", state.0, spread(&sim), sim.players[0].moved_speed, sim.players[0].player.pos);
    }
}

/// The widest a man of `sprinter` should be who makes no run: where his walk settles
fn walk_floor(sim: &Sim) -> f32 {
    let gun = sim.players[0].arms.gun();
    settles(sim, &gun, share(sim, Movement::Walk, false, 1.0), false)
}

/// Off his feet (a fall, a ledge) he makes no run, so nothing blooms: not even straight off a sprint
#[test]
fn off_his_feet_no_man_blooms_as_at_a_run_he_is_not_making() {
    for before in [Input::default(), Input { forward: true, run: true, ..Input::default() }] {
        for climbing in [false, true] {
            let mut sim = sprinter(STATES[0]);
            sim.players[0].player.pos = [0.0, 0.0, -400.0];
            play(&mut sim, before, 45);
            let from = sim.players[0].player.pos;
            if climbing {
                sim.players[0].climbing = Some(Climb { from, to: [from[0], from[1] + 100.0, from[2]], start: sim.time, ledge: None });
            } else {
                (sim.players[0].player.pos[1], sim.players[0].player.on_ground) = (2000.0, false);
                sim.players[0].plunge.air = Some(crate::sim::airfall::Air { vel: [0.0; 3], since: sim.time, from });
            }
            play(&mut sim, Input::default(), 40);
            assert!(spread(&sim) <= walk_floor(&sim) * 1.05, "climbing {climbing}, running before {}: {} of {}", before.run, spread(&sim), walk_floor(&sim));
        }
    }
}

/// A motion of a man of a whole walk of 0.6 and sprint of 1
fn own_motion(speed: f32) -> Motion {
    Motion { own: Some(super::aim::Paces { walk: 0.6, sprint: 1.0 }), ..motion(speed) }
}

#[test]
fn with_the_trigger_held_the_bloom_of_a_sprint_closes_as_he_slows_and_the_recoil_stays() {
    let mut a = Aim::default();
    run(&mut a, &MP5K, Motion { held: true, ..own_motion(1.0) }, 60);
    let sprint = a.angle;
    (a.growth, a.angle) = (1.5, sprint * 1.5);
    run(&mut a, &MP5K, Motion { held: true, ..own_motion(0.0) }, 1);
    assert!(a.angle > 0.7 * sprint, "a snap: {} of {sprint}", a.angle);
    run(&mut a, &MP5K, Motion { held: true, ..own_motion(0.0) }, 120);
    let mut still = Aim::default();
    run(&mut still, &MP5K, own_motion(0.0), 1);
    assert!((a.angle - still.angle * 1.5).abs() < still.angle * 0.05, "{} of {} still", a.angle, still.angle);
}

#[test]
fn a_reload_or_a_draw_after_a_sprint_closes_the_spread_over_time() {
    let mut a = Aim::default();
    run(&mut a, &MP5K, own_motion(1.0), 60);
    let sprint = a.angle;
    let reloading = Motion { fresh: true, ..own_motion(0.0) };
    run(&mut a, &MP5K, reloading, 1);
    assert!(a.angle > 0.7 * sprint, "a snap: {} of {sprint}", a.angle);
    run(&mut a, &MP5K, reloading, 120);
    let mut still = Aim::default();
    run(&mut still, &MP5K, own_motion(0.0), 1);
    assert!((a.angle - still.angle).abs() < still.angle * 0.05, "{} of {} still", a.angle, still.angle);
}
