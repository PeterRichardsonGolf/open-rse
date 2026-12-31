//! `rrlab pairs`: the same rounds played with parts of the elite brain off, arm by arm, paired by
//! mission and seed, and what each arm lost and how soon its first man was through a door, with a
//! 95% range for the difference from the first arm. A round is a campaign mission in watch mode,
//! every team on its plan (as `rrlab campaign` plays it), or with a number of terrorists a hunt
//! every team searches (as `rrlab search` plays it). A developer's measure; nothing in the game
//! reads it.

use crate::mission::Difficulty;
use crate::score::{self, Ai, BOOTSTRAP, BOOTSTRAP_SEED, Mission};
use crate::sim::TICK;
use crate::sim::fightlog::FightEvent;

/// A man who falls this soon after another is a second loss, seconds
pub const CLOSE: f32 = 3.0;

/// What one round came to
#[derive(Clone, Debug, Default)]
pub struct Round {
    pub outcome: String,
    /// The condition that failed the mission, when one did
    pub failure: Option<String>,
    pub seconds: f32,
    pub lost: usize,
    pub second: usize,
    /// The room entries that began
    pub begun: usize,
    /// For each room entry a man went through: the seconds from its start to him
    pub through: Vec<f32>,
    /// The mean time of the squad's AI a tick, milliseconds by the wall clock
    pub ai_ms: f32,
    /// How many ticks that mean is over
    pub ticks: usize,
}

/// How many of the falls at `times` (seconds) came within `CLOSE` of the one before
pub fn second_losses(times: &[f32]) -> usize {
    let mut at = times.to_vec();
    at.sort_by(f32::total_cmp);
    at.windows(2).filter(|w| w[1] - w[0] <= CLOSE).count()
}

/// A difference between two arms, and the 95% range of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diff {
    pub diff: f32,
    pub lo: f32,
    pub hi: f32,
}

impl Diff {
    pub fn holds_zero(&self) -> bool {
        self.lo <= 0.0 && 0.0 <= self.hi
    }
}

/// `b` less `a`, round paired with round: each round a (sum, count), an arm's figure its sums over
/// its counts. The range is from the whole rounds drawn again with replacement (`BOOTSTRAP` times,
/// seeded), the same draw for both arms. NaN where an arm has no count.
pub fn paired(a: &[(f32, f32)], b: &[(f32, f32)]) -> Diff {
    let n = a.len().min(b.len());
    let of = |arm: &[(f32, f32)], picks: &[usize]| {
        let (sum, count) = picks.iter().fold((0.0, 0.0), |t, &i| (t.0 + arm[i].0, t.1 + arm[i].1));
        sum / count
    };
    let all: Vec<usize> = (0..n).collect();
    let diff = of(b, &all) - of(a, &all);
    let mut rng = BOOTSTRAP_SEED;
    let mut picks = vec![0; n];
    let mut draws: Vec<f32> = (0..BOOTSTRAP)
        .filter_map(|_| {
            picks.iter_mut().for_each(|p| *p = (crate::util::next_rng(&mut rng) >> 33) as usize % n.max(1));
            let d = of(b, &picks) - of(a, &picks);
            d.is_finite().then_some(d)
        })
        .collect();
    draws.sort_by(f32::total_cmp);
    if n == 0 || draws.is_empty() {
        return Diff { diff, lo: f32::NAN, hi: f32::NAN };
    }
    let at = |q: f32| draws[((draws.len() - 1) as f32 * q).round() as usize];
    Diff { diff, lo: at(0.025), hi: at(0.975) }
}

/// The doorways the teams walked through in one round, and what the entry planner did at each: the
/// mission `m` in watch mode, on its plan, or with `terrorists` given as a hunt every team searches
pub fn census(m: &Mission, seed: u64, terrorists: Option<usize>, seconds: f32) -> Result<Vec<crate::sim::squad::Crossing>, String> {
    let game = set_up(m, seed, score::elite_switches("", false)?, terrorists)?;
    let me = game.slot;
    let mut watcher = crate::campaign_run::Watcher::new(me, crate::campaign_run::GoMode::Auto);
    watcher.deadline = seconds;
    let mut seen = crate::sim::squad::EntryCensus::default();
    let mut rows = Vec::new();
    score::play_watched(game, seconds, true, &mut |sim, squad, _| {
        if terrorists.is_none() {
            watcher.observe(sim, squad);
        }
        seen.watch(sim, squad);
        // (every tick: a round may end at any, and a developer's count can bear it)
        rows = seen.rows(squad);
    });
    Ok(rows)
}

/// The game of one round, the player's man under the AI: the mission on its plan, or with
/// `terrorists` a hunt every team is ordered to search
fn set_up(m: &Mission, seed: u64, switches: crate::sim::squad::Switches, terrorists: Option<usize>) -> Result<score::Game, String> {
    let mut game = match terrorists {
        None => score::live_mission_game(m, seed, Ai::Elite, switches, Difficulty::Medium)?,
        Some(n) => {
            let o = crate::search_lab::Options::default();
            let plan = |file: &std::path::Path, rule: crate::plan::StartRule| {
                let path = crate::mission::default_plan(file)?;
                let plan = crate::plan::read(&path).inspect_err(|e| eprintln!("{e:#}")).ok()?;
                crate::search_lab::regroup(&plan, o.teams, o.size).start(rule)
            };
            score::live_hunt_game(m, seed, Ai::Elite, switches, Difficulty::Medium, n, &plan)?
        }
    };
    let me = game.slot;
    if game.squad.observe(&mut game.sim, me).is_none() {
        return Err("could not start watch mode".into());
    }
    if terrorists.is_some() {
        game.sim.team_search = true;
        let said = game.squad.command(&mut game.sim, me, crate::sim::squad::Command::TeamsSearch(crate::sim::squad::SearchScope::All, false));
        if said != "Search" {
            return Err(format!("the order to search was refused: {said}"));
        }
    }
    Ok(game)
}

/// Plays the mission `m` at `seed` in watch mode with the elite parts named in `off` left out
pub fn play(m: &Mission, seed: u64, off: &str, seconds: f32, terrorists: Option<usize>) -> Result<Round, String> {
    let switches = score::elite_switches(off, false)?;
    let game = set_up(m, seed, switches, terrorists)?;
    let me = game.slot;
    let mut watcher = crate::campaign_run::Watcher::new(me, crate::campaign_run::GoMode::Auto);
    watcher.deadline = seconds;
    let (mut through, mut begun, mut seen) = (Vec::new(), 0, 0);
    let played = score::play_watched(game, seconds, true, &mut |sim, squad, _| {
        if terrorists.is_none() {
            watcher.observe(sim, squad);
        }
        through = squad.entry_times();
        let new = squad.events.get(seen..).unwrap_or_default();
        begun += new.iter().filter(|e| matches!(e, crate::telemetry::AiEvent::Team { step, detail, .. } if step == "Entry" && detail.contains("begins with"))).count();
        seen = squad.events.len();
    });
    let fallen: Vec<f32> = played.deaths.iter().filter_map(|d| match d.death { FightEvent::Death { tick, .. } => Some(tick as f32 * TICK), _ => None }).collect();
    let ai_ms = played.squad_ai_ms.iter().sum::<f32>() / played.squad_ai_ms.len().max(1) as f32;
    Ok(Round { outcome: played.outcome.to_string(), failure: played.failure.clone(), seconds: played.seconds, lost: fallen.len(), second: second_losses(&fallen), begun, through, ai_ms, ticks: played.squad_ai_ms.len() })
}

/// The table of the arms, each a name and its rounds in one order (mission and seed), every arm
/// compared with the first
pub fn report(arms: &[(String, Vec<Round>)]) -> String {
    let lost = |r: &Round| (r.lost as f32, 1.0);
    let second = |r: &Round| (r.second as f32, 1.0);
    let through = |r: &Round| (r.through.iter().sum::<f32>(), r.through.len() as f32);
    let mean = |rounds: &[Round], of: &dyn Fn(&Round) -> (f32, f32)| {
        let t = rounds.iter().map(of).fold((0.0, 0.0), |t, r| (t.0 + r.0, t.1 + r.1));
        t.0 / t.1
    };
    let cleared = |r: &Round| if r.outcome == "won" { (r.seconds, 1.0) } else { (0.0, 0.0) };
    let unfinished = |r: &Round| ((r.outcome == "unfinished") as u32 as f32, 1.0);
    let begun = |r: &Round| (r.begun as f32, 1.0);
    let carried = |r: &Round| (r.through.len() as f32, 1.0);
    let ai = |r: &Round| (r.ai_ms * r.ticks as f32, r.ticks as f32);
    let mut out = String::new();
    for (name, rounds) in arms {
        out += &format!(
            "arm {name}: entries begun {}, carried through {}, time to clear {:.0} s, unfinished {}\n",
            rounds.iter().map(|r| r.begun).sum::<usize>(), rounds.iter().map(|r| r.through.len()).sum::<usize>(), mean(rounds, &cleared), rounds.iter().filter(|r| r.outcome == "unfinished").count()
        );
        out += &format!(
            "arm {name}: {} rounds, men lost a round {:.2}, second losses a round {:.2}, first man through {:.2} s over {} entries, squad AI {:.3} ms a tick, won {}\n",
            rounds.len(), mean(rounds, &lost), mean(rounds, &second), mean(rounds, &through),
            rounds.iter().map(|r| r.through.len()).sum::<usize>(), mean(rounds, &ai), rounds.iter().filter(|r| r.outcome == "won").count()
        );
    }
    let Some(((first, base), rest)) = arms.split_first() else { return out };
    for (name, rounds) in rest {
        let row = |what: &str, of: &dyn Fn(&Round) -> (f32, f32)| {
            let d = paired(&base.iter().map(of).collect::<Vec<_>>(), &rounds.iter().map(of).collect::<Vec<_>>());
            format!("{name} less {first}, {what}: {:+.2} (95% {:+.2} to {:+.2})\n", d.diff, d.lo, d.hi)
        };
        out += &row("men lost a round", &lost);
        out += &row("second losses a round", &second);
        out += &row("seconds to the first man through", &through);
        out += &row("entries begun a round", &begun);
        out += &row("entries carried through a round", &carried);
        out += &row("seconds to clear, rounds won", &cleared);
        out += &row("rounds unfinished a round", &unfinished);
        out += &row("squad AI ms a tick", &ai);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_losses_are_the_falls_within_three_seconds_of_the_one_before() {
        assert_eq!(second_losses(&[]), 0);
        assert_eq!(second_losses(&[10.0]), 0);
        assert_eq!(second_losses(&[20.0, 10.0, 12.5, 30.0, 33.1]), 1);
        assert_eq!(second_losses(&[1.0, 2.0, 3.0]), 2);
    }

    #[test]
    fn two_equal_arms_give_a_range_that_holds_zero() {
        // The same rounds, and the same figures dealt to other rounds
        let a: Vec<(f32, f32)> = (0..40).map(|i| ((i * 7 % 5) as f32, 1.0)).collect();
        let mut b = a.clone();
        assert_eq!(paired(&a, &b), Diff { diff: 0.0, lo: 0.0, hi: 0.0 });
        b.reverse();
        let d = paired(&a, &b);
        assert!(d.holds_zero() && d.lo < 0.0 && d.hi > 0.0, "{d:?}");
    }

    #[test]
    fn a_clear_difference_gives_a_range_without_zero() {
        let a: Vec<(f32, f32)> = (0..30).map(|i| (2.0 + (i % 3) as f32, 1.0)).collect();
        let b: Vec<(f32, f32)> = a.iter().map(|r| (r.0 - 1.0, r.1)).collect();
        let d = paired(&a, &b);
        assert!((d.diff + 1.0).abs() < 1e-5 && !d.holds_zero(), "{d:?}");
    }

    #[test]
    fn times_are_pooled_over_the_entries_and_a_round_with_none_counts_for_none() {
        let a = [(10.0, 2.0), (0.0, 0.0), (3.0, 1.0)];
        let b = [(8.0, 2.0), (5.0, 1.0), (0.0, 0.0)];
        assert!((paired(&a, &b).diff - 0.0).abs() < 1e-5);
        assert!(paired(&[(0.0, 0.0)], &[(0.0, 0.0)]).diff.is_nan());
    }

    #[test]
    fn the_squad_ai_time_is_weighed_by_each_rounds_ticks() {
        let round = |ai_ms: f32, ticks: usize| Round { ai_ms, ticks, ..Round::default() };
        let out = report(&[("a".to_string(), vec![round(1.0, 100), round(0.2, 900)])]);
        assert!(out.contains("squad AI 0.280 ms a tick"), "{out}");
    }

    #[test]
    fn hunts_give_entries_unfinished_rounds_and_the_time_to_clear_of_the_rounds_won() {
        let round = |outcome: &str, seconds: f32, begun: usize, through: Vec<f32>| Round { outcome: outcome.to_string(), seconds, begun, through, ..Round::default() };
        let arms = [
            ("off".to_string(), vec![round("won", 100.0, 0, vec![]), round("unfinished", 900.0, 0, vec![])]),
            ("on".to_string(), vec![round("won", 200.0, 3, vec![1.0, 2.0]), round("won", 300.0, 2, vec![1.0])]),
        ];
        let out = report(&arms);
        assert!(out.contains("entries begun 5, carried through 3"), "{out}");
        assert!(out.contains("time to clear 250 s, unfinished 0"), "{out}");
        assert!(out.contains("time to clear 100 s, unfinished 1"), "{out}");
        assert!(out.contains("rounds unfinished a round: -0.50"), "{out}");
        assert!(out.contains("seconds to clear, rounds won: +150.00"), "{out}");
        assert!(out.contains("entries carried through a round"), "{out}");
    }

}
