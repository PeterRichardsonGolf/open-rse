//! The PLAN tab's CHECKS side page: what in the plan will not work, then who waits for what, each team's counts
//! and the objectives with the teams that reach them.

use super::plan_checks::{self, Carried, GoalSign, Item, Need, Press};
use super::plan_page::{Cmd, Control, Level, Look, PlanPage, TEAM_NAMES};
use super::ops_layout::R;
use super::plan_layout::Layout;
use crate::mission::{Layout as MissionLayout, Zone};
use crate::objectives::{Happening, Test, VicCond};
use crate::plan::orders::{Kept, What};

const GO_CODES: &str = "GO CODES";
const OBJECTIVES: &str = "OBJECTIVES";

/// What the checks read besides the plan: the men's kit and the mission's goals and zones
#[derive(Debug, Default)]
pub struct Facts {
    pub carried: [Carried; 4],
    pub frag_reach: f32,
    pub needs: Vec<Need>,
    pub signs: Vec<GoalSign>,
    pub start_zone: Vec<Zone>,
    /// Only when a main goal needs it
    pub extraction: Option<Zone>,
}

impl Facts {
    /// What the mission's own files say: its zones, and what its goals need
    pub fn mission(&mut self, layout: &MissionLayout, conditions: &VicCond) {
        self.start_zone = layout.insertions.clone();
        self.needs = plan_checks::needed(layout, conditions);
        let leaves = |h: &Option<Happening>| matches!(h, Some(Happening::Extracted | Happening::ExtractedIfAlive));
        let needed = conditions.conds.iter().filter(|c| c.primary).any(|c| match &c.test {
            Test::Humans { happening, .. } | Test::Actor { happening, .. } => leaves(happening),
            _ => false,
        });
        self.extraction = layout.extraction.filter(|_| needed);
    }
}

/// "1 point", "3 points"
fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn order_word(order: &Kept) -> &'static str {
    let Kept::Known(o) = order else { return "order" };
    match o.what {
        What::Flashbang => "flashbang",
        What::Frag => "frag",
        What::Breach => "breach",
        What::ClearRoom => "clear the room",
        What::Snipe => "snipe",
        What::Cover => "cover",
        What::Defend => "defend",
        What::Object => "mission action",
        What::Wait => "wait",
        What::Look => "look",
        What::OpenDoor => "open the door",
        What::ShootLock => "shoot the lock",
        What::Search => "search",
    }
}

impl PlanPage {
    /// What in the plan will not work
    pub fn problems(&self) -> Vec<Item> {
        let map = self.map();
        // The zones cover every floor: the height is not asked
        let zones = &self.facts.start_zone;
        let zone = |p: [f32; 3]| zones.is_empty() || zones.iter().any(|z| [0, 2].iter().all(|&k| p[k] >= z.min[k] && p[k] <= z.max[k]));
        let room = |p: [f32; 3]| map.and_then(|m| m.room_of(p));
        let f = &self.facts;
        plan_checks::checks(&plan_checks::Input { doc: &self.ed.doc, names: TEAM_NAMES, teams: f.carried, start_zone: &zone, needs: &f.needs, signs: &f.signs, room_of: &room, extraction: f.extraction, frag_reach: f.frag_reach, answers: &self.answers })
    }

    /// Whether every question of the checks has its answer
    pub fn checked(&self) -> bool {
        self.quiet
    }

    /// Ask the worker what the checks still need, never while something is being moved
    pub(super) fn ask_checks(&mut self) {
        let busy = self.busy();
        let Some(worker) = &mut self.worker else {
            // None is made before the level is read, or ever when it cannot be
            self.check_failed = !matches!(self.level, Level::Loading(_));
            self.quiet = self.check_failed;
            return;
        };
        self.check_failed = worker.state() == super::plan_worker::State::Failed;
        if worker.state() != super::plan_worker::State::Ready {
            self.quiet = self.check_failed;
            return;
        }
        if busy {
            return;
        }
        let asks = self.answers.next(&self.ed.doc, |k| worker.pending(k));
        let waiting = [super::plan_worker::Kind::Check, super::plan_worker::Kind::Doors, super::plan_worker::Kind::Throw].into_iter().any(|k| worker.pending(k));
        self.quiet = asks.is_empty() && !waiting;
        for r in asks {
            worker.ask(r);
        }
    }

    /// The page's rows: each item, then what is told besides
    fn check_rows(&self) -> Vec<(String, Cmd, Look)> {
        let doc = &self.ed.doc;
        let note = |words: String| (words, Cmd::Nothing, Look::Note);
        let items = self.problems();
        let mut rows: Vec<(String, Cmd, Look)> = items.iter().enumerate().map(|(i, x)| {
            (x.words.clone(), if x.press == Press::Nothing { Cmd::Nothing } else { Cmd::Item(i) }, Look::Check)
        }).collect();
        if self.check_failed {
            rows.insert(0, note("The check could not run.".to_string()));
        } else if !self.quiet {
            rows.insert(0, note("Checking\u{2026}".to_string()));
        } else if rows.is_empty() {
            rows.push(note("No problems found.".to_string()));
        }
        if self.lost_shown {
            rows.extend(doc.lost.iter().enumerate().map(|(i, x)| (format!("{}: a {} order", TEAM_NAMES.get(x.team as usize).copied().unwrap_or("?"), order_word(&x.order)), Cmd::LostAt(i), Look::Check)));
        }
        let waiting = plan_checks::waiting(doc, TEAM_NAMES);
        if !waiting.is_empty() {
            rows.push(note(GO_CODES.to_string()));
            rows.extend(waiting.into_iter().map(note));
        }
        for (team, name) in TEAM_NAMES.iter().enumerate() {
            let (points, codes) = plan_checks::team_counts(doc, team as u32);
            if points > 0 {
                rows.push(note(format!("{name}: {}, {}", count(points, "point"), count(codes, "go code"))));
            }
        }
        let map = self.map();
        let reached = plan_checks::reached(doc, &self.facts.signs, &|p| map.and_then(|m| m.room_of(p)));
        if !reached.is_empty() {
            rows.push(note(OBJECTIVES.to_string()));
            rows.extend(reached.into_iter().map(|(title, teams)| {
                let who: Vec<&str> = teams.iter().filter_map(|&t| TEAM_NAMES.get(t as usize).copied()).collect();
                note(format!("{title}: {}", if who.is_empty() { "no team".to_string() } else { who.join(", ") }))
            }));
        }
        match plan_checks::on_one_spot(doc) {
            0 => {}
            1 => rows.push(note("1 point on the same spot as the one before".to_string())),
            n => rows.push(note(format!("{n} points on the same spot as the one before"))),
        }
        rows
    }

    pub(super) fn check_controls(&self, l: &Layout, top: f32, out: &mut Vec<Control>) {
        let (u, s) = (l.u, l.side);
        let h = (38.0 * u).round().max(30.0);
        let rows = self.check_rows().into_iter().map(|(words, cmd, look)| Control { r: R::new(0.0, 0.0, 0.0, 0.0), cmd, look, words, right: String::new(), lit: false, enabled: true }).collect();
        // The note under the list keeps its two lines
        self.list_rows(rows, top, s.bottom() - (40.0 * u).round(), h, l, out);
    }

    /// Item `i` of the checks was pressed
    pub(super) fn press_check(&mut self, i: usize) {
        let Some(item) = self.problems().into_iter().nth(i) else { return };
        match item.press {
            Press::Lost => self.lost_shown = !self.lost_shown,
            Press::Go | Press::Team => {
                let Some(team) = item.team else { return };
                self.playing = None;
                self.show_team(team as usize);
                if let Some(k) = item.point.and_then(|id| self.ed.placed(team as usize).iter().position(|p| p.id == id)) {
                    self.choose(k);
                }
            }
            Press::Nothing => {}
        }
    }

    /// The lost order `i` was pressed: its team, and where its point was
    pub(super) fn press_lost(&mut self, i: usize) {
        let Some((team, at)) = self.ed.doc.lost.get(i).map(|x| (x.team, x.at)) else { return };
        self.playing = None;
        self.show_team(team as usize);
        self.go_to(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::plan_checks::Answers;
    use crate::launcher::plan_layout::layout;
    use crate::launcher::plan_page::{tests::page, Side};
    use crate::launcher::plan_worker::{Answer, DoorAt, Leg, PlanWorker, Request, State, Throw, Ways, Why};
    use crate::plan::steps::Grenade;

    fn manned() -> PlanPage {
        let mut p = page();
        let full = Carried { men: 4, flashbangs: 3, frags: 3, charges: 3, unread: false };
        p.facts.carried = [full, full, Carried::default(), Carried::default()];
        p.side = Side::Checks;
        p.quiet = true;
        p
    }

    fn l() -> Layout {
        layout(1920.0, 1080.0, 4, 0, 4)
    }

    fn rows(p: &PlanPage) -> Vec<Control> {
        let l = l();
        p.controls(&l).into_iter().filter(|c| matches!(c.look, Look::Check | Look::Note)).collect()
    }

    fn words(p: &PlanPage) -> Vec<String> {
        rows(p).into_iter().map(|c| c.words).collect()
    }

    fn badge(p: &PlanPage) -> String {
        p.controls(&l()).into_iter().find(|c| c.cmd == Cmd::Side(Side::Checks)).unwrap().right
    }

    #[test]
    fn a_plan_with_nothing_wrong_says_so_and_still_shows_each_teams_counts() {
        let p = manned();
        assert_eq!(badge(&p), "");
        assert_eq!(words(&p), ["No problems found.", "Blue: 3 points, 0 go codes", "Red: 1 point, 0 go codes"]);
    }

    #[test]
    fn the_tab_shows_the_number_of_problems_and_points_on_one_spot_are_no_problem() {
        let mut p = manned();
        p.facts.carried[1].men = 0;
        p.ed.doc.edit(0, |pts| {
            let at = pts[0].at;
            pts[1].at = at;
        });
        assert_eq!(badge(&p), "1");
        let w = words(&p);
        assert_eq!(w[0], "Red has a route but no men");
        assert!(w.contains(&"1 point on the same spot as the one before".to_string()), "{w:?}");
    }

    #[test]
    fn pressing_an_item_goes_to_its_team_and_point() {
        let mut p = manned();
        p.facts.start_zone = vec![Zone::new([1000.0, 0.0, 1000.0], [1100.0, 0.0, 1100.0])];
        let item = rows(&p).into_iter().find(|c| c.words == "Red starts outside the start zone").unwrap();
        p.ed.choose_team(0);
        p.command(item.cmd);
        assert_eq!((p.ed.team, p.ed.chosen()), (1, Some(0)));
    }

    #[test]
    fn a_long_list_scrolls_under_the_pad_and_stays_in_the_side_column() {
        let mut p = manned();
        p.ed.doc.edit(0, |pts| {
            let one = pts[0].clone();
            *pts = (0..40).map(|n| { let mut q = one.clone(); q.at[0] = n as f32 * 100.0; q.id = n + 1; q }).collect();
        });
        p.facts.start_zone = vec![Zone::new([1.0e6, 0.0, 1.0e6], [1.0e6, 0.0, 1.0e6])];
        let asked = Answers::default().next(&p.ed.doc.clone(), |_| false);
        let Some(Request::Check(legs)) = asked.into_iter().next() else { panic!("no legs asked") };
        p.answers.take(&Answer::Check(legs.iter().map(|l| (l.0, Why::NoWay)).collect()));
        let l = layout(1280.0, 720.0, 4, 0, 4);
        let before = p.controls(&l).into_iter().filter(|c| c.look == Look::Check).collect::<Vec<_>>();
        assert!(before.len() < 40 && before.iter().all(|c| l.side.contains(&c.r)));
        p.scroll = 1;
        let after = p.controls(&l).into_iter().filter(|c| c.look == Look::Check).collect::<Vec<_>>();
        assert_ne!(before[0].words, after[0].words);
    }

    #[test]
    fn the_extraction_zone_is_asked_for_only_when_a_main_goal_needs_it() {
        let zone = Zone::new([0.0; 3], [10.0, 0.0, 10.0]);
        let layout = MissionLayout { insertions: vec![zone], extraction: Some(zone), ..MissionLayout::default() };
        let cond = |primary| crate::objectives::Cond { test: Test::Actor { name: "a".into(), happening: Some(Happening::Extracted) }, description: String::new(), failure_text: None, sound: None, limit: None, primary, listed: primary, verdict: crate::objectives::Verdict::Success, side: None, unsaid: false };
        let mut facts = Facts::default();
        facts.mission(&layout, &VicCond { conds: vec![cond(false)], ..VicCond::default() });
        assert_eq!((facts.start_zone.len(), facts.extraction), (1, None));
        facts.mission(&layout, &VicCond { conds: vec![cond(true)], ..VicCond::default() });
        assert_eq!(facts.extraction, Some(zone));
    }

    struct Broken;

    impl Ways for Broken {
        fn leg(&mut self, _: [f32; 3], to: [f32; 3]) -> Result<Leg, Why> {
            if to[0] > 150.0 { Err(Why::NoWay) } else { Ok(Leg { to, way: vec![to] }) }
        }
        fn doors(&mut self, _: [f32; 3]) -> Vec<DoorAt> {
            Vec::new()
        }
        fn throw(&mut self, _: [f32; 3], _: [f32; 3], _: Grenade) -> Result<Throw, Why> {
            Err(Why::Wall)
        }
    }

    #[test]
    fn the_worker_is_asked_and_its_answer_is_listed() {
        let mut p = manned();
        let worker = PlanWorker::with(|| Some(Broken));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while worker.state() == State::Loading && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        p.worker = Some(worker);
        while !words(&p).iter().any(|w| w == "No way leads from Blue 2 to Blue 3") {
            assert!(std::time::Instant::now() < until, "{:?}", words(&p));
            p.poll();
            std::thread::yield_now();
        }
        assert!(p.checked());
    }

    #[test]
    fn checks_say_checking_until_every_answer_is_in_and_say_when_they_could_not_run() {
        let mut p = manned();
        p.quiet = false;
        assert_eq!(words(&p)[0], "Checking\u{2026}");
        assert!(!words(&p).iter().any(|w| w == "No problems found."));
        let worker = PlanWorker::with(|| None::<Broken>);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while worker.state() == State::Loading && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        p.worker = Some(worker);
        p.poll();
        assert_eq!(words(&p)[0], "The check could not run.");
        assert!(!words(&p).iter().any(|w| w == "No problems found."));
    }
}
