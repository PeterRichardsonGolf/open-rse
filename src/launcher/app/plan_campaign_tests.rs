//! "Start from a plan?" in a campaign mission: its rows, what a chosen plan brings, who is left off, and what "No
//! plan" keeps.

use super::super::focus::Action as Pad;
use super::super::launch_plan;
use super::tests::*;
use super::*;
use crate::plan::{Member, Plan, Team};

/// A plan of the campaign fixture's CL02 whose team 0 has `men` and a route through `x`
fn plan_of(men: &[Member], x: f32) -> Plan {
    let mut plan = campaign_plan();
    plan.members = men.to_vec();
    plan.teams = vec![Team { number: 0, starts: vec![([1.0, 2.0, 3.0], 0)], steps: vec![format!("MoveTo {x} 2 3 0")], has_plan: true, ..Default::default() }];
    plan
}

fn alpha() -> Member {
    man("Alpha", 0, 0)
}

fn bravo() -> Member {
    man("Bravo", 0, 1)
}

/// The campaign's newest mission entered by RESUME with Bravo's saved health `health`, the plans `saved` on disk
fn resumed(dir: &Path, health: u32, saved: &[(&str, Plan)]) -> (Launcher, egui::Context) {
    let mut l = campaign_launcher_roster(dir, true, health);
    l.rr = PathBuf::from("/bin/true");
    let data = l.data_dir().expect("a data folder");
    std::fs::create_dir_all(launch_plan::saved_dir(&data)).unwrap();
    for (name, plan) in saved {
        crate::plan::write::save(plan, &launch_plan::saved_dir(&data).join(format!("{name}.pln"))).unwrap();
    }
    let ctx = egui::Context::default();
    step(&mut l, &ctx, vec![]);
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert_eq!(l.screen, Screen::Flow(Page::Briefing), "{:?}", l.last);
    step(&mut l, &ctx, vec![]);
    (l, ctx)
}

fn pad(l: &mut Launcher, ctx: &egui::Context, a: Pad) {
    step_with(l, ctx, Vec::new(), vec![a]);
}

fn up(l: &Launcher) -> bool {
    l.plan_ask.up.is_some()
}

/// RB on BRIEFING, then frames until the question is up or the next tab is shown
fn next(l: &mut Launcher, ctx: &egui::Context) {
    pad(l, ctx, Pad::RB);
    for _ in 0..3000 {
        step(l, ctx, vec![]);
        if up(l) || l.screen != Screen::Flow(Page::Briefing) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn row_names(l: &mut Launcher) -> Vec<String> {
    l.ask_rows().into_iter().map(|r| l.ask_text_of(r).0).collect()
}

/// The row `name` chosen with the pad
fn choose(l: &mut Launcher, ctx: &egui::Context, name: &str) {
    let at = row_names(l).iter().position(|n| n == name).unwrap_or_else(|| panic!("no row {name}: {:?}", row_names(l)));
    for _ in l.plan_ask.up.as_ref().expect("asked").cursor..at {
        pad(l, ctx, Pad::Move(super::super::focus::Dir::Down));
    }
    for _ in at..l.plan_ask.up.as_ref().expect("asked").cursor {
        pad(l, ctx, Pad::Move(super::super::focus::Dir::Up));
    }
    pad(l, ctx, Pad::Confirm);
    step(l, ctx, vec![]);
    assert!(!up(l), "answered");
}

fn actors(men: &[Member]) -> Vec<&str> {
    men.iter().map(|m| m.actor.as_str()).collect()
}

fn note(l: &Launcher) -> String {
    l.opsgear.as_ref().and_then(|og| og.note.clone()).unwrap_or_default()
}

/// Every file under `dir` with its bytes
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(files(&e.path()));
        } else {
            out.push((e.path(), std::fs::read(e.path()).unwrap_or_default()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_campaign_mission_asks_with_your_plan_the_saved_plans_and_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = campaign_launcher_roster(dir.path(), true, 0);
    let data = l.data_dir().unwrap();
    // "Your plan" of this mission at the campaign's difficulty (the fixture's campaign is a veteran one)
    let draft = launch_plan::draft_path(&data, "CL02", Difficulty::Medium);
    std::fs::create_dir_all(draft.parent().unwrap()).unwrap();
    crate::plan::write::save(&plan_of(&[alpha()], 5.0), &draft).unwrap();
    std::fs::create_dir_all(launch_plan::saved_dir(&data)).unwrap();
    crate::plan::write::save(&plan_of(&[alpha()], 9.0), &launch_plan::saved_dir(&data).join("mine.pln")).unwrap();
    let ctx = egui::Context::default();
    step(&mut l, &ctx, vec![]);
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    next(&mut l, &ctx);
    assert!(up(&l), "asked: {:?}", l.screen);
    assert_eq!(row_names(&mut l), ["Your plan", "mine", "Default plan", "No plan"]);
}

#[test]
fn a_chosen_plan_brings_its_route_men_and_gear_and_play_hands_them_to_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut mine = alpha();
    mine.weapons = vec!["pw_mine.wpn".to_string(), "none.wpn".to_string()];
    let (mut l, ctx) = resumed(dir.path(), 3, &[("mine", plan_of(&[mine, bravo()], 9.0))]);
    let kept = files(&dir.path().join("mods"));
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
    assert_eq!(actors(&l.opsgear.as_ref().unwrap().plan_members()), ["Alpha.act"], "the dead man's place stays empty");
    assert!(note(&l).contains("Bravo"), "he is named: {:?}", note(&l));
    assert_eq!(files(&dir.path().join("mods")), kept, "choosing writes nothing of the campaign's");
    let (spec, planned) = l.campaign_squad().expect("a squad to play");
    assert_eq!(spec.shell_return.as_deref(), Some("campaign:play:Rainbow Six:camp0000:CL02.mis"));
    assert_eq!(actors(&planned.plan.members), ["Alpha.act"]);
    assert_eq!(planned.plan.members[0].weapons[0], "pw_mine.wpn");
    assert_eq!(planned.plan.teams[0].steps, plan_of(&[], 9.0).teams[0].steps);
}

#[cfg(unix)]
#[test]
fn play_starts_the_game_on_the_chosen_plan() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 3, &[("mine", plan_of(&[alpha(), bravo()], 9.0))]);
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    // A stand-in for rr that keeps the plan file its state names
    let got = dir.path().join("got.pln");
    let rr = dir.path().join("rr.sh");
    std::fs::write(&rr, format!("#!/bin/sh\ncp \"${{3#campaign:play:*.mis:}}\" '{}'\n", got.display())).unwrap();
    std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
    l.rr = rr;
    l.play_squad(&ctx);
    for _ in 0..3000 {
        step(&mut l, &ctx, vec![]);
        if l.running.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let played = crate::plan::read(&got).unwrap_or_else(|e| panic!("no plan reached the game: {e:#} {:?}", l.last));
    assert_eq!(actors(&played.members), ["Alpha.act"]);
    assert_eq!(played.teams[0].steps, plan_of(&[], 9.0).teams[0].steps);
}

#[test]
fn a_wounded_man_stays() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 1, &[("mine", plan_of(&[alpha(), bravo()], 9.0))]);
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    assert_eq!(actors(&l.opsgear.as_ref().unwrap().plan_members()), ["Alpha.act", "Bravo.act"]);
}

#[test]
fn a_man_not_of_this_campaign_is_left_off_and_named() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha(), man("Stranger", 0, 1)], 9.0))]);
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    assert_eq!(actors(&l.opsgear.as_ref().unwrap().plan_members()), ["Alpha.act"]);
    assert!(note(&l).contains("Stranger"), "{:?}", note(&l));
}

#[test]
fn a_plan_with_no_man_left_warns_as_a_squad_without_men() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 2, &[("mine", plan_of(&[bravo()], 9.0))]);
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    assert_eq!(l.opsgear.as_ref().unwrap().members(), 0);
    assert_eq!(l.campaign_squad().err().as_deref(), Some("The roster is empty: put men on it"));
}

#[test]
fn no_plan_and_back_keep_what_play_does() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha()], 9.0))]);
    next(&mut l, &ctx);
    pad(&mut l, &ctx, Pad::Back);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Briefing));
    next(&mut l, &ctx);
    assert!(up(&l), "closing is no answer");
    choose(&mut l, &ctx, "No plan");
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
    assert_eq!(l.opsgear.as_ref().unwrap().members(), 0, "the campaign's men: none put on yet");
    let k = op_at(&l, "Bravo.act");
    l.opsgear.as_mut().unwrap().ops_primary(k);
    let (_, planned) = l.campaign_squad().expect("a squad");
    assert_eq!(actors(&planned.plan.members), ["Bravo.act"]);
    assert_eq!(Some(&planned.plan.teams), l.campaign_base_plan().as_ref().map(|p| &p.teams), "the mission's own route");
}

#[test]
fn asked_once_a_mission_and_not_after_a_man_is_put_on_or_with_the_setting_off() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha()], 9.0))]);
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "No plan");
    pad(&mut l, &ctx, Pad::LB);
    step(&mut l, &ctx, vec![]);
    assert_eq!(l.screen, Screen::Flow(Page::Briefing));
    next(&mut l, &ctx);
    assert!(!up(&l), "once a mission");

    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha()], 9.0))]);
    l.gear().load_roster(vec![alpha(), bravo()]);
    assert!(l.gear().remove_member(0));
    next(&mut l, &ctx);
    assert!(!up(&l), "a squad was built");
    assert_eq!(l.screen, Screen::Flow(Page::Operators));

    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha()], 9.0))]);
    l.options.ask_for_plan = false;
    next(&mut l, &ctx);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn leaving_the_campaign_leaves_no_choice_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, ctx) = resumed(dir.path(), 0, &[("mine", plan_of(&[alpha()], 9.0))]);
    let custom = (l.plan_ask.mark, l.plan_flow.pick, l.plan_flow.list.len());
    next(&mut l, &ctx);
    choose(&mut l, &ctx, "mine");
    l.go(Screen::Home);
    assert!(l.campaign_session.is_none());
    assert_eq!((l.plan_ask.mark, l.plan_flow.pick, l.plan_flow.list.len()), custom, "the custom missions' own are untouched");
    let (c, m) = l.campaign_chosen().map(|(c, m)| (c.clone(), m.clone())).unwrap();
    l.campaign_resume(&c, &m);
    step(&mut l, &ctx, vec![]);
    next(&mut l, &ctx);
    assert!(up(&l), "a new session asks again");
}
