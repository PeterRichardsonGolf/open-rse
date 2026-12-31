//! The road from the PLAN tab to the mission: the draft, which plan plays, PLAY, and the game's planning.

use super::super::focus::Action as Pad;
use super::super::plan_page::{Cmd, Dialog, Side};
use super::super::plan_pick::Kind;
use super::super::{launch_plan, plan_pick};
use super::tests::*;
use super::{Ask, Launch, Launcher, PlanReturn};
use super::*;
use crate::plan::orders::{Kept, PlanDoc};

/// `squad_launcher` on the PLAN tab, its page made
fn on_plan(dir: &Path, ctx: &egui::Context) -> Launcher {
    let (mut l, _) = squad_launcher(dir);
    l.rr = PathBuf::from("/bin/true");
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, ctx);
    l
}

fn until_page(l: &mut Launcher, ctx: &egui::Context) {
    for _ in 0..3000 {
        step(l, ctx, vec![]);
        if l.plan_tab.page.is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no PLAN page: {:?} {:?} prompt {:?} last {:?} held {}", l.screen, l.picked, l.prompt, l.last, l.plan_flow.holds(&l.plan_key("M")));
}

/// The first point's go code on the page
fn code(l: &Launcher) -> i32 {
    l.plan_tab.page.as_ref().unwrap().ed.plain().unwrap().code
}

/// Wait for go code Alpha at the chosen point
fn edit(l: &mut Launcher, ctx: &egui::Context) {
    l.plan_tab.page.as_mut().unwrap().command(Cmd::Code(0));
    step(l, ctx, vec![]);
}

fn draft_file(l: &Launcher) -> PathBuf {
    launch_plan::draft_path(&l.data_dir().unwrap(), "M", l.difficulty)
}

fn first_code(file: &Path) -> i32 {
    let doc = crate::plan::orders_file::load(file).unwrap().doc;
    doc.route(0).unwrap()[0].plain().code
}

fn chosen(l: &Launcher) -> (Kind, String) {
    let e = &l.plan_flow.list[l.plan_flow.pick];
    (e.kind, e.name.clone())
}

fn play(l: &mut Launcher, ctx: &egui::Context) {
    l.play(ctx, "M");
    wait_ended(l, ctx);
}

fn last_played(l: &Launcher) -> PathBuf {
    crate::plan::write::milestone_in(&l.data_dir().unwrap())
}

#[test]
fn an_edit_is_written_to_the_draft_and_is_there_on_coming_back() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    assert!(!draft_file(&l).exists(), "looking writes nothing");
    edit(&mut l, &ctx);
    l.go(Screen::Flow(Page::Gear));
    assert_eq!(first_code(&draft_file(&l)), 0, "written before the tab changes");
    l.go(Screen::Flow(Page::Plan));
    step(&mut l, &ctx, vec![]);
    assert_eq!(code(&l), 0);
    assert_eq!(chosen(&l), (Kind::Draft, "Your plan".to_string()));
}

#[test]
fn the_draft_is_written_a_moment_after_the_edit_and_undo_writes_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    for _ in 0..90 {
        step(&mut l, &ctx, vec![]);
    }
    assert_eq!(first_code(&draft_file(&l)), 0);
    l.plan_tab.page.as_mut().unwrap().ed.undo();
    for _ in 0..90 {
        step(&mut l, &ctx, vec![]);
    }
    assert_eq!(first_code(&draft_file(&l)), -1);
}

#[test]
fn another_difficulty_and_back_keeps_the_edit_team_and_floor() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    l.plan_tab.page.as_mut().unwrap().ed.floor = 2;
    let was = l.difficulty;
    l.difficulty = crate::mission::Difficulty::Hard;
    step(&mut l, &ctx, vec![]);
    assert_eq!(first_code(&launch_plan::draft_path(&l.data_dir().unwrap(), "M", was)), 0);
    l.difficulty = was;
    l.plan_tab.page = None;
    until_page(&mut l, &ctx);
    assert_eq!(code(&l), 0);
    assert_eq!(l.plan_tab.page.as_ref().unwrap().ed.floor, 2);
    assert_eq!(chosen(&l).0, Kind::Draft);
}

#[test]
fn play_starts_what_the_tab_shows_with_the_squads_men() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    play(&mut l, &ctx);
    let planned = l.last_planned.clone().expect("a start");
    assert_eq!(planned.plan.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Chavez"]);
    assert_eq!(first_code(&last_played(&l)), 0, "the launched plan holds the edit");
    assert_eq!(crate::plan::read(&last_played(&l)).unwrap().members.len(), 1);
    assert_eq!(files_in(&dir.path().join("scratch/data/launch-plans")), Vec::<String>::new());
}

#[test]
fn another_row_plays_that_row_and_the_first_edit_there_asks_before_it_replaces_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    l.go(Screen::Flow(Page::Gear));
    let other = l.plan_flow.list.iter().position(|e| e.name == "other").unwrap();
    l.choose_plan(other);
    l.choose_plan(other);
    assert_eq!(chosen(&l).1, "other");
    l.go(Screen::Flow(Page::Plan));
    step(&mut l, &ctx, vec![]);
    assert_eq!(code(&l), -1, "the tab shows the row chosen");
    assert_eq!(first_code(&draft_file(&l)), 0, "the draft stays on disk");
    // The rows of this test have no files: the folders read again after the game would not find them
    let rows = (l.plan_flow.list.clone(), l.plan_flow.pick);
    play(&mut l, &ctx);
    assert_eq!(first_code(&last_played(&l)), -1, "PLAY starts the row chosen");
    let key = l.plan_key("M");
    l.plan_flow.refresh(&key, Vec::new, None);
    (l.plan_flow.list, l.plan_flow.pick) = rows;
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, &ctx);
    let p = l.plan_tab.page.as_mut().unwrap();
    p.command(Cmd::Speed(0));
    assert!(p.asking && p.ed.replaces);
    p.command(Cmd::Cancel);
    step(&mut l, &ctx, vec![]);
    assert_eq!(first_code(&draft_file(&l)), 0);
    let p = l.plan_tab.page.as_mut().unwrap();
    p.command(Cmd::Speed(0));
    p.command(Cmd::Agree);
    l.go(Screen::Flow(Page::Gear));
    assert_eq!(first_code(&draft_file(&l)), -1, "replaced");
    assert_eq!(chosen(&l).0, Kind::Draft);
    l.go(Screen::Flow(Page::Plan));
    step(&mut l, &ctx, vec![]);
    let p = l.plan_tab.page.as_mut().unwrap();
    p.command(Cmd::Speed(2));
    assert!(!p.asking, "asked once");
}

#[test]
fn a_draft_that_cannot_be_written_stops_play() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    let folder = draft_file(&l).parent().unwrap().to_path_buf();
    std::fs::write(&folder, b"a file where the folder goes").unwrap();
    edit(&mut l, &ctx);
    l.play(&ctx, "M");
    assert!(l.running.is_none(), "the game was started");
    assert_eq!(l.last.as_deref(), Some(launch_plan::CANNOT_SAVE));
}

/// A saved plan `mine` on disk whose first point has `order`
fn saved_with(l: &mut Launcher, dir: &Path, order: Kept) {
    let plan = l.plan_flow.list[1].plan.clone().unwrap();
    let mut doc = PlanDoc::from_plan(plan);
    doc.edit(0, |p| p[0].orders.push(order));
    let file = dir.join("mine.pln");
    crate::plan::orders_file::save(&doc, &file).unwrap();
    l.plan_flow.list[1].path = Some(file);
}

#[test]
fn a_picked_saved_plan_takes_its_orders_file_with_it() {
    use crate::plan::orders::{Order, Target, Trigger, What};
    let dir = tempfile::tempdir().unwrap();
    let (mut l, _) = squad_launcher(dir.path());
    l.rr = PathBuf::from("/bin/true");
    let ctx = egui::Context::default();
    let order = Order { what: What::Frag, target: Target::Spot([1.0, 2.0, 3.0]), start: Trigger::Now, end: None, who: crate::plan::orders::Who::Team };
    saved_with(&mut l, dir.path(), Kept::Known(order.clone()));
    play(&mut l, &ctx);
    let kept = crate::plan::orders_file::load(&last_played(&l)).unwrap().doc;
    assert_eq!(kept.route(0).unwrap()[0].orders, [Kept::Known(order)]);
}

#[test]
fn an_order_this_version_cannot_do_is_said_before_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let (mut l, _) = squad_launcher(dir.path());
    l.rr = PathBuf::from("/bin/true");
    let ctx = egui::Context::default();
    saved_with(&mut l, dir.path(), Kept::Unknown { raw: "{\"kind\": \"dance\", \"must\": true}".to_string(), must: true });
    l.play(&ctx, "M");
    assert!(l.running.is_none(), "not started before it is said");
    let Some(Ask::PlaySkipping(words)) = l.prompt.clone() else { panic!("{:?}", l.prompt) };
    assert_eq!(words, "This plan has an order this version cannot do. Blue will skip it.");
    step(&mut l, &ctx, vec![]);
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert!(l.running.is_some() || l.last_planned.is_some(), "yes starts it");
}

#[test]
fn the_games_planning_is_handed_the_draft_and_its_answer_is_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    l.open_game_planning(&ctx, "M");
    let handed = l.last_planned.clone().unwrap().doc.unwrap();
    assert_eq!(handed.route(0).unwrap()[0].plain().code, 0);
    assert!(l.specs.last().unwrap().shell_return.as_deref().is_some_and(|w| w.starts_with("launcher_plan:M:medium:")));
    wait_ended(&mut l, &ctx);
    assert_eq!(code(&l), 0, "left unchanged: nothing changes");
    // What comes back: the go code taken off again
    let mut left = handed.clone();
    left.edit(0, |p| p[0] = PlanDoc::from_plan(l.plan_flow.list.iter().find(|e| e.name == "mine").unwrap().plan.clone().unwrap()).route(0).unwrap()[0].clone());
    let (tx, rx) = std::sync::mpsc::channel::<Launch>();
    l.running = Some(rx);
    l.last_planned = Some(Planned { plan: handed.plain_plan(), data: l.data_dir().unwrap(), doc: Some(handed.clone()), edit: Some(l.difficulty) });
    l.last_launch = Some((super::LaunchSpec { mission: "M".into(), ..Default::default() }, None));
    tx.send(Launch::Planned(PlanReturn { left: Some(left), unread: None, squad_plan: None })).unwrap();
    tx.send(Launch::Ended(super::Outcome::Finished { code: 0 })).unwrap();
    step(&mut l, &ctx, vec![]);
    step(&mut l, &ctx, vec![]);
    assert_eq!(code(&l), -1);
    assert!(l.plan_tab.page.as_mut().unwrap().ed.undo());
    assert_eq!(code(&l), 0, "one step");
}

fn page(l: &mut Launcher) -> &mut super::super::plan_page::PlanPage {
    l.plan_tab.page.as_mut().unwrap()
}

/// The PLAN side page's row for `cmd`, chosen
fn pick_row(l: &mut Launcher, ctx: &egui::Context, cmd: Cmd) {
    // (the side tab itself closes a question, so only from another tab)
    let p = page(l);
    if p.side != Side::Plan {
        p.command(Cmd::Side(Side::Plan));
    }
    l.plan_do(cmd);
    step(l, ctx, vec![]);
}

/// A name typed over the one in the field
fn typed(l: &mut Launcher, ctx: &egui::Context, text: &str) {
    step(l, ctx, vec![egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND }]);
    step(l, ctx, vec![egui::Event::Text(text.to_string())]);
}

fn enter(l: &mut Launcher, ctx: &egui::Context) {
    for pressed in [true, false] {
        step(l, ctx, vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
    }
}

fn saved_file(l: &Launcher, name: &str) -> PathBuf {
    launch_plan::saved_dir(&l.data_dir().unwrap()).join(format!("{name}.pln"))
}

#[test]
fn save_as_takes_a_typed_name_and_asks_before_it_replaces_one() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    typed(&mut l, &ctx, "Night");
    enter(&mut l, &ctx);
    assert_eq!(first_code(&saved_file(&l, "Night")), 0, "the ready name is typed over");
    assert_eq!(page(&mut l).message.as_deref(), Some("Saved as Night."));
    assert!(page(&mut l).dialog.is_none());
    page(&mut l).command(Cmd::Code(0));
    save_named(&mut l, &ctx, "Day");
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    typed(&mut l, &ctx, "Night");
    enter(&mut l, &ctx);
    assert_eq!(page(&mut l).dialog, Some(Dialog::Replace { name: "Night".to_string() }));
    assert_eq!(first_code(&saved_file(&l, "Night")), 0, "not before the answer");
    pick_row(&mut l, &ctx, Cmd::ReplaceSaved);
    assert_eq!(first_code(&saved_file(&l, "Night")), -1);
}

fn save_named(l: &mut Launcher, ctx: &egui::Context, name: &str) {
    pick_row(l, ctx, Cmd::SaveAs);
    typed(l, ctx, name);
    enter(l, ctx);
}

/// The plan being worked on, and whether it differs from its file
fn on(l: &mut Launcher) -> Option<(String, bool)> {
    let p = page(l);
    p.current().map(|c| (c.name.clone(), p.unsaved()))
}

#[test]
fn save_writes_the_plan_being_worked_on_without_a_question() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    assert_eq!(on(&mut l), None);
    save_named(&mut l, &ctx, "Night");
    assert_eq!(on(&mut l), Some(("Night".to_string(), false)));
    page(&mut l).command(Cmd::Code(0));
    step(&mut l, &ctx, vec![]);
    assert_eq!(on(&mut l), Some(("Night".to_string(), true)));
    pick_row(&mut l, &ctx, Cmd::Update);
    assert!(page(&mut l).dialog.is_none());
    assert_eq!(page(&mut l).message.as_deref(), Some("Saved Night."));
    assert_eq!(first_code(&saved_file(&l, "Night")), -1);
    assert_eq!(first_code(&launch_plan::backup_of(&l.data_dir().unwrap(), "Night")), 0);
    assert_eq!(on(&mut l), Some(("Night".to_string(), false)));
    // A change taken back differs from the file again, and it is still that plan
    assert!(page(&mut l).ed.undo());
    step(&mut l, &ctx, vec![]);
    assert_eq!(on(&mut l), Some(("Night".to_string(), true)));
}

#[test]
fn save_as_new_offers_the_next_number_and_that_plan_is_then_worked_on() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    save_named(&mut l, &ctx, "Night");
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    assert_eq!(page(&mut l).dialog, Some(Dialog::save_as("Night 2".to_string())));
    enter(&mut l, &ctx);
    assert_eq!(on(&mut l), Some(("Night 2".to_string(), false)));
    // Its own name is no other plan's
    save_named(&mut l, &ctx, "Night 2");
    assert!(page(&mut l).dialog.is_none());
    save_named(&mut l, &ctx, "Night");
    assert_eq!(page(&mut l).dialog, Some(Dialog::Replace { name: "Night".to_string() }));
}

#[test]
fn a_plan_opened_is_the_one_worked_on_until_the_opening_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    save_named(&mut l, &ctx, "Night");
    page(&mut l).command(Cmd::Code(0));
    save_named(&mut l, &ctx, "Day");
    let rows = |l: &Launcher| vec![super::super::plan_page::Saved { name: "Night".into(), when: String::new(), path: saved_file(l, "Night") }];
    let open = rows(&l);
    page(&mut l).ask_on_side(Dialog::Open { rows: open }, 0);
    pick_row(&mut l, &ctx, Cmd::OpenRow(0));
    assert_eq!((code(&l), on(&mut l)), (0, Some(("Night".to_string(), false))));
    assert!(page(&mut l).ed.undo());
    step(&mut l, &ctx, vec![]);
    assert_eq!((code(&l), on(&mut l)), (-1, Some(("Day".to_string(), false))), "SAVE never writes the one plan over the other");
    assert!(page(&mut l).ed.redo());
    step(&mut l, &ctx, vec![]);
    assert_eq!(on(&mut l), Some(("Night".to_string(), false)));
    // A plan from any other folder is not the player's to write over
    let shipped = dir.path().join("shipped.pln");
    std::fs::copy(saved_file(&l, "Day"), &shipped).unwrap();
    page(&mut l).ask_on_side(Dialog::Open { rows: vec![super::super::plan_page::Saved { name: "shipped".into(), when: String::new(), path: shipped }] }, 0);
    pick_row(&mut l, &ctx, Cmd::OpenRow(0));
    assert_eq!((code(&l), on(&mut l)), (-1, None));
}

#[test]
fn the_plan_worked_on_is_known_after_the_launcher_was_closed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    save_named(&mut l, &ctx, "Night");
    let reopen = |l: &mut Launcher| {
        assert!(l.plan_flush());
        // (the list read before the draft was written has no row for it)
        l.plan_flow.mark_stale();
        for _ in 0..3000 {
            step(l, &ctx, vec![]);
            if l.plan_job.is_none() && l.plan_flow.current(&l.plan_key("M")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        l.plan_tab.page = None;
        l.plan_kept = Default::default();
        until_page(l, &ctx);
    };
    reopen(&mut l);
    assert_eq!(on(&mut l), Some(("Night".to_string(), false)));
    page(&mut l).command(Cmd::Code(0));
    step(&mut l, &ctx, vec![]);
    reopen(&mut l);
    assert_eq!(on(&mut l), Some(("Night".to_string(), true)));
}

#[test]
fn the_side_page_has_save_first_once_a_plan_is_worked_on() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    let rows = |l: &mut Launcher| {
        page(l).command(Cmd::Side(Side::Plan));
        let layout = super::super::plan_layout::layout(1280.0, 800.0, 4, 0, 4);
        page(l).controls(&layout).into_iter().map(|c| c.words).filter(|w| w.contains("ave")).collect::<Vec<_>>()
    };
    assert_eq!(rows(&mut l), ["Save as", "Open a saved plan"]);
    save_named(&mut l, &ctx, "Night");
    assert_eq!(rows(&mut l), ["Save", "Save as new", "Open a saved plan"]);
}

#[test]
fn save_as_needs_no_keyboard_and_letters_typed_into_the_name_are_only_letters() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    // (an edit: the draft is the row chosen, which the folders read again keep; this test's other rows have no files)
    edit(&mut l, &ctx);
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    let Some(Dialog::SaveAs { name, .. }) = page(&mut l).dialog.clone() else { panic!("no name field") };
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert!(saved_file(&l, &name).is_file(), "A saves the ready name");
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    let Some(Dialog::SaveAs { name, .. }) = page(&mut l).dialog.clone() else { panic!("no name field") };
    for key in [egui::Key::Q, egui::Key::E, egui::Key::V, egui::Key::F, egui::Key::R] {
        step(&mut l, &ctx, vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }, egui::Event::Text(key.name().to_lowercase())]);
        assert_eq!((l.observe, l.running.is_some()), (false, false), "after {key:?}");
    }
    assert_eq!(l.screen, Screen::Flow(Page::Plan));
    assert_eq!((l.observe, l.running.is_some()), (false, false), "{:?}", l.last);
    assert_eq!(page(&mut l).dialog, Some(Dialog::save_as(format!("{name}qevfr"))));
    step_with(&mut l, &ctx, vec![], vec![Pad::Back]);
    assert!(page(&mut l).dialog.is_none());
    assert_eq!(l.screen, Screen::Flow(Page::Plan), "B closes the field, not the page");
}

#[test]
fn backspace_takes_one_letter_off_the_ready_name() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    let Some(Dialog::SaveAs { name, .. }) = page(&mut l).dialog.clone() else { panic!("no name field") };
    let back = egui::Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    step(&mut l, &ctx, vec![back]);
    let mut left = name.clone();
    left.pop();
    assert_eq!(page(&mut l).dialog, Some(Dialog::save_as(left.clone())));
    step(&mut l, &ctx, vec![egui::Event::Text("b".into())]);
    assert_eq!(page(&mut l).dialog, Some(Dialog::save_as(format!("{left}b"))), "what is typed next goes on from there");
}

#[test]
fn a_saved_plan_opened_is_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    let file = dir.path().join("mine.pln");
    let mine = l.plan_flow.list.iter().position(|e| e.name == "mine").unwrap();
    crate::plan::orders_file::save(&PlanDoc::from_plan(l.plan_flow.list[mine].plan.clone().unwrap()), &file).unwrap();
    l.plan_flow.list[mine].path = Some(file);
    pick_row(&mut l, &ctx, Cmd::OpenList);
    let Some(Dialog::Open { rows }) = page(&mut l).dialog.clone() else { panic!("no list") };
    let at = rows.iter().position(|r| r.name == "mine").unwrap();
    pick_row(&mut l, &ctx, Cmd::OpenRow(at));
    assert_eq!(code(&l), -1);
    assert!(page(&mut l).dialog.is_none());
    assert!(page(&mut l).ed.undo());
    assert_eq!(code(&l), 0);
}

/// Saves the plan on the page as `name` and opens the list with its row lit
fn saved_and_listed(l: &mut Launcher, ctx: &egui::Context, name: &str) -> usize {
    pick_row(l, ctx, Cmd::SaveAs);
    typed(l, ctx, name);
    enter(l, ctx);
    step(l, ctx, vec![]);
    // The list's row for the file just saved
    let mut row = l.plan_flow.list.iter().find(|e| e.path.is_some()).unwrap().clone();
    (row.kind, row.name, row.path) = (Kind::Saved, name.to_string(), Some(saved_file(l, name)));
    l.plan_flow.list.push(row);
    pick_row(l, ctx, Cmd::OpenList);
    let Some(Dialog::Open { rows }) = page(l).dialog.clone() else { panic!("no list") };
    let at = rows.iter().position(|r| r.name == name).unwrap();
    page(l).focus = Some(Side::ALL.len() + at);
    at
}

fn key(l: &mut Launcher, ctx: &egui::Context, key: egui::Key) {
    for pressed in [true, false] {
        step(l, ctx, vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
    }
}

#[test]
fn delete_on_a_saved_plans_row_asks_with_no_lit_and_keeps_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    saved_and_listed(&mut l, &ctx, "Night");
    let file = saved_file(&l, "Night");
    key(&mut l, &ctx, egui::Key::Delete);
    assert!(matches!(&l.prompt, Some(Ask::DeletePlan { name, .. }) if name == "Night"), "{:?}", l.prompt);
    // Enter presses the lit button, which is NO
    step(&mut l, &ctx, vec![]);
    key(&mut l, &ctx, egui::Key::Enter);
    assert_eq!(l.prompt, None);
    assert!(file.is_file());
    key(&mut l, &ctx, egui::Key::Delete);
    step(&mut l, &ctx, vec![]);
    key(&mut l, &ctx, egui::Key::ArrowLeft);
    key(&mut l, &ctx, egui::Key::Enter);
    assert!(!file.exists());
    assert_eq!(page(&mut l).message.as_deref(), Some("Deleted Night."));
    assert!(page(&mut l).current().is_none(), "the open plan is no file's any more");
    assert_eq!(code(&l), 0, "the draft stays");
}

#[test]
fn the_plan_of_another_difficulty_is_offered_and_taken() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    let hard = crate::mission::Difficulty::Hard;
    let mut doc = PlanDoc::from_plan(l.plan_flow.list[1].plan.clone().unwrap());
    doc.edit(0, |p| p[0] = crate::plan::orders::PlanPoint::from_plain(&crate::plan::write::Point { code: 1, ..p[0].plain() }, p[0].id));
    let file = launch_plan::draft_path(&l.data_dir().unwrap(), "M", hard);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    crate::plan::orders_file::save(&doc, &file).unwrap();
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, &ctx);
    page(&mut l).command(Cmd::Side(Side::Plan));
    let layout = super::super::plan_layout::layout(1280.0, 800.0, 4, 0, 4);
    let words: Vec<String> = page(&mut l).controls(&layout).into_iter().filter(|c| layout.side.contains(&c.r) && c.look != super::super::plan_page::Look::Tab).map(|c| c.words).collect();
    let name = l.difficulty_name(hard);
    assert_eq!(words, ["Save as".to_string(), "Open a saved plan".to_string(), launch_plan::use_here_words(&name), "Open in the game's planning".to_string()]);
    pick_row(&mut l, &ctx, Cmd::UseHere(0));
    assert_eq!(code(&l), 1);
    assert!(page(&mut l).ed.undo());
    assert_eq!(code(&l), -1);
}

#[test]
fn the_checks_count_the_men_of_each_team() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    step(&mut l, &ctx, vec![]);
    let men: usize = page(&mut l).facts.carried.iter().map(|c| c.men).sum();
    assert_eq!(men, l.opsgear.as_ref().unwrap().plan_members().len());
    assert!(men > 0);
}

/// What the planning handed over at `l`'s difficulty comes back as `left`
fn comes_back(l: &mut Launcher, ctx: &egui::Context, handed: &PlanDoc, at: crate::mission::Difficulty, left: PlanDoc) {
    let (tx, rx) = std::sync::mpsc::channel::<Launch>();
    l.running = Some(rx);
    l.last_planned = Some(Planned { plan: handed.plain_plan(), data: l.data_dir().unwrap(), doc: Some(handed.clone()), edit: Some(at) });
    l.last_launch = Some((super::LaunchSpec { mission: "M".into(), ..Default::default() }, None));
    tx.send(Launch::Planned(PlanReturn { left: Some(left), unread: None, squad_plan: None })).unwrap();
    tx.send(Launch::Ended(super::Outcome::Finished { code: 0 })).unwrap();
    step(l, ctx, vec![]);
    step(l, ctx, vec![]);
}

/// `doc` with the first point's go code `code`
fn coded(doc: &PlanDoc, code: i32) -> PlanDoc {
    let mut out = doc.clone();
    out.edit(0, |p| p[0] = crate::plan::orders::PlanPoint::from_plain(&crate::plan::write::Point { code, ..p[0].plain() }, p[0].id));
    out
}

#[test]
fn what_the_planning_leaves_goes_to_the_difficulty_it_was_handed_over_at() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    let (at, handed) = (l.difficulty, page(&mut l).ed.doc.clone());
    l.go(Screen::Flow(Page::Gear));
    l.difficulty = crate::mission::Difficulty::Hard;
    comes_back(&mut l, &ctx, &handed, at, coded(&handed, 1));
    let data = l.data_dir().unwrap();
    assert_eq!(first_code(&launch_plan::draft_path(&data, "M", at)), 1);
    assert!(!launch_plan::draft_path(&data, "M", l.difficulty).exists(), "the other difficulty is not written");
}

#[test]
fn a_draft_the_planning_was_not_handed_is_kept_beside_and_an_unchanged_return_leaves_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    l.go(Screen::Flow(Page::Gear));
    let at = l.difficulty;
    // Another plan was handed over, with no page open for it any more
    let other = coded(&page(&mut l).ed.doc.clone(), 2);
    l.plan_tab.page = None;
    let file = draft_file(&l);
    let beside = file.with_file_name(format!("{}.old", file.file_name().unwrap().to_string_lossy()));
    comes_back(&mut l, &ctx, &other, at, other.clone());
    assert_eq!(first_code(&file), 0, "left unchanged: nothing is written");
    assert!(!beside.exists());
    comes_back(&mut l, &ctx, &other, at, coded(&other, 1));
    assert_eq!(first_code(&file), 1);
    assert_eq!(first_code(&beside), 0, "the draft that was there is kept");
}

/// PLAY asks about the orders of the plan "mine", and the row is changed under the question
fn asked_then_changed(l: &mut Launcher, dir: &Path, ctx: &egui::Context) {
    saved_with(l, dir, Kept::Unknown { raw: "{\"kind\": \"dance\", \"must\": true}".to_string(), must: true });
    l.play(ctx, "M");
    assert!(matches!(l.prompt, Some(Ask::PlaySkipping(_))));
    step(l, ctx, vec![]);
}

#[test]
fn a_yes_to_skipped_orders_holds_for_that_one_start_only() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    l.rr = PathBuf::from("/bin/true");
    asked_then_changed(&mut l, dir.path(), &ctx);
    let mine = l.plan_flow.pick;
    let other = l.plan_flow.list.iter().position(|e| e.name == "other").unwrap();
    l.plan_flow.pick = other;
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    wait_ended(&mut l, &ctx);
    let rows = (l.plan_flow.list.clone(), mine);
    let key = l.plan_key("M");
    l.plan_flow.refresh(&key, Vec::new, None);
    (l.plan_flow.list, l.plan_flow.pick) = rows;
    l.play(&ctx, "M");
    assert!(l.running.is_none() && matches!(l.prompt, Some(Ask::PlaySkipping(_))), "asked again: {:?}", l.last);
}

#[test]
fn a_yes_to_skipped_orders_holds_for_the_start_that_waits_for_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    l.rr = PathBuf::from("/bin/true");
    asked_then_changed(&mut l, dir.path(), &ctx);
    let list = l.plan_flow.list.clone();
    let (tx, rx) = std::sync::mpsc::channel::<Vec<plan_pick::PlanEntry>>();
    l.plan_flow.mark_stale();
    l.plan_job = Some((l.plan_key("M"), rx));
    l.plan_job_at = l.plan_flow.generation;
    step_with(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert!(l.running.is_none() && l.prompt.is_none(), "waits for the list");
    tx.send(list).unwrap();
    for _ in 0..30 {
        step(&mut l, &ctx, vec![]);
        if l.running.is_some() || l.prompt.is_some() || l.last_planned.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(l.prompt.is_none(), "not asked twice");
    assert!(l.running.is_some() || l.last_planned.is_some(), "started: {:?}", l.last);
}

/// The plan `mine`, on disk with a hidden order, listed as one made for another kind of mission and adopted
fn adopted_row(l: &mut Launcher, dir: &Path) -> Kept {
    use crate::plan::orders::{Order, Target, Trigger, What, Who};
    let search = Kept::Known(Order { what: What::Search, target: Target::None, start: Trigger::Now, end: None, who: Who::Team });
    saved_with(l, dir, search.clone());
    let e = &mut l.plan_flow.list[1];
    e.kind = Kind::Map;
    e.plan.as_mut().unwrap().mission = "M.TEST".to_string();
    l.plan_flow.pick = 1;
    search
}

#[test]
fn a_plan_of_another_kind_of_mission_is_the_adopted_one_on_the_tab_and_for_play() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    let search = adopted_row(&mut l, dir.path());
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, &ctx);
    assert_eq!(page(&mut l).ed.doc.base.mission, "M.TEST", "the tab");
    assert!(page(&mut l).ed.doc.route(0).unwrap()[0].orders.contains(&search));
    let doc = l.chosen_doc("M").unwrap().expect("its orders go with it");
    assert_eq!(doc.base.mission, "M.TEST", "PLAY");
    assert!(doc.route(0).unwrap()[0].orders.contains(&search));
}

#[test]
fn save_as_writes_the_squad_the_board_shows() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    l.opsgear.as_mut().unwrap().load_roster(vec![man("Price", 0, 0)]);
    step(&mut l, &ctx, vec![]);
    pick_row(&mut l, &ctx, Cmd::SaveAs);
    typed(&mut l, &ctx, "Squad");
    enter(&mut l, &ctx);
    let names = |m: &[crate::plan::Member]| m.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    let saved = crate::plan::read(&saved_file(&l, "Squad")).unwrap().members;
    assert_eq!(names(&saved), names(&l.opsgear.as_ref().unwrap().plan_members()));
}

#[test]
fn a_saved_plan_opened_brings_its_men_and_their_gear() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    let mut price = man("Price", 0, 0);
    price.weapons[0] = "pw_stock.wpn".to_string();
    price.equipment = vec![("ex_breach.eq".to_string(), 2)];
    l.opsgear.as_mut().unwrap().load_roster(vec![price, man("Chavez", 1, 0)]);
    save_named(&mut l, &ctx, "Night");
    let men = |l: &Launcher| {
        let mut m: Vec<_> = l.opsgear.as_ref().unwrap().plan_members().into_iter().map(|m| (m.name, m.team, m.weapons[0].clone(), m.equipment)).collect();
        m.sort();
        m
    };
    let saved = men(&l);
    let open = |l: &mut Launcher| {
        let rows = vec![super::super::plan_page::Saved { name: "Night".into(), when: String::new(), path: saved_file(l, "Night") }];
        page(l).ask_on_side(Dialog::Open { rows }, 0);
        pick_row(l, &ctx, Cmd::OpenRow(0));
    };
    // The same squad: opened at once
    open(&mut l);
    assert!(page(&mut l).dialog.is_none());
    // The men a plan brought, unchanged since: replaced without a question
    l.opsgear.as_mut().unwrap().load_roster(vec![man("Wolf", 0, 0)]);
    open(&mut l);
    assert!(page(&mut l).dialog.is_none());
    assert_eq!(men(&l), saved);
    // A squad the player changed: the first choice only says so
    let og = l.opsgear.as_mut().unwrap();
    og.load_roster(vec![man("Wolf", 0, 0), man("Bogart", 0, 1)]);
    assert!(og.remove_member(1));
    let own = men(&l);
    open(&mut l);
    assert!(page(&mut l).dialog.is_some(), "the list stays open");
    assert!(page(&mut l).message.as_deref().is_some_and(|m| m.contains("replaces your squad")), "{:?}", page(&mut l).message);
    assert_eq!(men(&l), own);
    pick_row(&mut l, &ctx, Cmd::OpenRow(0));
    assert!(page(&mut l).dialog.is_none());
    assert_eq!(men(&l), saved);
    assert_eq!(on(&mut l), Some(("Night".to_string(), false)));
}

/// An edit that cannot be written, and a yes to Quit: the launcher stays and asks
fn quit_and_fail(l: &mut Launcher, ctx: &egui::Context) -> PathBuf {
    let folder = draft_file(l).parent().unwrap().to_path_buf();
    std::fs::write(&folder, b"a file where the folder goes").unwrap();
    edit(l, ctx);
    l.prompt = Some(Ask::Quit);
    step(l, ctx, vec![]);
    let out = step_out(l, ctx, vec![], vec![Pad::Confirm]);
    assert!(!closes(&out), "closed with the edit unwritten");
    assert_eq!(l.prompt, Some(Ask::DraftUnsaved));
    step(l, ctx, vec![]);
    folder
}

#[test]
fn quit_asks_when_the_draft_cannot_be_written_and_tries_again() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    let folder = quit_and_fail(&mut l, &ctx);
    // B leaves the window as it was
    let out = step_out(&mut l, &ctx, vec![], vec![Pad::Back]);
    assert!(!closes(&out) && l.prompt.is_none());
    l.prompt = Some(Ask::DraftUnsaved);
    step(&mut l, &ctx, vec![]);
    let out = step_out(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert!(!closes(&out), "it still cannot be written");
    assert_eq!(l.prompt, Some(Ask::DraftUnsaved));
    step(&mut l, &ctx, vec![]);
    std::fs::remove_file(&folder).unwrap();
    let out = step_out(&mut l, &ctx, vec![], vec![Pad::Confirm]);
    assert!(closes(&out), "written, so it closes");
    assert_eq!(first_code(&draft_file(&l)), 0);
}

#[test]
fn quit_without_saving_closes_and_writes_nothing() {
    for (pad, key) in [(vec![Pad::X], None), (vec![], Some(egui::Key::R))] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_plan(dir.path(), &ctx);
        let folder = quit_and_fail(&mut l, &ctx);
        std::fs::remove_file(&folder).unwrap();
        let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }).into_iter().collect();
        let out = step_out(&mut l, &ctx, events, pad);
        assert!(closes(&out));
        let file = draft_file(&l);
        drop(l);
        assert!(!file.exists());
    }
}

#[test]
fn a_plan_that_cannot_be_read_back_from_the_games_planning_is_kept_and_said() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    // A game that leaves a plan that does not read
    let rr = dir.path().join("junk.sh");
    std::fs::write(&rr, "#!/bin/sh\nfor a in \"$@\"; do f=\"${a##*:}\"; case \"$f\" in *.pln) echo junk > \"$f\";; esac; done\n").unwrap();
    std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
    l.rr = rr;
    l.open_game_planning(&ctx, "M");
    wait_ended(&mut l, &ctx);
    assert_eq!(code(&l), 0, "the draft stays as it was");
    assert_eq!(first_code(&draft_file(&l)), 0);
    let kept = draft_file(&l).with_file_name("m_medium-returned.pln");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "junk\n");
    let said = "The plan from the game's planning could not be read, so yours is as it was; what came back is kept as m_medium-returned.pln beside your draft.";
    assert_eq!(page(&mut l).message.as_deref(), Some(said));
}

#[test]
fn a_chosen_plan_changed_on_disk_is_read_again_while_the_page_has_no_edits() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    let mine = l.plan_flow.list[1].plan.clone().unwrap();
    let file = dir.path().join("mine.pln");
    crate::plan::orders_file::save(&PlanDoc::from_plan(mine.clone()), &file).unwrap();
    l.plan_flow.list[1].path = Some(file.clone());
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, &ctx);
    assert_eq!(code(&l), -1);
    crate::plan::orders_file::save(&coded(&PlanDoc::from_plan(mine), 1), &file).unwrap();
    // The folders read again, as when the window gets the focus back
    let rows = (l.plan_flow.list.clone(), l.plan_flow.pick);
    let key = l.plan_key("M");
    l.plan_flow.mark_stale();
    l.plan_flow.refresh(&key, || rows.0.clone(), None);
    l.plan_flow.pick = rows.1;
    step(&mut l, &ctx, vec![]);
    step(&mut l, &ctx, vec![]);
    assert_eq!(code(&l), 1);
}

#[test]
fn nothing_behind_a_dialog_of_the_tab_answers_the_header_or_the_tab_keys() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    edit(&mut l, &ctx);
    let rows = vec![super::super::plan_page::Saved { name: "a".into(), when: String::new(), path: "a.pln".into() }];
    let dialogs = [Some(Dialog::save_as("a".into())), Some(Dialog::Replace { name: "a".into() }), Some(Dialog::Open { rows }), None];
    for (n, d) in dialogs.into_iter().enumerate() {
        match d {
            Some(d) => page(&mut l).ask_on_side(d, 0),
            None => page(&mut l).asking = true,
        }
        for pad in [Pad::LB, Pad::RB, Pad::Start, Pad::Watch, Pad::X] {
            step_with(&mut l, &ctx, vec![], vec![pad]);
        }
        for key in [egui::Key::Q, egui::Key::E, egui::Key::F, egui::Key::V, egui::Key::Delete] {
            step(&mut l, &ctx, vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
        assert_eq!((l.screen, l.running.is_some(), l.observe), (Screen::Flow(Page::Plan), false, false), "dialog {n}: {:?}", l.last);
        assert_eq!(code(&l), 0, "dialog {n}");
        step_with(&mut l, &ctx, vec![], vec![Pad::Back]);
        assert!(!page(&mut l).modal(), "dialog {n}");
    }
}

#[test]
fn the_games_planning_opens_with_a_team_that_has_no_start_yet() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let (mut l, _) = squad_launcher(dir.path());
    l.rr = PathBuf::from("/bin/true");
    l.opsgear.as_mut().unwrap().load_roster(vec![man("Chavez", 0, 0), man("Price", 1, 0)]);
    l.open_screen(Screen::Flow(Page::Plan));
    until_page(&mut l, &ctx);
    l.open_game_planning(&ctx, "M");
    assert!(l.running.is_some() || l.last_planned.is_some(), "planning opens: {:?}", l.last);
    let handed = l.last_planned.clone().unwrap().plan;
    assert_eq!(handed.members.len(), 2);
    assert!(handed.teams.iter().any(|t| t.number == 1), "a team to plan for");
    wait_ended(&mut l, &ctx);
    // PLAY keeps its check
    l.play(&ctx, "M");
    assert!(l.running.is_none());
}

#[test]
fn a_squad_coming_back_from_planning_loses_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut l = on_plan(dir.path(), &ctx);
    l.open_game_planning(&ctx, "M");
    let handed = l.last_planned.clone().unwrap().doc.unwrap();
    wait_ended(&mut l, &ctx);
    // Five on a team and nine in all, at four a team here
    let mut left = handed.clone();
    left.base.members = (0..9).map(|i| man(&format!("M{i}"), i32::from(i >= 5), if i >= 5 { i - 5 } else { i })).collect();
    let (tx, rx) = std::sync::mpsc::channel::<Launch>();
    l.running = Some(rx);
    l.last_planned = Some(Planned { plan: handed.plain_plan(), data: l.data_dir().unwrap(), doc: Some(handed.clone()), edit: Some(l.difficulty) });
    l.last_launch = Some((super::LaunchSpec { mission: "M".into(), ..Default::default() }, None));
    tx.send(Launch::Planned(PlanReturn { left: Some(left), unread: None, squad_plan: None })).unwrap();
    tx.send(Launch::Ended(super::Outcome::Finished { code: 0 })).unwrap();
    step(&mut l, &ctx, vec![]);
    step(&mut l, &ctx, vec![]);
    l.go(Screen::Flow(Page::Mission));
    step(&mut l, &ctx, vec![]);
    assert_eq!(l.gear().members(), 9);
}
