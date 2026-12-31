//! `rrlab campaign` on a real install: CL01 of the Black Ops main campaign at medium, with its HQ plan
//! and every team under the AI, ends with a result or a reason. Skipped without an install (its own
//! process: it switches the engine's search path).

use rogue_reborn::campaign_run::{self as run, Options};
use rogue_reborn::gamedata::{self, Play};
use rogue_reborn::mission::Difficulty;
use rogue_reborn::score::Ai;

fn install() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join("rr-bo-install")))?;
    dir.join("mods").is_dir().then_some(dir)
}

#[test]
fn cl01_plays_through_with_a_result_or_a_reason() {
    let Some(dir) = install() else {
        eprintln!("no Black Ops install (RR_BO_INSTALL): skipped");
        return;
    };
    gamedata::set_root(dir, Play::Campaign("Rainbow Six"));
    let list = run::missions(Difficulty::Medium, &["cl01".to_string()]).expect("the campaign list");
    assert_eq!(list.len(), 1, "cl01 is in the main campaign's list");
    let m = list[0].1.as_ref().unwrap_or_else(|e| panic!("cl01: {e}"));
    let o = Options { difficulty: Difficulty::Medium, ai: Ai::Original, cheats: run::cheat_line("teamgod").unwrap(), seconds: 120.0, go: run::GoMode::Auto, late_finish: true, orders: None };
    let row = run::run_mission("Rainbow Six", m, 1, &o);
    eprintln!("{}", row.line());
    assert!(["won", "lost", "timed out"].contains(&row.result), "{}", row.line());
    assert!(row.won() || !row.why.is_empty(), "no reason: {}", row.line());
    assert!(row.operatives > 0 && !row.analysis.teams.is_empty(), "nothing was watched: {}", row.line());
}
