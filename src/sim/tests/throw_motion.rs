//! A throw by its motion (`Sim::throw_motion`): which motion, when the grenade leaves the hand and when the throw is over.

use std::rc::Rc;

use super::throwing::{self, MOTIONS};
use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::equipment::GrenadeDef;
use crate::sim::peek::Peek;

fn sim_with(rule: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    (sim.throw_motion, sim.blast_rules) = (rule, true);
    sim
}

/// What the man holds: fire, and crouched or leaning as he is
fn keys(crouch: bool, lean: Option<bool>) -> Input {
    Input { run: true, crouch, peek_left: lean == Some(false), peek_right: lean == Some(true), ..Input::default() }
}

fn step(sim: &mut Sim, input: Input) {
    sim.tick(&[input], TICK);
}

/// Takes a grenade out, settles into the stance, winds up for `held` seconds and lets go: the tick of letting go done.
/// Returns the time of letting go
fn let_go(sim: &mut Sim, held: f32, stance: Input) -> f32 {
    step(sim, Input { grenade: true, ..stance });
    for _ in 0..90 {
        step(sim, stance);
    }
    for _ in 0..(held / TICK).round() as usize {
        step(sim, Input { fire: true, ..stance });
    }
    step(sim, stance);
    sim.players[0].throw.expect("a throw under way").start
}

/// Seconds from letting go to the grenade leaving the hand, and to the end of the throw
fn times(sim: &mut Sim, from: f32, stance: Input) -> (f32, f32) {
    let mut left = None;
    for _ in 0..600 {
        step(sim, stance);
        if left.is_none() && !sim.thrown.is_empty() {
            left = Some(sim.time - from);
        }
        if sim.players[0].throw.is_none() {
            return (left.expect("the grenade left the hand"), sim.time - from);
        }
    }
    panic!("the throw never ended");
}

/// A time as the ticks show it: on it or the first tick past it
fn on(got: f32, want: f32) -> bool {
    got > want - 0.5 * TICK && got < want + 1.5 * TICK
}

const HARD: f32 = 0.8 * crate::grenade::CHARGE_SECONDS;
const SOFT: f32 = 0.4 * crate::grenade::CHARGE_SECONDS;

#[test]
fn the_hands_swing_releases_where_the_grenade_leaves() {
    if crate::test_data_missing() {
        return;
    }
    let t = Throw::by_motion(10.0, 0.9, throwing::motion_of(0.9, false, None, false), 1.0);
    assert!((t.hand_seconds(10.0 + 0.57) - THROW_SECONDS * THROW_RELEASE).abs() < 1e-3);
    assert!((t.hand_seconds(10.0 + 1.14) - THROW_SECONDS).abs() < 1e-3);
    assert_eq!(Throw::new(10.0, 0.9).hand_seconds(10.25), 0.25);
}

#[test]
fn every_row_has_its_motion_by_stance_power_lean_and_kind_of_man() {
    if crate::test_data_missing() {
        return;
    }
    // (power, low, lean right, terrorist, motion, frames, release frame)
    let table = [
        (0.9, false, None, false, "gr_ov_up", 38, 19),
        (0.6, false, None, false, "gr_un_up", 45, 19),
        (0.9, false, None, true, "gr_ov_up", 38, 19),
        (0.9, true, None, false, "gr_un_cr", 49, 20),
        (0.1, true, None, false, "gr_un_cr", 49, 20),
        (0.9, true, None, true, "rwgc_ov", 86, 46),
        (0.6, true, None, true, "rwgc_ud", 81, 43),
        (0.9, false, Some(false), false, "twgu_p1", 46, 20),
        (0.1, false, Some(true), true, "twgu_pr", 41, 20),
        (0.9, true, Some(false), false, "twgc_pl", 51, 20),
        (0.1, true, Some(true), false, "twgc_pr", 41, 22),
        (0.9, true, Some(false), true, "rwgc_pl", 56, 25),
        (0.1, true, Some(true), true, "rwgc_pr", 53, 28),
    ];
    for (power, low, lean, terrorist, name, frames, release) in table {
        let motion = throwing::motion_of(power, low, lean, terrorist);
        assert_eq!(throwing::name(motion), Some(name), "{power} {low} {lean:?} {terrorist}");
        assert_eq!(MOTIONS.iter().find(|m| m.0 == name).map(|m| m.1), Some(release), "{name}");
        // Unloaded, and with a load of 230
        for stretch in [1.0, reload::stretch(Some(230), 0, false, false)] {
            let t = Throw::by_motion(10.0, power, motion, stretch);
            let (leaves, over) = (t.release() * t.length, t.length);
            assert!((leaves - release as f32 * 0.03 * stretch).abs() < 1e-3, "{name} leaves after {leaves} at {stretch}");
            assert!((over - frames as f32 * 0.03 * stretch).abs() < 1e-3, "{name} is over after {over} at {stretch}");
        }
    }
    assert!((reload::stretch(Some(230), 0, false, false) - 1.2262).abs() < 1e-3);
}

#[test]
fn the_players_throw_goes_by_the_motion_of_his_stance() {
    if crate::test_data_missing() {
        return;
    }
    for (held, crouch, lean, leaves, over) in [
        (HARD, false, None, 0.57, 1.14),
        (SOFT, false, None, 0.57, 1.35),
        (HARD, true, None, 0.60, 1.47),
        (HARD, false, Some(false), 0.60, 1.38),
        (HARD, false, Some(true), 0.60, 1.23),
        (HARD, true, Some(false), 0.60, 1.53),
        (HARD, true, Some(true), 0.66, 1.23),
    ] {
        for ai in [false, true] {
            let mut sim = sim_with(true);
            sim.players[0].ai_played = ai;
            let stance = keys(crouch, lean);
            let from = let_go(&mut sim, held, stance);
            sim.players[0].ai_played = ai;
            let got = times(&mut sim, from, stance);
            assert!(on(got.0, leaves) && on(got.1, over), "ai {ai}, crouch {crouch}, lean {lean:?}: {got:?}, not {leaves} and {over}");
        }
    }
}

#[test]
fn wounds_stretch_the_throw_as_every_motion_of_the_arms() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = sim_with(true);
    sim.players[0].wounds = 4;
    let from = let_go(&mut sim, HARD, keys(false, None));
    let got = times(&mut sim, from, keys(false, None));
    assert!(on(got.0, 0.57 * 1.2) && on(got.1, 1.14 * 1.2), "{got:?}");
}

#[test]
fn without_the_rule_the_throw_keeps_our_two_times() {
    let mut sim = sim_with(false);
    let from = let_go(&mut sim, HARD, keys(false, None));
    let got = times(&mut sim, from, keys(false, None));
    assert!(on(got.0, THROW_SECONDS * THROW_RELEASE) && on(got.1, THROW_SECONDS), "{got:?}");
}

#[test]
fn with_the_modern_handling_only_a_man_the_ai_plays_throws_by_the_motion() {
    if crate::test_data_missing() {
        return;
    }
    for (ai, leaves, over) in [(false, THROW_SECONDS * THROW_RELEASE, THROW_SECONDS), (true, 0.57, 1.14)] {
        let mut sim = sim_with(true);
        (sim.modern_handling, sim.players[0].ai_played) = (true, ai);
        let from = let_go(&mut sim, HARD, keys(false, None));
        let got = times(&mut sim, from, keys(false, None));
        assert!(on(got.0, leaves) && on(got.1, over), "ai {ai}: {got:?}");
    }
    // Bit for bit, the player's own
    let run = |rule: bool| -> Vec<u64> {
        let mut sim = sim_with(rule);
        sim.modern_handling = true;
        (0..900)
            .map(|i| {
                step(&mut sim, Input { fire: i % 200 > 100 && i % 200 < 150, grenade: i == 5, forward: i % 300 < 60, ..keys(false, None) });
                sim.checksum()
            })
            .collect()
    };
    assert_eq!(run(true).iter().zip(&run(false)).position(|(a, b)| a != b), None);
}

#[test]
fn the_fuse_starts_as_the_grenade_leaves_and_a_man_killed_before_keeps_it() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = sim_with(true);
    let from = let_go(&mut sim, HARD, keys(false, None));
    while sim.thrown.is_empty() {
        assert!(sim.time - from < 2.0);
        step(&mut sim, keys(false, None));
    }
    let fuse = sim.thrown[0].grenade.fuse;
    assert!((fuse - crate::grenade::original_fuse_of(None)).abs() < 2.0 * TICK, "{fuse}");

    let mut sim = sim_with(true);
    let_go(&mut sim, HARD, keys(false, None));
    for _ in 0..25 {
        step(&mut sim, keys(false, None));
    }
    assert!(sim.thrown.is_empty(), "0.4 s in, still in the hand");
    sim.hurt_player(0, None, PLAYER_HP * 2.0, [0.0, 100.0, -350.0], Wound::Shot(combat::BodyPart::Torso, combat::Facing::Front), Cause::Terrorist, &mut Vec::new());
    for _ in 0..120 {
        step(&mut sim, keys(false, None));
    }
    assert!(sim.thrown.is_empty());
}

#[test]
fn a_body_is_shown_winding_up_and_then_throwing_by_the_throws_motion() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = sim_with(true);
    step(&mut sim, Input { grenade: true, ..keys(false, None) });
    for _ in 0..90 {
        step(&mut sim, keys(false, None));
    }
    let fire = Input { fire: true, ..keys(false, None) };
    step(&mut sim, fire);
    let shown = sim.throw_shown(0, sim.time).expect("winding up");
    assert_eq!((shown.motion, shown.frame), (Some("gr_un_charge"), Some(0.0)));
    for _ in 0..30 {
        step(&mut sim, fire);
    }
    let shown = sim.throw_shown(0, sim.time).expect("wound up");
    assert_eq!((shown.motion, shown.frame), (Some("gr_un_charge_ref"), Some(9.0)), "held on its last frame");
    step(&mut sim, keys(false, None));
    for _ in 0..19 {
        step(&mut sim, keys(false, None));
    }
    let shown = sim.throw_shown(0, sim.time).expect("throwing");
    // Let go at half the power: the soft throw, some 19 ticks of 45 frames of 0.03 s in
    assert_eq!(shown.motion, Some("gr_un_up"));
    let frame = shown.frame.unwrap();
    assert!((frame - 19.0 * TICK / 0.03).abs() < 1.0 && (shown.share - frame / 44.0).abs() < 0.05, "{frame} {}", shown.share);

    let mut sim = sim_with(false);
    step(&mut sim, Input { grenade: true, ..keys(false, None) });
    for _ in 0..90 {
        step(&mut sim, keys(false, None));
    }
    step(&mut sim, fire);
    assert!(sim.throw_shown(0, sim.time).is_none(), "nothing shown of a wind-up without the rule");
}

/// A man with one grenade of each kind in `kinds` out, and that first one thrown. Returns what the screen said since
fn throw_his_last(sim: &mut Sim, kinds: &[GrenadeDef]) -> Vec<String> {
    sim.players[0].gear.items = kinds.iter().map(|def| crate::sim::arms::Item { def: Rc::new(def.clone()), left: 1, full: 1 }).collect();
    sim.players[0].gear.current = 0;
    sim.players[0].grenades_left = 1;
    let_go(sim, HARD, keys(false, None));
    said(sim, 200, keys(false, None))
}

/// What the screen says in `ticks` ticks of `input`
fn said(sim: &mut Sim, ticks: usize, input: Input) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for _ in 0..ticks {
        step(sim, input);
        let (text, until) = &sim.players[0].message;
        if sim.time < *until && out.last() != Some(text) {
            out.push(text.clone());
        }
    }
    out
}

#[test]
fn after_the_last_grenade_his_hands_stay_empty_until_he_picks() {
    let mut sim = sim_with(true);
    let mut lines = throw_his_last(&mut sim, &[GrenadeDef::frag()]);
    assert!(sim.players[0].equipped_grenade && sim.players[0].grenades_left == 0, "on the slot he threw from");
    assert!(!sim.players[0].shows_grenade());
    let ammo = sim.players[0].ammo;
    lines.extend(said(&mut sim, 60, Input { fire: true, ..keys(false, None) }));
    lines.extend(said(&mut sim, 60, keys(false, None)));
    assert!(sim.players[0].throw.is_none() && sim.players[0].ammo == ammo, "fire does nothing");
    lines.extend(said(&mut sim, 1, Input { grenade: true, ..keys(false, None) }));
    lines.extend(said(&mut sim, 60, keys(false, None)));
    assert_eq!(lines, Vec::<String>::new(), "no line is shown");
    step(&mut sim, Input { gun: true, ..keys(false, None) });
    assert!(!sim.players[0].equipped_grenade, "the gun's key draws the gun");
}

#[test]
fn with_another_kind_left_he_does_not_change_by_himself() {
    let mut sim = sim_with(true);
    let lines = throw_his_last(&mut sim, &[GrenadeDef::frag(), GrenadeDef::flashbang()]);
    assert!(sim.players[0].equipped_grenade && sim.players[0].gear.current == 0 && sim.players[0].grenades_left == 0, "{lines:?}");
    assert_eq!(lines, Vec::<String>::new());
    said(&mut sim, 1, Input { grenade: true, ..keys(false, None) });
    assert!(sim.players[0].gear.current == 1 && sim.players[0].grenades_left == 1, "the grenade key takes the other");
}

#[test]
fn after_his_last_grenade_a_man_of_the_ai_the_modern_handling_and_an_old_game_change_by_themselves() {
    for (rule, modern, ai) in [(false, false, false), (true, true, false), (true, false, true)] {
        let mut sim = sim_with(rule);
        (sim.modern_handling, sim.players[0].ai_played) = (modern, ai);
        let lines = throw_his_last(&mut sim, &[GrenadeDef::frag()]);
        assert!(!sim.players[0].equipped_grenade, "rule {rule}, modern {modern}, ai {ai}");
        assert_eq!(lines.last().map(String::as_str), Some("OUT OF GRENADES"), "rule {rule}, modern {modern}, ai {ai}");
    }
}

#[test]
fn a_man_left_to_the_ai_with_empty_hands_has_them_filled() {
    let mut sim = sim_with(true);
    sim.add_player([100.0, 0.0, -350.0]);
    throw_his_last(&mut sim, &[GrenadeDef::frag()]);
    sim.make_own(0, 1);
    assert!(!sim.players[0].equipped_grenade, "he has his gun out again");
}
