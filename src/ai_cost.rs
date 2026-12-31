//! A developer's measure of what the AI costs a tick, and the check that a change to make it cheaper
//! leaves the game the same to the bit: a hunt of four teams of six all searching against fifty
//! terrorists, a hash of every man's place, health and ammunition at every 60th tick, and each
//! tick's time by part. Run by name, one hunt a process:
//! `RR_AICOST_MAP=rm15 RR_AICOST_SEED=1 cargo test --release --lib ai_cost -- --ignored --nocapture`
//! `RR_AICOST_MISSION=bt02_asl` takes a mission by name in place of the map's hunt, with its own terrorists and the
//! teams on its plan (`RR_AICOST_SEARCH=1` sends them all searching, as a hunt does).

use crate::score::{self, Ai, Mission};
use crate::sim::squad::Command;
use crate::sim::squad::search::SearchScope;
use crate::sim::TICK;

fn mix(h: &mut u64, v: u32) {
    for b in v.to_le_bytes() {
        *h = (*h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn hash_men(h: &mut u64, sim: &crate::sim::Sim) {
    for p in &sim.players {
        for v in p.player.pos {
            mix(h, v.to_bits());
        }
        mix(h, p.hp.to_bits());
        mix(h, p.ammo);
        mix(h, p.reserve);
    }
    for n in &sim.npcs {
        for v in n.pos {
            mix(h, v.to_bits());
        }
        mix(h, n.floor.to_bits());
        mix(h, n.yaw.to_bits());
        mix(h, n.health.hp.to_bits());
        if let Some(m) = &n.mind {
            mix(h, m.ammo);
            mix(h, m.magazines);
        }
    }
}

fn row(name: &str, xs: &[f32]) {
    let mut v = xs.to_vec();
    v.sort_by(f32::total_cmp);
    let at = |p: f32| v.get(((v.len().max(1) - 1) as f32 * p).round() as usize).copied().unwrap_or(0.0);
    let mean = xs.iter().sum::<f32>() / xs.len().max(1) as f32;
    println!("{name:<12} mean {mean:7.2}  p95 {:7.2}  p99 {:7.2}  worst {:7.2}", at(0.95), at(0.99), at(1.0));
}

/// Seconds this thread has run on a processor, where the system tells (Linux), else 0
fn on_cpu() -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse::<f64>().ok()).map_or(0.0, |ns| ns / 1e9)
}

#[test]
#[ignore = "a developer's measure, run by name"]
fn ai_cost() {
    let var = |name: &str, or: &str| std::env::var(name).unwrap_or_else(|_| or.to_string());
    let map = var("RR_AICOST_MAP", "rm15").to_uppercase();
    let seed: u64 = var("RR_AICOST_SEED", "1").parse().expect("a seed");
    let seconds: f32 = var("RR_AICOST_SECONDS", "180").parse().expect("seconds");
    let named = var("RR_AICOST_MISSION", "");
    let m = match named.as_str() {
        "" => Mission { label: map.clone(), file: format!("{map}_THT.tht").into() },
        name => Mission { label: name.to_uppercase(), file: crate::mission::named(name, crate::mission::Difficulty::Medium).expect("a mission of that name") },
    };
    let map = m.label.clone();
    let search = named.is_empty() || var("RR_AICOST_SEARCH", "") == "1";
    let started = std::time::Instant::now();
    let switches = score::elite_switches("", false).unwrap();
    let plan = |file: &std::path::Path, rule: crate::plan::StartRule| {
        let path = crate::mission::default_plan(file)?;
        let plan = crate::plan::read(&path).ok()?;
        crate::search_lab::regroup(&plan, 4, 6).start(rule)
    };
    let medium = crate::mission::Difficulty::Medium;
    let mut game = match named.as_str() {
        "" => score::live_hunt_game(&m, seed, Ai::Elite, switches, medium, 50, &plan),
        _ => score::live_mission_game_on(&m, seed, Ai::Elite, switches, medium, &plan),
    }
    .unwrap();
    let load_ms = started.elapsed().as_secs_f32() * 1000.0;
    let me = game.slot;
    assert!(game.squad.observe(&mut game.sim, me).is_some(), "no watch mode");
    game.sim.team_search = true;
    if search {
        let said = game.squad.command(&mut game.sim, me, Command::TeamsSearch(SearchScope::All, false));
        assert_eq!(said, "Search");
    }
    let started = std::time::Instant::now();
    game.squad.tactical_on = true;
    game.squad.build_tactical(&game.sim, me);
    let maps_ms = started.elapsed().as_secs_f32() * 1000.0;
    let started = std::time::Instant::now();
    game.sim.ready_nav();
    println!("terrorists' walk grid with the mission: {:.0} ms", started.elapsed().as_secs_f32() * 1000.0);
    let men = game.sim.players.iter().filter(|p| p.active).count();
    println!("{map} seed {seed}: {men} men, {} terrorists, load {load_ms:.0} ms, tactical maps {maps_ms:.0} ms", game.sim.npcs.iter().filter(|n| n.mind.is_some()).count());
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut parts: [Vec<f32>; 7] = Default::default();
    let mut slot = me;
    let mut slowest = Vec::new();
    // What does not hang on how busy the machine is: this thread's time on a processor, and the ray tests
    let (cpu_from, rays_from) = (on_cpu(), crate::combat::RAY_TESTS.with(|n| n.get()));
    crate::hitch::take_notes();
    for tick in 0..(seconds / TICK).round() as usize {
        let input = game.lead.think(&game.sim, game.nav.as_ref(), slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
        crate::hitch::take_notes();
        let started = std::time::Instant::now();
        game.squad.tick(&mut game.sim, slot, input);
        let all = started.elapsed().as_secs_f32() * 1000.0;
        let notes = crate::hitch::take_notes();
        let of = |p: crate::hitch::Phase| notes[p as usize].as_secs_f32() * 1000.0;
        let (players, terrorists, rules) = (of(crate::hitch::Phase::SimPlayers), of(crate::hitch::Phase::SimTerrorists), of(crate::hitch::Phase::SimRules));
        let squad = (all - players - terrorists - rules).max(0.0);
        for (v, x) in parts.iter_mut().zip([squad, terrorists, squad + terrorists, players + rules, all, players, rules]) {
            v.push(x);
        }
        slowest.push((squad + terrorists, tick));
        if let Some(next) = game.squad.hand_over(&mut game.sim, slot) {
            slot = next;
        }
        if (tick + 1) % 60 == 0 {
            hash_men(&mut hash, &game.sim);
        }
        if (tick + 1) % 1800 == 0 {
            println!("hash at {:>3} s: {hash:016x}", (tick + 1) / 60);
        }
        if game.sim.rules.as_ref().is_some_and(|r| r.ended.is_some()) {
            println!("ended at tick {tick}");
            break;
        }
    }
    println!("WORK cpu {:.1} s, ray tests {}", on_cpu() - cpu_from, crate::combat::RAY_TESTS.with(|n| n.get()) - rays_from);
    let up = game.sim.players.iter().filter(|p| p.active && p.hp > 0.0).count();
    let down = game.sim.npcs.iter().filter(|n| n.mind.is_some() && n.health.is_dead()).count();
    println!("HASH {map} seed {seed}: {hash:016x} ({} ticks, {up} men up, {down} terrorists down)", parts[0].len());
    println!("first tick: squad {:.1} ms, terrorists {:.1} ms, all {:.1} ms", parts[0][0], parts[1][0], parts[4][0]);
    for (name, v) in ["squad", "terrorists", "both", "rest", "tick", "players", "rules"].iter().zip(&parts) {
        row(name, &v[1..]);
    }
    slowest.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("slowest ticks: {:?}", &slowest[..slowest.len().min(8)]);
}
