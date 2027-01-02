//! `rrlab search`: a hunt played with every team searching from the start, and what the teams did to
//! one another: how long two went to one house, the men lost, the terrorists downed, who stood idle.
//! A developer's measure; nothing in the game reads it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::sim::squad::Command;
use crate::plan::{Plan, StartRule};
use crate::score::{self, Ai, Mission};
use crate::sim::TICK;
use crate::eventlog::Actor;
use crate::sim::fightlog::FightEvent;
use crate::sim::squad::search::{SPREAD, SearchScope};

/// A team counts as idle once it has had no sector to go to, or stood where it was, this long (s)
const IDLE_AFTER: f32 = 10.0;

/// The clipping count is taken this often, in ticks: half a second
const CLIP_EVERY: u32 = 30;
/// The opening of a hunt whose dead are looked into, seconds
const EARLY: f32 = 60.0;
/// Health lost this near a frag as it goes off is counted as its doing
const HURT_NEAR: f32 = 1500.0;
/// Men of two teams this near each other are together
const TOGETHER: f32 = 300.0;
/// How near a fallen man another counts as with him, units
const NEAR_MAN: f32 = 1000.0;
/// How long about a death the killer's other shots are counted, seconds
const ABOUT_THEN: f32 = 3.0;
/// A leader this near where he was is standing
const STOOD: f32 = 150.0;
/// How far apart the points of a floor band are
const BAND: f32 = crate::net::tactics::FLOOR;

#[derive(Clone, Debug)]
pub struct Options {
    pub teams: u32,
    pub size: usize,
    pub terrorists: usize,
    pub seconds: f32,
    /// A folder each run's squad events are written to, as JSON lines
    pub events: Option<PathBuf>,
    /// Every man carries flashbangs where the plan's kit gives him smoke grenades
    pub flashbangs: bool,
    /// Count, every half second, how far the living men are in walls, shut leaves and one another
    pub clip: bool,
    /// The rule `body_clearance` on
    pub clearance: bool,
    /// The parts of the Elite AI left out (`score::elite_switches`)
    pub elite_off: String,
}

impl Default for Options {
    fn default() -> Options {
        Options { teams: 4, size: 6, terrorists: 40, seconds: 900.0, events: None, flashbangs: false, clip: false, clearance: false, elite_off: String::new() }
    }
}

/// What one run came to
#[derive(Clone, Debug, Default)]
pub struct Run {
    pub mission: String,
    pub seed: u64,
    pub outcome: String,
    pub seconds: f32,
    pub men: usize,
    pub lost_60: usize,
    pub lost: usize,
    pub terrorists: usize,
    pub down: usize,
    /// Seconds with two searching teams' targets in one house, and in one house or within `SPREAD`
    pub one_house: f32,
    pub near: f32,
    /// Teams that had no sector to go to for over `IDLE_AFTER` with ground left, and that stood
    /// that long with no man firing
    pub idle: usize,
    pub stood: usize,
    pub left: usize,
    pub sectors: usize,
    /// The men who fell in the first `EARLY` seconds
    pub fallen: Vec<Fallen>,
    /// Grenades the men threw, by their file's name
    pub thrown: BTreeMap<String, usize>,
    /// Each man or hostage who lost health as a frag of the men's went off near him
    pub hurt: Vec<String>,
    /// Seconds during which men of two teams were within `TOGETHER` of each other in the open air
    pub together: f32,
    /// When a man first stood under a roof
    pub house_at: Option<f32>,
    /// Terrorists still up at the end in sectors the search held swept
    pub missed: usize,
    /// The clipping count, when asked for
    pub clip: Option<crate::sim::clearance::Clipping>,
    /// The mean wall time of a tick, milliseconds
    pub tick_ms: f32,
}

impl Run {
    pub fn line(&self) -> String {
        let fallen: String = self.fallen.iter().map(|f| format!("\n  fell {} seed {}: at {:.1} s, team {}, own within {NEAR_MAN:.0}: {}, others: {}, killer's other targets: {}",
            self.mission, self.seed, f.at, f.team, f.own, f.others, f.killer_others.map_or("-".to_string(), |n| n.to_string()))).collect();
        let thrown = |name: &str| self.thrown.get(name).copied().unwrap_or(0);
        let hurt: String = self.hurt.iter().map(|h| format!("\n  hurt {} seed {}: {h}", self.mission, self.seed)).collect();
        format!("{} seed {}: {} at {:.0} s, lost {}/{} ({} in 60 s), terrorists {}/{}, one house {:.0} s, near {:.0} s, idle {}, stood {}, sectors left {}/{}, thrown flash {} frag {} smoke {}, hurt {}, together {:.1}%, house at {:.0} s, up in swept {}",
            self.mission, self.seed, self.outcome, self.seconds, self.lost, self.men, self.lost_60, self.down, self.terrorists, self.one_house, self.near, self.idle, self.stood, self.left, self.sectors,
            thrown("Flashbang"), thrown("FragGrenade"), thrown("SmokeGrenade"), self.hurt.len(), 100.0 * self.together / self.seconds.max(1.0), self.house_at.unwrap_or(self.seconds), self.missed) + &hurt + &fallen
    }
}

/// `plan` made over into `teams` teams of `size`: its own men over and over, the first of them the
/// player's, and its own teams' starts, one more team starting beside them
pub fn regroup(plan: &Plan, teams: u32, size: usize) -> Plan {
    let mut out = plan.clone();
    let men: Vec<_> = plan.members.iter().filter(|m| m.team >= 0).collect();
    out.members = (0..teams as usize * size).filter(|_| !men.is_empty()).map(|i| {
        let mut m = men[i % men.len()].clone();
        m.name = format!("{}-{i}", m.name);
        m.avatar = i == 0;
        m.team = (i / size) as i32;
        m.slot = (i % size) as i32;
        m
    }).collect();
    let from: Vec<_> = plan.teams.iter().filter(|t| !t.starts.is_empty()).collect();
    out.teams = (0..teams as usize).filter(|_| !from.is_empty()).map(|k| {
        let mut t = from[k % from.len()].clone();
        t.number = k as u32;
        if k >= from.len() {
            // Beside the others: across the middle of the first two from the third, else off to a side
            let at = |i: usize| from[i].starts[0].0;
            let to = if from.len() >= 3 { let (a, b, c) = (at(0), at(1), at(2)); [a[0] + b[0] - c[0], a[1], a[2] + b[2] - c[2]] } else { let a = t.starts[0].0; [a[0] + STOOD * (k - from.len() + 1) as f32, a[1], a[2]] };
            let moved = t.starts[0].0;
            for s in t.starts.iter_mut() {
                s.0 = [to[0] + s.0[0] - moved[0], to[1], to[2] + s.0[2] - moved[2]];
            }
        }
        t
    }).collect();
    out
}

/// The seeds of a measure: `count` of them from `first`
pub fn seed_range(first: u64, count: u64) -> std::ops::Range<u64> {
    first..first + count
}

/// Each man's smoke grenades made flashbangs, as many of them, as a change of kit on the planning
/// screen would
pub fn flashbangs_for_smoke(plan: &mut Plan) {
    for item in plan.members.iter_mut().flat_map(|m| m.equipment.iter_mut()).filter(|i| i.0.eq_ignore_ascii_case("ex_smoke.eq")) {
        item.0 = "ex_flash.eq".to_string();
    }
}

/// A man of the first `EARLY` seconds who fell
#[derive(Clone, Debug)]
pub struct Fallen {
    pub at: f32,
    pub team: u32,
    /// The living men within `NEAR_MAN` of him as he fell, of his team and of the others
    pub own: usize,
    pub others: usize,
    /// The other men his killer fired on about then, none where no terrorist's shot killed him
    pub killer_others: Option<usize>,
}

/// A man as he stood at one tick
#[derive(Clone, Copy)]
struct Man {
    slot: usize,
    team: u32,
    at: [f32; 3],
    up: bool,
}

/// The living men within `NEAR_MAN` of the man in `slot`: of his team, and of the others
fn about(men: &[Man], slot: usize) -> (usize, usize) {
    let Some(fallen) = men.iter().find(|m| m.slot == slot) else { return (0, 0) };
    let near = |m: &&Man| m.slot != slot && m.up && ((m.at[0] - fallen.at[0]).powi(2) + (m.at[1] - fallen.at[1]).powi(2) + (m.at[2] - fallen.at[2]).powi(2)).sqrt() <= NEAR_MAN;
    let own = men.iter().filter(near).filter(|m| m.team == fallen.team).count();
    (own, men.iter().filter(near).count() - own)
}

/// How many men other than `victim` the shooter fired on within `ABOUT_THEN` of `then`, of `shots`
/// (seconds, shooter, slot shot at)
fn others_shot_at(shots: &[(f32, usize, usize)], killer: usize, victim: usize, then: f32) -> usize {
    let others: BTreeSet<usize> = shots.iter().filter(|s| s.1 == killer && s.2 != victim && (s.0 - then).abs() <= ABOUT_THEN).map(|s| s.2).collect();
    others.len()
}

/// What is kept of one team from tick to tick
#[derive(Default)]
struct Watch {
    no_target: f32,
    stood: f32,
    anchor: [f32; 3],
    was_idle: bool,
    was_stood: bool,
}

/// Plays the hunt `m` at `seed` with the elite teams, all searching from the first tick
pub fn play(m: &Mission, seed: u64, o: &Options) -> Result<Run, String> {
    let switches = score::elite_switches(&o.elite_off, false)?;
    let plan = |file: &std::path::Path, rule: StartRule| {
        let path = crate::mission::default_plan(file)?;
        let plan = crate::plan::read(&path).inspect_err(|e| eprintln!("{e:#}")).ok()?;
        let mut plan = regroup(&plan, o.teams, o.size);
        if o.flashbangs {
            flashbangs_for_smoke(&mut plan);
        }
        plan.start(rule)
    };
    let mut game = score::live_hunt_game(m, seed, Ai::Elite, switches, crate::mission::Difficulty::Medium, o.terrorists, &plan)?;
    let me = game.slot;
    if game.squad.observe(&mut game.sim, me).is_none() {
        return Err("could not start watch mode".into());
    }
    game.sim.team_search = true;
    game.sim.body_clearance = o.clearance;
    game.sim.door_notes.on = true;
    let said = game.squad.command(&mut game.sim, me, Command::TeamsSearch(SearchScope::All, false));
    if said != "Search" {
        return Err(format!("the order to search was refused: {said}"));
    }
    let men: usize = game.squad.teams().map(|t| t.members().len()).sum();
    let mut run = Run { mission: m.label.clone(), seed, men, ..Run::default() };
    let mut watch: BTreeMap<u32, Watch> = BTreeMap::new();
    let mut lines = Vec::new();
    let mut seen = 0;
    let mut down = BTreeSet::new();
    let mut ticks = 0u32;
    let mut clip = o.clip.then(crate::sim::clearance::Clipping::default);
    if clip.is_some() {
        game.sim.clip_hits = Some(Vec::new());
    }
    let mut slots = Vec::new();
    // The grenades in flight that harm, as (number, where), and everyone's health, as of the tick before
    let mut flying: Vec<(u32, [f32; 3])> = Vec::new();
    let mut health: Vec<f32> = Vec::new();
    let mut hostage_health: Vec<(usize, f32)> = Vec::new();
    let mut last_thrown = 0;
    let played = score::play_watched(game, o.seconds, true, &mut |sim, squad, _| {
        ticks += 1;
        if let Some(clip) = clip.as_mut().filter(|_| ticks % CLIP_EVERY == 0) {
            clip.sample(sim);
        }
        for t in sim.thrown.iter().filter(|t| t.flying.id > last_thrown) {
            *run.thrown.entry(t.def.as_ref().map_or("FragGrenade", |d| d.name.as_str()).to_string()).or_default() += 1;
        }
        last_thrown = sim.thrown.iter().map(|t| t.flying.id).fold(last_thrown, u32::max);
        let now_flying: Vec<(u32, [f32; 3])> = sim.thrown.iter().filter(|t| t.def.as_ref().is_none_or(|d| d.class == crate::equipment::Class::Frag && !d.is_smoke())).map(|t| (t.flying.id, t.grenade.pos)).collect();
        let burst: Vec<[f32; 3]> = flying.iter().filter(|f| !now_flying.iter().any(|g| g.0 == f.0)).map(|f| f.1).collect();
        flying = now_flying;
        let hostages: Vec<(usize, f32, [f32; 3])> = sim.rules.as_ref().map_or(Vec::new(), |r| r.hostages.iter().filter_map(|h| sim.npcs.get(h.npc).map(|n| (h.npc, n.health.hp, n.pos))).collect());
        let near = |at: [f32; 3]| burst.iter().map(|b| ((b[0] - at[0]).powi(2) + (b[1] - at[1]).powi(2) + (b[2] - at[2]).powi(2)).sqrt()).filter(|&d| d < HURT_NEAR).min_by(f32::total_cmp);
        for (slot, p) in sim.players.iter().enumerate() {
            if let Some(d) = near(p.player.pos).filter(|_| health.get(slot).is_some_and(|&was| p.hp < was)) {
                run.hurt.push(format!("p{slot} at {:.1} s, {d:.0} from a frag", ticks as f32 * TICK));
            }
        }
        for &(npc, hp, at) in &hostages {
            if let Some(d) = near(at).filter(|_| hostage_health.iter().any(|&(n, was)| n == npc && hp < was)) {
                run.hurt.push(format!("hostage n{npc} at {:.1} s, {d:.0} from a frag", ticks as f32 * TICK));
            }
        }
        health = sim.players.iter().map(|p| p.hp).collect();
        hostage_health = hostages.iter().map(|h| (h.0, h.1)).collect();
        let men: Vec<Man> = squad.teams().enumerate().flat_map(|(k, t)| t.members().iter().map(move |m| (k as u32, m.slot))).chain((!squad.teams().any(|t| t.members().iter().any(|m| m.slot == me))).then_some((0, me)))
            .filter_map(|(team, slot)| sim.players.get(slot).filter(|p| p.active).map(|p| Man { slot, team, at: p.player.pos, up: p.hp > 0.0 && p.respawn_at.is_none() })).collect();
        for m in men.iter().filter(|m| !m.up) {
            if ticks as f32 * TICK <= EARLY && down.insert(m.slot) {
                let (own, others) = about(&men, m.slot);
                run.fallen.push(Fallen { at: ticks as f32 * TICK, team: m.team, own, others, killer_others: None });
                slots.push(m.slot);
            }
        }
        // Men of two teams side by side in the open, and the first of them under a roof
        let up: Vec<Man> = men.iter().filter(|m| m.up).cloned().collect();
        let outside = squad.outdoors(sim, &up.iter().map(|m| m.at).collect::<Vec<_>>());
        if run.house_at.is_none() && outside.contains(&false) {
            run.house_at = Some(ticks as f32 * TICK);
        }
        let beside = |i: usize, j: usize| up[i].team != up[j].team && outside[i] && outside[j] && ((up[i].at[0] - up[j].at[0]).powi(2) + (up[i].at[1] - up[j].at[1]).powi(2) + (up[i].at[2] - up[j].at[2]).powi(2)).sqrt() <= TOGETHER;
        if (0..up.len()).any(|i| (0..i).any(|j| beside(i, j))) {
            run.together += TICK;
        }
        let spy = squad.search_spy(sim);
        let left = squad.sectors_left().unwrap_or(0);
        run.left = left;
        run.sectors = squad.sectors().unwrap_or(0);
        run.missed = squad.up_in_swept(sim);
        let targets: Vec<_> = spy.iter().filter(|t| t.men > 0).filter_map(|t| t.target).collect();
        let (mut house, mut near) = (false, false);
        for (i, a) in targets.iter().enumerate() {
            for b in &targets[..i] {
                let one = a.1.is_some() && a.1 == b.1;
                let beside = ((a.0[0] - b.0[0]).powi(2) + (a.0[2] - b.0[2]).powi(2)).sqrt() < SPREAD && (a.0[1] - b.0[1]).abs() < BAND;
                house |= one;
                near |= one || beside;
            }
        }
        if house { run.one_house += TICK }
        if near { run.near += TICK }
        let hunting = left > 0 && sim.mission_status().is_some_and(|s| s.terrorists_left > 0);
        for t in spy {
            let w = watch.entry(t.number).or_default();
            let Some(at) = t.leader.filter(|_| hunting) else {
                (w.no_target, w.stood) = (0.0, 0.0);
                continue;
            };
            w.no_target = if t.target.is_none() { w.no_target + TICK } else { 0.0 };
            if t.fighting || (at[0] - w.anchor[0]).abs().max((at[2] - w.anchor[2]).abs()) >= STOOD {
                (w.stood, w.anchor) = (0.0, at);
            } else {
                w.stood += TICK;
            }
            w.was_idle |= w.no_target > IDLE_AFTER;
            w.was_stood |= w.stood > IDLE_AFTER;
        }
        if o.events.is_some() {
            lines.extend(squad.events.get(seen..).unwrap_or_default().iter().map(|e| e.to_json()));
            seen = squad.events.len();
        }
    });
    if let Some(dir) = &o.events {
        std::fs::write(dir.join(format!("{}-s{seed}.jsonl", m.label)), lines.join("\n")).map_err(|e| e.to_string())?;
    }
    let shots: Vec<(f32, usize, usize)> = played.log.events.iter().filter_map(|e| match e {
        FightEvent::Shot { tick, shooter: Actor::Npc(n), line: Some(line), .. } => match line.aimed_at {
            Some(Actor::Player(t)) => Some((*tick as f32 * TICK, *n, t)),
            _ => None,
        },
        _ => None,
    }).collect();
    for (fallen, slot) in run.fallen.iter_mut().zip(slots) {
        let killer = played.deaths.iter().find_map(|d| match d.death {
            FightEvent::Death { victim, killer, cause: crate::sim::fightlog::DeathCause::Terrorist, .. } if victim == slot => killer,
            _ => None,
        });
        fallen.killer_others = killer.map(|k| others_shot_at(&shots, k, slot, fallen.at));
    }
    run.clip = clip;
    run.tick_ms = played.tick_ms.iter().sum::<f32>() / played.tick_ms.len().max(1) as f32;
    run.outcome = played.outcome.to_string();
    run.seconds = played.seconds;
    run.lost = played.deaths.len();
    run.lost_60 = played.deaths.iter().filter(|d| matches!(d.death, FightEvent::Death { tick, .. } if tick as f32 * TICK <= EARLY)).count();
    run.terrorists = played.terrorists;
    run.down = played.terrorists_down;
    run.idle = watch.values().filter(|w| w.was_idle).count();
    run.stood = watch.values().filter(|w| w.was_stood).count();
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Member, Team};

    /// A developer's table, run by name (`measure_the_sweeps -- --ignored`): the hunts' starts with no
    /// terrorists, four teams of six all searching, until every sector is swept (or 1200 s): the metres
    /// all the men walked, and the seconds
    #[test]
    #[ignore]
    fn measure_the_sweeps() {
        let o = Options::default();
        for (level, file) in [("rm01", "RM01Med.mdf"), ("cl07", "CL07_THT.tht"), ("cl01", "cl01_tht.tht"), ("cl11", "CL11_THT.tht"), ("rm05", "RM05Med.mdf"), ("rm06", "RM06Med.mdf"), ("bt02", "BT02_THT.tht")] {
            if std::env::var("SWEEP_LEVEL").is_ok_and(|l| l != level) {
                continue;
            }
            let m = Mission { label: level.to_string(), file: file.into() };
            let plan = |file: &std::path::Path, rule: StartRule| {
                let path = crate::mission::default_plan(file)?;
                regroup(&crate::plan::read(&path).ok()?, o.teams, o.size).start(rule)
            };
            let switches = score::elite_switches("", false).unwrap();
            let mut game = match score::live_hunt_game(&m, 1, Ai::Elite, switches, crate::mission::Difficulty::Medium, o.terrorists, &plan) {
                Ok(game) => game,
                Err(e) => {
                    println!("SWEEP {level}: {e}");
                    continue;
                }
            };
            game.sim.npcs.retain(|n| n.mind.is_none());
            game.sim.rules = None;
            let me = game.slot;
            assert!(game.squad.observe(&mut game.sim, me).is_some());
            game.sim.team_search = true;
            game.squad.tactical_on = true;
            game.squad.build_tactical(&game.sim, game.slot);
            assert_eq!(game.squad.command(&mut game.sim, me, Command::TeamsSearch(SearchScope::All, false)), "Search");
            let mut was: Vec<[f32; 3]> = game.sim.players.iter().map(|p| p.player.pos).collect();
            let (mut walked, mut swept_at, mut worst) = (0.0f32, None, std::time::Duration::ZERO);
            for _ in 0..(1200.0 / TICK) as usize {
                let input = game.lead.think(&game.sim, game.nav.as_ref(), me, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
                let began = std::time::Instant::now();
                game.squad.tick(&mut game.sim, me, input);
                worst = worst.max(began.elapsed());
                for (p, was) in game.sim.players.iter().zip(was.iter_mut()) {
                    let step = ((p.player.pos[0] - was[0]).powi(2) + (p.player.pos[2] - was[2]).powi(2)).sqrt();
                    // (a man put back is no walking)
                    if p.active && step < 100.0 {
                        walked += step;
                    }
                    *was = p.player.pos;
                }
                if swept_at.is_none() && game.squad.sectors_left() == Some(0) {
                    swept_at = Some(game.sim.time);
                }
                if game.squad.teams().all(|t| t.searching().is_none()) {
                    break;
                }
            }
            let (all, left) = (game.squad.sectors().unwrap_or(0), game.squad.sectors_left().unwrap_or(0));
            println!("SWEEP {level}: walked {:.0} m, swept {} at {:.0} s, ended {:.0} s, sectors left {left}/{all}, worst tick {:.1} ms", walked / 100.0, if swept_at.is_some() { "all" } else { "not all" }, swept_at.unwrap_or(game.sim.time), game.sim.time, worst.as_secs_f64() * 1000.0);
        }
    }

    #[test]
    fn the_men_about_a_fallen_man_are_counted_by_team_and_only_the_living_near_him() {
        let man = |slot, team, x: f32, up| Man { slot, team, at: [x, 0.0, 0.0], up };
        let men = [man(1, 0, 0.0, false), man(2, 0, 500.0, true), man(3, 0, 900.0, false), man(4, 0, 1500.0, true), man(5, 1, 999.0, true), man(6, 2, 2000.0, true)];
        assert_eq!(about(&men, 1), (1, 1));
    }

    #[test]
    fn a_killers_other_targets_are_the_other_men_he_shot_at_about_that_time() {
        // (seconds, the shooter's number, the slot shot at)
        let shots = [(10.0, 7, 1), (11.0, 7, 2), (12.0, 7, 2), (12.5, 8, 3), (20.0, 7, 4), (13.5, 7, 5)];
        assert_eq!(others_shot_at(&shots, 7, 1, 12.0), 2);
    }

    #[test]
    fn flashbangs_take_the_place_of_each_mans_smoke_grenades_and_of_nothing_else() {
        let kit = |items: &[(&str, u32)]| items.iter().map(|&(f, n)| (f.to_string(), n)).collect::<Vec<_>>();
        let man = |equipment| Member { equipment, ..Member::default() };
        let mut plan = Plan { members: vec![man(kit(&[("ex_frag.eq", 3), ("EX_SMOKE.EQ", 2)])), man(kit(&[("ex_breach.eq", 1)]))], ..Plan::default() };
        flashbangs_for_smoke(&mut plan);
        assert_eq!(plan.members[0].equipment, kit(&[("ex_frag.eq", 3), ("ex_flash.eq", 2)]));
        assert_eq!(plan.members[1].equipment, kit(&[("ex_breach.eq", 1)]));
    }

    #[test]
    fn the_seeds_run_are_as_many_as_asked_from_the_first_asked() {
        assert_eq!(seed_range(1, 3).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(seed_range(25, 2).collect::<Vec<_>>(), [25, 26]);
    }

    #[test]
    fn a_plan_is_made_over_into_teams_of_its_own_men_with_one_player() {
        let man = |name: &str, team| Member { name: name.into(), team, avatar: name == "a", ..Member::default() };
        let team = |number, x| Team { number, starts: vec![([x, 0.0, 0.0], 0)], ..Team::default() };
        let plan = Plan { members: vec![man("a", 0), man("b", 0), man("c", 1), man("d", -1)], teams: vec![team(0, 0.0), team(1, 100.0), team(2, 40.0)], ..Plan::default() };
        let out = regroup(&plan, 4, 6);
        assert_eq!((out.members.len(), out.teams.len()), (24, 4));
        assert_eq!(out.members.iter().filter(|m| m.avatar).count(), 1);
        assert!((0..4).all(|t| out.members.iter().filter(|m| m.team == t).count() == 6));
        let mut names: Vec<_> = out.members.iter().map(|m| m.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 24);
        assert_eq!(out.teams.iter().map(|t| t.number).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(out.teams[3].starts[0].0, [60.0, 0.0, 0.0]);
    }
}
