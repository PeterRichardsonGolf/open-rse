//! "Start from a plan?": when it is asked, what each row does, its keys.

use super::super::focus::{Action as Pad, Dir};
use super::super::plan_pick::{Kind, PlanEntry};
use super::plan_ask::Row;
use super::tests::*;
use super::*;
use crate::plan::{Member, Plan, Team};

const UP: Pad = Pad::Move(Dir::Up);
const DOWN: Pad = Pad::Move(Dir::Down);

fn plan(men: &[Member], route: &str) -> Plan {
    Plan { map: "a.map".into(), dir: "A".into(), mission: "A.THT".into(), members: men.to_vec(), teams: vec![Team { number: 0, starts: vec![([0.0; 3], 0)], steps: vec![route.to_string()], has_plan: true, ..Default::default() }], ..Default::default() }
}

fn entry(kind: Kind, name: &str, p: Result<Plan, String>) -> PlanEntry {
    PlanEntry { kind, name: name.to_string(), path: Some(PathBuf::from(format!("/no-such/{name}.pln"))), modified: None, plan: p }
}

fn default_entry() -> PlanEntry {
    entry(Kind::Default, "Default plan", Ok(plan(&[man("Own", 0, 0)], "own route")))
}

fn list() -> Vec<PlanEntry> {
    vec![default_entry(), entry(Kind::Saved, "mine", Ok(plan(&[man("One", 0, 0), man("Two", 0, 1)], "my route"))), entry(Kind::Saved, "broken", Err("the file ends early".into()))]
}

fn key_of(l: &Launcher) -> String {
    format!("M/{:?}", l.difficulty)
}

/// The launcher on BRIEFING with the mission's list `rows` held
fn on_briefing(dir: &Path, ctx: &egui::Context, rows: Vec<PlanEntry>) -> Launcher {
    let mut l = launcher(dir);
    l.rr = PathBuf::from("/bin/true");
    l.had_focus = true;
    let key = key_of(&l);
    l.plan_flow.refresh(&key, || rows, None);
    l.go(Screen::Flow(Page::Briefing));
    step(&mut l, ctx, vec![]);
    step(&mut l, ctx, vec![]);
    l
}

fn pad(l: &mut Launcher, ctx: &egui::Context, a: Pad) {
    step_with(l, ctx, Vec::new(), vec![a]);
}

fn up(l: &Launcher) -> bool {
    l.plan_ask.up.is_some()
}

/// The question opened by RB
fn asked(dir: &Path, ctx: &egui::Context, rows: Vec<PlanEntry>) -> Launcher {
    let mut l = on_briefing(dir, ctx, rows);
    pad(&mut l, ctx, Pad::RB);
    step(&mut l, ctx, vec![]);
    assert!(up(&l), "asked");
    l
}

fn names(l: &Launcher) -> Vec<String> {
    l.opsgear.as_ref().map(|og| og.plan_members().iter().map(|m| m.name.clone()).collect()).unwrap_or_default()
}

fn routes(l: &Launcher) -> Vec<String> {
    let (_, doc, _) = l.plan_of("M").expect("a plan");
    doc.plain_plan().teams.iter().flat_map(|t| t.steps.clone()).collect()
}

fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
    let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    step(l, ctx, vec![egui::Event::PointerMoved(at)]);
    step(l, ctx, vec![b(true)]);
    step(l, ctx, vec![b(false)]);
}

fn key(k: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
}

fn release(k: egui::Key) -> egui::Event {
    key(k, false)
}

fn row_at(l: &Launcher) -> Row {
    l.ask_rows()[l.plan_ask.up.as_ref().unwrap().cursor]
}

#[test]
fn rb_asks_and_the_tab_asked_for_opens_after_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    assert_eq!(l.screen, Screen::Flow(Page::Briefing));
    pad(&mut l, &ctx, Pad::Confirm);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn next_and_a_click_on_each_later_tab_ask_and_open_that_tab() {
    for (word, page) in [("NEXT", Page::Operators), ("OPERATORS", Page::Operators), ("GEAR", Page::Gear), ("PLAN", Page::Plan)] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx, list());
        let at = if word == "NEXT" { l.bpage.next.expect("NEXT").center() } else { ctx.read_response(egui::Id::new(("tab", word))).expect(word).rect.center() };
        click(&mut l, &ctx, at);
        step(&mut l, &ctx, vec![]);
        assert!(up(&l), "{word}");
        assert_eq!(l.screen, Screen::Flow(Page::Briefing), "{word}");
        pad(&mut l, &ctx, Pad::Confirm);
        assert_eq!(l.screen, Screen::Flow(page), "{word}");
    }
}

#[test]
fn not_asked_going_back_with_the_setting_off_or_from_play() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    pad(&mut l, &ctx, Pad::LB);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Mission));
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.options.ask_for_plan = false;
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
    let mut l = on_briefing(dir.path(), &ctx, list());
    pad(&mut l, &ctx, Pad::Start);
    assert!(!up(&l), "PLAY never asks");
}

#[test]
fn asked_with_autos_untouched_squad_and_not_after_a_man_is_changed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.by_the_launcher(|l| l.gear().put_men(vec![man("Auto", 0, 0)]));
    pad(&mut l, &ctx, Pad::RB);
    assert!(up(&l), "AUTO's men are not a squad the player built");
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.gear().load_roster(vec![man("Mine", 0, 0)]);
    let og = l.opsgear.as_mut().unwrap();
    assert!(og.remove_member(0));
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn a_draft_the_launcher_chose_is_asked_and_is_the_first_row() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut rows = list();
    rows.insert(1, entry(Kind::Draft, "Your plan", Ok(plan(&[man("Draft", 0, 0)], "draft route"))));
    let mut l = asked(dir.path(), &ctx, rows);
    assert_eq!(l.ask_rows(), [Row::List(1), Row::List(2), Row::List(3), Row::List(0), Row::Fresh]);
    assert_eq!(row_at(&l), Row::List(1), "the ring starts on Your plan");
    let (name, small, _) = l.ask_text_of(Row::List(1));
    assert_eq!((name.as_str(), small.as_str()), ("Your plan", "not saved  \u{b7}  1 team \u{b7} 1 men"));
    pad(&mut l, &ctx, Pad::Confirm);
    assert_eq!(l.plan_flow.list[l.plan_flow.pick].kind, Kind::Draft);
}

#[test]
fn not_asked_after_a_plan_is_chosen_on_mission() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.choose_plan(1);
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l));
}

#[test]
fn not_asked_with_only_unreadable_plans_and_no_default() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut none = entry(Kind::Default, "Default plan", Err("This mission names no plan".into()));
    none.path = None;
    let mut l = on_briefing(dir.path(), &ctx, vec![none, entry(Kind::Saved, "broken", Err("bad".into()))]);
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn asked_once_a_mission_and_again_after_back_another_mission_or_a_new_session() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    pad(&mut l, &ctx, Pad::Back);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Briefing), "Back stays");
    assert!(names(&l).is_empty(), "and loads nothing");
    pad(&mut l, &ctx, Pad::RB);
    assert!(up(&l), "asked again after Back");
    step(&mut l, &ctx, vec![]);
    let fresh = l.ask_rows().len() - 1;
    l.plan_ask.up.as_mut().unwrap().cursor = fresh;
    pad(&mut l, &ctx, Pad::Confirm);
    l.go(Screen::Flow(Page::Briefing));
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l), "answered");
    // Another mission and back
    l.picked = Some("N".into());
    l.go(Screen::Flow(Page::Mission));
    step(&mut l, &ctx, vec![]);
    l.picked = Some("M".into());
    l.plan_flow.mark_stale();
    let key = key_of(&l);
    l.plan_flow.refresh("N/x", list, None);
    l.plan_flow.refresh(&key, list, None);
    l.go(Screen::Flow(Page::Briefing));
    step(&mut l, &ctx, vec![]);
    pad(&mut l, &ctx, Pad::RB);
    assert!(up(&l), "another mission was picked");
    step(&mut l, &ctx, vec![]);
    pad(&mut l, &ctx, Pad::Confirm);
    // Out of the flow and in again
    l.go(Screen::Home);
    step(&mut l, &ctx, vec![]);
    l.go(Screen::Flow(Page::Briefing));
    step(&mut l, &ctx, vec![]);
    pad(&mut l, &ctx, Pad::RB);
    assert!(up(&l), "a new planning session");
}

#[test]
fn a_list_still_being_read_is_waited_for_on_briefing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.plan_flow.mark_stale();
    let (tx, rx) = mpsc::channel();
    l.plan_job = Some((key_of(&l), rx));
    l.plan_job_at = l.plan_flow.generation;
    pad(&mut l, &ctx, Pad::RB);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Briefing));
    assert_eq!(l.gear().note.as_deref(), Some("Reading the plans"));
    tx.send(list()).unwrap();
    step(&mut l, &ctx, vec![]);
    step(&mut l, &ctx, vec![]);
    assert!(up(&l), "asked when the list is there");
    assert_eq!(l.gear().note, None);
}

#[test]
fn a_list_that_failed_goes_on_without_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.plan_flow.mark_stale();
    let (tx, rx) = mpsc::channel::<Vec<PlanEntry>>();
    l.plan_job = Some((key_of(&l), rx));
    l.plan_job_at = l.plan_flow.generation;
    pad(&mut l, &ctx, Pad::RB);
    drop(tx);
    step(&mut l, &ctx, vec![]);
    step(&mut l, &ctx, vec![]);
    assert!(!up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn a_saved_plan_replaces_autos_men_with_its_own_with_no_second_question() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.by_the_launcher(|l| l.gear().put_men(vec![man("Auto", 0, 0)]));
    pad(&mut l, &ctx, Pad::RB);
    step(&mut l, &ctx, vec![]);
    assert_eq!(row_at(&l), Row::List(1), "the ring starts on the newest saved plan");
    pad(&mut l, &ctx, Pad::Confirm);
    assert_eq!(names(&l), ["One", "Two"]);
    assert_eq!(l.opsgear.as_ref().unwrap().plan_members()[0].weapons, man("One", 0, 0).weapons);
    assert_eq!(routes(&l), ["my route"]);
    assert_eq!(l.screen, Screen::Flow(Page::Operators));
}

#[test]
fn the_default_row_loads_the_default_plans_men_and_route() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    l.plan_ask.up.as_mut().unwrap().cursor = 2;
    assert_eq!(row_at(&l), Row::List(0));
    pad(&mut l, &ctx, Pad::Confirm);
    assert_eq!(names(&l), ["Own"]);
    assert_eq!(routes(&l), ["own route"]);
}

#[test]
fn missions_default_row_loads_the_same_men() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.choose_plan(0);
    assert_eq!(names(&l), ["Own"]);
    l.choose_plan(1);
    l.choose_plan(0);
    assert_eq!(names(&l), ["Own"]);
}

#[test]
fn start_fresh_has_no_route_on_the_plan_tab_or_in_what_play_writes() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    l.plan_ask.up.as_mut().unwrap().cursor = 3;
    assert_eq!(row_at(&l), Row::Fresh);
    assert_eq!(l.ask_text_of(Row::Fresh), ("Start fresh".into(), "an empty plan".into(), true));
    pad(&mut l, &ctx, Pad::Confirm);
    assert_eq!(l.plan_flow.list[l.plan_flow.pick].kind, Kind::Fresh);
    assert!(routes(&l).is_empty());
    let (_, doc, _) = l.plan_of("M").unwrap();
    assert_eq!((doc.base.map.as_str(), doc.base.dir.as_str(), doc.base.mission.as_str()), ("a.map", "A", "A.THT"));
    assert!(doc.base.teams.is_empty() && doc.base.members.is_empty());
    l.play(&ctx, "M");
    wait_ended(&mut l, &ctx);
    let written = l.last_planned.clone().expect("a start").plan;
    assert!(written.teams.iter().all(|t| t.steps.is_empty() && t.orders.is_empty()), "{:?}", written.teams);
}

#[test]
fn start_fresh_takes_a_plans_men_off_and_leaves_autos() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_briefing(dir.path(), &ctx, list());
    l.by_the_launcher(|l| l.gear().put_men(vec![man("Auto", 0, 0)]));
    pad(&mut l, &ctx, Pad::RB);
    step(&mut l, &ctx, vec![]);
    l.plan_ask.up.as_mut().unwrap().cursor = 3;
    pad(&mut l, &ctx, Pad::Confirm);
    assert_eq!(names(&l), ["Auto"]);
}

#[test]
fn the_rows_their_order_and_the_small_lines() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    assert_eq!(l.ask_rows(), [Row::List(1), Row::List(2), Row::List(0), Row::Fresh]);
    assert_eq!(l.ask_text_of(Row::List(1)), ("mine".into(), "1 team \u{b7} 2 men".into(), true));
    assert_eq!(l.ask_text_of(Row::List(2)), ("broken".into(), "cannot be used: the file ends early".into(), false));
    assert_eq!(l.ask_text_of(Row::List(0)).0, "Default plan");
}

#[test]
fn up_wraps_to_start_fresh_only_on_a_fresh_press() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    pad(&mut l, &ctx, DOWN);
    step(&mut l, &ctx, vec![key(egui::Key::ArrowUp, true)]);
    assert_eq!(row_at(&l), Row::List(1));
    step(&mut l, &ctx, vec![key(egui::Key::ArrowUp, true)]);
    assert_eq!(row_at(&l), Row::List(1), "a held key stops at the first row");
    step(&mut l, &ctx, vec![release(egui::Key::ArrowUp)]);
    step(&mut l, &ctx, vec![key(egui::Key::ArrowUp, true)]);
    assert_eq!(row_at(&l), Row::Fresh);
    pad(&mut l, &ctx, DOWN);
    assert_eq!(row_at(&l), Row::Fresh, "the last row stays");
    pad(&mut l, &ctx, UP);
    pad(&mut l, &ctx, UP);
    assert_eq!(row_at(&l), Row::List(2));
    pad(&mut l, &ctx, DOWN);
    assert_eq!(row_at(&l), Row::List(0), "down from the last saved plan is the Default plan");
}

#[test]
fn an_unreadable_row_takes_the_ring_and_refuses_a() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    pad(&mut l, &ctx, DOWN);
    assert_eq!(row_at(&l), Row::List(2));
    pad(&mut l, &ctx, Pad::Confirm);
    assert!(up(&l));
    assert_eq!(l.screen, Screen::Flow(Page::Briefing));
}

#[test]
fn the_tick_is_kept_only_with_a_chosen_row() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    pad(&mut l, &ctx, Pad::X);
    assert!(l.plan_ask.up.as_ref().unwrap().tick);
    pad(&mut l, &ctx, Pad::Back);
    assert!(l.options.ask_for_plan, "Back leaves the setting on");
    pad(&mut l, &ctx, Pad::RB);
    step(&mut l, &ctx, vec![]);
    assert!(!l.plan_ask.up.as_ref().unwrap().tick, "the tick was forgotten");
    step(&mut l, &ctx, vec![key(egui::Key::R, true)]);
    pad(&mut l, &ctx, Pad::Confirm);
    assert!(!l.options.ask_for_plan);
    let kept = super::super::options::load(&l.options_file().unwrap());
    assert!(!kept.ask_for_plan, "written");
}

#[test]
fn a_click_on_a_row_chooses_it_and_a_click_outside_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = asked(dir.path(), &ctx, list());
    click(&mut l, &ctx, egui::Pos2::new(5.0, 5.0));
    assert!(up(&l));
    let at = ctx.read_response(egui::Id::new(("plan-ask-row", 0usize))).expect("a row").rect.center();
    click(&mut l, &ctx, at);
    assert!(!up(&l));
    assert_eq!(names(&l), ["One", "Two"]);
}

#[test]
fn the_men_that_will_not_fit_are_counted_at_the_team_size() {
    let eight: Vec<Member> = (0..2).flat_map(|t| (0..6).map(move |s| man(&format!("M{t}{s}"), t, s))).collect();
    let rows = vec![default_entry(), entry(Kind::Saved, "big", Ok(plan(&eight, "r")))];
    for (size, over) in [(4usize, Some("2 teams \u{b7} 6+6 men, 4 will not fit")), (6, None)] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx, rows.clone());
        l.men = size;
        l.gear().set_team_size(size);
        let small = l.ask_text_of(Row::List(1)).1;
        assert_eq!(small, over.unwrap_or("2 teams \u{b7} 6+6 men"), "team size {size}");
    }
}

#[test]
fn twenty_plans_scroll_and_the_ring_stays_in_view() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut rows = vec![default_entry()];
    rows.extend((0..20).map(|i| entry(Kind::Saved, &format!("{i:02} {}", "a long plan name ".repeat(3)), Ok(plan(&[man("A", 0, 0)], "r")))));
    let mut l = asked(dir.path(), &ctx, rows);
    for _ in 0..19 {
        pad(&mut l, &ctx, DOWN);
    }
    step(&mut l, &ctx, vec![]);
    let last = ctx.read_response(egui::Id::new(("plan-ask-row", 19usize))).expect("the row").rect;
    let fixed = ctx.read_response(egui::Id::new(("plan-ask-row", 20usize))).expect("the default row").rect;
    assert!(last.bottom() <= fixed.top() && last.height() > 0.0, "{last:?} {fixed:?}");
}

#[test]
fn the_question_fits_a_small_window_and_a_long_name_is_cut_for_the_small_line() {
    let cut = mission_page::cut_name("abcdefghij", 6.0, |t| t.chars().count() as f32);
    assert_eq!(cut, "abc...");
    assert_eq!(mission_page::cut_name("abc", 6.0, |t| t.chars().count() as f32), "abc");
    let u = 640.0 / 1080.0;
    let size = plan_ask::panel_size([1024.0, 640.0], u, 20, 2);
    assert!(size[0] <= 1024.0 && size[1] <= 640.0, "{size:?}");
    assert_eq!(plan_ask::panel_size([1920.0, 1080.0], 1.0, 3, 2), [1040.0, 389.0]);
}

#[test]
fn your_plan_says_the_saved_plan_it_still_is() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut rows = list();
    let held = plan(&[man("Draft", 0, 0)], "draft route");
    rows.insert(1, entry(Kind::Draft, "Your plan", Ok(held.clone())));
    let mut l = asked(dir.path(), &ctx, rows);
    let data = l.data_dir().unwrap();
    let doc = crate::plan::orders::PlanDoc::from_plan(held);
    let mut draft = super::super::launch_plan::Draft::open(&data, "M", l.difficulty, || Some(doc.clone())).unwrap();
    draft.current = Some(super::super::launch_plan::Current { name: "mine".into(), mark: super::super::launch_plan::mark(&doc) });
    l.plan_kept.drafts.insert(key_of(&l), draft);
    assert!(l.ask_text_of(Row::List(1)).1.starts_with("saved as mine  \u{b7}  "), "{:?}", l.ask_text_of(Row::List(1)));
}

#[test]
fn one_plan_above_the_rule_is_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let one = vec![default_entry(), entry(Kind::Saved, "mine", Ok(plan(&[man("One", 0, 0)], "my route")))];
    let mut l = asked(dir.path(), &ctx, one);
    step(&mut l, &ctx, vec![]);
    assert_eq!(row_at(&l), Row::List(1));
}
