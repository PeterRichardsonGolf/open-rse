//! tools/testrun_pack.py builds the tester's session from its own copy of the game's rules: the
//! setup key two cards share a loaded level by, which cards carry on or follow another (and so are
//! held with it), and who judges a card. A copy drifts. This runs `rr --testrun order` on
//! test-runs/ and writes the game's judge of every card, then runs the pack's `AgreesWithTheGame`
//! test on them: it fails when the two say different things of any card. It needs python3 (3.11 or
//! later); without it the test says SKIPPED and goes on, unless RR_REQUIRE_SCENES=1.

use std::process::Command;

#[test]
fn the_pack_tool_orders_holds_and_judges_every_card_as_the_game_does() {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let python = Command::new("python3").args(["-I", "-c", "import tomllib"]).output();
    if !python.is_ok_and(|o| o.status.success()) {
        println!("SKIPPED: needs python3 with tomllib");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the pack's agreement test skipped: no python3 with tomllib");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(["--testrun", "order"])
        .env("RR_TEST_RUNS", "test-runs")
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("XDG_CACHE_HOME", scratch.path().join("cache"))
        .output()
        .expect("rr starts");
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "rr --testrun order failed:\n{stdout}\n{stderr}");
    assert!(stdout.lines().any(|l| l.ends_with("\treload")), "no order lines:\n{stdout}");
    let order = scratch.path().join("order.txt");
    std::fs::write(&order, stdout.as_bytes()).unwrap();
    // The game's own judge of each card
    let lists = rogue_reborn::testrun::load_lists(Some("test-runs")).unwrap();
    let judges: String = lists.iter().flat_map(|l| l.tests.iter().map(move |t| format!("{}/{}\t{}\n", l.id, t.id, format!("{:?}", t.judge).to_lowercase()))).collect();
    let judge_file = scratch.path().join("judges.txt");
    std::fs::write(&judge_file, judges).unwrap();
    let out = Command::new("python3")
        .args(["-I", "tools/test_testrun_pack.py", "-v", "AgreesWithTheGame"])
        .env("RR_ORDER_FILE", &order)
        .env("RR_JUDGE_FILE", &judge_file)
        .env("RR_ORDER_LISTS", "test-runs")
        .output()
        .expect("python3 starts");
    let report = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the pack's copy of the rules disagrees with the game:\n{report}");
    assert!(report.contains("test_every_card_in_the_lists") && report.contains("ok") && !report.contains("skipped"), "the agreement test did not run:\n{report}");
}
