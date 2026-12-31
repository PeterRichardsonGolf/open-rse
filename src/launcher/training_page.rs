//! The launcher's TRAINING page, which HOME's TRAINING opens: the skill sets on the left, the chosen set's courses in
//! the middle, the chosen course's pictures (a new one every few seconds) and its words on the right, and LOAD, OPTIONS
//! and MAIN MENU below. LOAD on a course that is a plan starts the game at once; on a course with a mission file it
//! opens the planning pages (BRIEFING) for it, with the roster's eight places. Up and down choose in a list, Left and
//! Right go between the lists, Down past the last course goes to the buttons, A loads (on a set: goes to its courses),
//! Start loads, B goes HOME; a click chooses a row or uses a button, a right-click is a Back.

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Vec2};

use super::super::bitmap_text::Typeface;
use super::super::catalog::Mode;
use super::super::draw::{Cx, Ink};
use super::super::flow::Screen;
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::ops_gear::{self, Page as Tab};
use super::super::ops_layout as lay;
use super::super::prompts::{self, Glyphs};
use super::super::recent::{self, Recent};
use super::super::run::LaunchSpec;
use super::super::tokens::{ACCENT, BG, BODY, DIM, PANEL, RADIUS, SELECTED, TEXT};
use super::super::widgets;
use super::mission_page::{Preview, NO_PICTURE, REPAINT_MS};

/// The page's zones: the skill sets, the courses, the button row
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    Sets,
    #[default]
    Courses,
    Buttons,
}

/// The page's own state, kept while the launcher runs
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The skill set chosen and its course chosen (places in the catalog's lists)
    pub set: usize,
    pub course: usize,
    pub zone: Zone,
    /// The button row's item with the ring (in the Buttons zone)
    pub row: Option<usize>,
    /// The chosen course's picture cycle
    pub preview: Preview,
    /// Where the set rows and the course rows were drawn last frame
    pub set_rects: Vec<Rect>,
    pub course_rects: Vec<Rect>,
}

impl Page {
    /// The skill set `set` chosen: its first course with it
    fn choose_set(&mut self, set: usize) {
        if set != self.set {
            self.set = set;
            self.course = 0;
        }
    }
}

/// What an action on the page asks of the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Home,
    Load,
    Options,
}

/// The action `a` on the lists: `sets` skill sets, `courses(set)` courses in each
pub fn act(p: &mut Page, a: Action, sets: usize, courses: impl Fn(usize) -> usize) -> Out {
    let n = courses(p.set);
    match (p.zone, a) {
        (_, Action::Back) => return Out::Home,
        (_, Action::Start) if n > 0 => return Out::Load,
        (Zone::Sets, Action::Move(Dir::Up)) => p.choose_set(p.set.saturating_sub(1)),
        (Zone::Sets, Action::Move(Dir::Down)) => p.choose_set((p.set + 1).min(sets.saturating_sub(1))),
        (Zone::Sets, Action::Move(Dir::Right) | Action::Confirm) => p.zone = Zone::Courses,
        (Zone::Courses, Action::Move(Dir::Up)) => p.course = p.course.saturating_sub(1),
        (Zone::Courses, Action::Move(Dir::Down)) => {
            if p.course + 1 < n {
                p.course += 1;
            } else {
                p.zone = Zone::Buttons;
                p.row = Some(0);
            }
        }
        (Zone::Courses, Action::Move(Dir::Left)) => p.zone = Zone::Sets,
        (Zone::Courses, Action::Confirm) if n > 0 => return Out::Load,
        _ => {}
    }
    Out::Stay
}

/// The page's word sizes (the game's font): the title, a list's heading, a row's name, the course's name
const TITLE_TEXT: u32 = 22;
const HEAD_TEXT: u32 = 16;
const ROW_TEXT: u32 = 16;
const NAME_TEXT: u32 = 22;
/// The course's words and the note's size
const BODY_TEXT: f32 = 15.0;
/// Where things are, in units: the page's margin, the title's band, a heading's band, a set's row, a course's row, the
/// gap between rows, the words' room in a row, the gap between the columns and the two lists' shares, the button row's
/// height, the chosen row's accent foot, the picture's well in a course row and its inset, the picture's height for its
/// width, the gap under the picture
const MARGIN: f32 = 48.0;
const TITLE_H: f32 = 72.0;
const HEAD_H: f32 = 40.0;
const SET_ROW: f32 = 42.0;
const COURSE_ROW: f32 = 64.0;
const ROW_GAP: f32 = 4.0;
const ROW_PAD: f32 = 16.0;
const COLUMN_GAP: f32 = 24.0;
const SETS_SHARE: f32 = 0.22;
const COURSES_SHARE: f32 = 0.36;
const BUTTONS_H: f32 = 48.0;
const FOOT: f32 = 4.0;
const WELL: [f32; 2] = [69.0, 52.0];
const WELL_IN: f32 = 6.0;
const PICTURE_ASPECT: f32 = 0.75;
const UNDER_PICTURE: f32 = 16.0;

/// The page's words: the string table's (the launcher's own, else the key, when the table has none)
struct Words {
    title: String,
    sets: String,
    courses: String,
    load: String,
    options: String,
    main: String,
}

impl super::Launcher {
    /// The TRAINING page: its keys, pad and mouse, then its draw
    pub(super) fn training_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let mut acts = pad;
        if !ops_gear::typing(ctx) && !self.typed_before {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        let sets = self.catalog.groups(Mode::Training).len();
        let counts: Vec<usize> = self.catalog.groups(Mode::Training).iter().map(|(_, l)| l.len()).collect();
        let count = |set: usize| counts.get(set).copied().unwrap_or(0);
        self.training.set = self.training.set.min(sets.saturating_sub(1));
        self.training.course = self.training.course.min(count(self.training.set).saturating_sub(1));
        // The button row's ring takes the moves inside the row, A and B; the lists take the rest
        let mut row_acts = Vec::new();
        let mut out = Out::Stay;
        for a in acts {
            if self.training.zone == Zone::Buttons {
                row_acts.push(a);
                continue;
            }
            let o = act(&mut self.training, a, sets, count);
            if o != Out::Stay && out == Out::Stay {
                out = o;
            }
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let words = Words {
            title: self.word("TRAIN_TITLE"),
            sets: self.word("TRAIN_SKILL_SETS"),
            courses: self.word("TRAIN_COURSES"),
            load: self.word("TRAIN_LOAD"),
            options: self.word("TRAIN_OPTIONS"),
            main: self.word("TRAIN_MAIN"),
        };
        let now = ctx.input(|i| i.time);
        let used = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit([size.x, size.y]), origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.training_draw(ui, &ink, &mut glyphs, set, &words, &row_acts, now)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        if out == Out::Stay {
            out = match used {
                Some(Action::Confirm) => Out::Load,
                Some(Action::Back) => Out::Home,
                Some(Action::Options) => Out::Options,
                _ => Out::Stay,
            };
        }
        // B or Up in the button row let it go: the ring is back on the courses
        if self.training.zone == Zone::Buttons && self.training.row.is_none() {
            self.training.zone = Zone::Courses;
        }
        // The pictures change on time: wake for the next one and while one fades
        ctx.request_repaint_after(std::time::Duration::from_millis(REPAINT_MS));
        match out {
            Out::Stay => {}
            Out::Home => self.go_back(),
            Out::Options => self.open_options(super::flow::FIRST_GROUP),
            Out::Load => self.load_course(ctx),
        }
    }

    /// The course chosen on the page (its file's name)
    fn chosen_course(&self) -> Option<String> {
        self.catalog.courses(self.training.set).get(self.training.course).map(|m| m.id.clone())
    }

    /// LOAD: a course that is a plan starts at once; one with a mission file opens the planning pages for it
    fn load_course(&mut self, ctx: &egui::Context) {
        let Some(id) = self.chosen_course() else { return };
        if self.catalog.plays_at_once(&id) {
            self.play_course(ctx, &id);
        } else {
            self.enter_course(&id);
        }
    }

    /// Starts the plan course `id` as it is (its own plan, no squad of the launcher's)
    fn play_course(&mut self, ctx: &egui::Context, id: &str) {
        // One start at a time
        if self.running.is_some() {
            return;
        }
        let spec = LaunchSpec {
            mission: id.to_string(),
            difficulty: self.difficulty,
            observe: self.observe,
            game_dir: self.game_dir.clone(),
            fullscreen: self.options.fullscreen,
            exit_after: self.options.return_to_launcher,
            results_stats: self.options.results_stats,
            ..Default::default()
        };
        let r = Recent { mission: id.to_string(), difficulty: self.difficulty, kind: recent::kind_word(Mode::Training).to_string(), observe: spec.observe, ..Default::default() };
        self.launch(ctx, spec, None, Some(r));
    }

    /// The course `id` with a mission file: the mission flow on it, entered from TRAINING at BRIEFING (until BRIEFING has
    /// its page: OPERATORS), on the courses' own roster, which takes the game's eight (four places a team). CUSTOM MISSION
    /// goes back to the type, pick and squad it had
    pub(super) fn enter_course(&mut self, id: &str) {
        if self.mode != Mode::Training {
            self.before_training = Some((self.mode, self.set, self.picked.clone()));
        }
        self.mode = Mode::Training;
        self.set = self.training.set;
        self.picked = Some(id.to_string());
        self.filter.clear();
        self.roster_for_mode();
        self.go(Screen::Flow(Tab::Briefing));
    }

    /// Draws the page; the button row's action used (a click, or A on its ring)
    #[allow(clippy::too_many_arguments)]
    fn training_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, words: &Words, row_acts: &[Action], now: f64) -> Option<Action> {
        let cx = ink.cx;
        let u = cx.u;
        let inner = ui.max_rect().shrink(MARGIN * u);
        ink.say_in(TITLE_TEXT, Rect::from_min_size(inner.min, Vec2::new(inner.width(), TITLE_H * u)), Align::Min, 0.0, &words.title, TEXT);
        let body_top = inner.top() + TITLE_H * u;
        let body_bottom = inner.bottom() - (BUTTONS_H + COLUMN_GAP) * u;
        let lists_w = inner.width() - 2.0 * COLUMN_GAP * u;
        let col = |left: f32, w: f32| Rect::from_min_max(Pos2::new(left, body_top), Pos2::new(left + w, body_bottom));
        let sets_col = col(inner.left(), lists_w * SETS_SHARE);
        let courses_col = col(sets_col.right() + COLUMN_GAP * u, lists_w * COURSES_SHARE);
        let preview_col = Rect::from_min_max(Pos2::new(courses_col.right() + COLUMN_GAP * u, body_top), Pos2::new(inner.right(), body_bottom));
        for (c, head) in [(sets_col, &words.sets), (courses_col, &words.courses)] {
            ink.round(c, RADIUS, PANEL);
            ink.say_in(HEAD_TEXT, Rect::from_min_size(c.min, Vec2::new(c.width(), HEAD_H * u)), Align::Min, ROW_PAD * u, head, DIM);
        }
        // The skill sets, a row each; a click chooses
        let names: Vec<String> = self.catalog.groups(Mode::Training).iter().map(|(n, _)| n.clone()).collect();
        self.training.set_rects.clear();
        let pitch = (SET_ROW + ROW_GAP) * u;
        for (k, name) in names.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(sets_col.left(), sets_col.top() + HEAD_H * u + k as f32 * pitch), Vec2::new(sets_col.width(), SET_ROW * u));
            self.training.set_rects.push(r);
            let resp = ui.interact(r, egui::Id::new(("training-set", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.training.choose_set(k);
                self.training.zone = Zone::Sets;
                self.training.row = None;
            }
            let on = k == self.training.set;
            chosen_row(ink, r, on, on && self.training.zone == Zone::Sets);
            let (fit, _) = widgets::name_fit(ink, name, r.width() - 2.0 * ROW_PAD * u);
            ink.say_in(ROW_TEXT, r, Align::Min, ROW_PAD * u, &fit, if on || resp.hovered() { TEXT } else { BODY });
        }
        // The chosen set's courses, each with its picture; a click chooses
        let courses: Vec<(String, Option<String>)> = self.catalog.courses(self.training.set).iter().map(|m| (m.title.clone(), m.picture.clone())).collect();
        self.training.course_rects.clear();
        let list_top = courses_col.top() + HEAD_H * u;
        let pitch = (COURSE_ROW + ROW_GAP) * u;
        let fit_rows = ((courses_col.bottom() - list_top) / pitch).floor().max(1.0) as usize;
        let first = (self.training.course + 1).saturating_sub(fit_rows);
        for (k, (title, picture)) in courses.iter().enumerate() {
            let shown = k >= first && k < first + fit_rows;
            let r = Rect::from_min_size(Pos2::new(courses_col.left(), list_top + (k as f32 - first as f32) * pitch), Vec2::new(courses_col.width(), COURSE_ROW * u));
            self.training.course_rects.push(r);
            if !shown {
                continue;
            }
            let resp = ui.interact(r, egui::Id::new(("training-course", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.training.course = k;
                self.training.zone = Zone::Courses;
                self.training.row = None;
            }
            let on = k == self.training.course;
            chosen_row(ink, r, on, on && self.training.zone == Zone::Courses);
            let well = Rect::from_min_size(Pos2::new(r.left() + WELL_IN * u, r.center().y - WELL[1] * u / 2.0), Vec2::new(WELL[0] * u, WELL[1] * u));
            match picture.as_deref().and_then(|p| self.well_of(p)) {
                Some(w) => widgets::well(ink, &w, well, None),
                None => ink.fill(well, Color32::BLACK),
            }
            let words_r = Rect::from_min_max(Pos2::new(well.right(), r.top()), r.max);
            let (fit, _) = widgets::name_fit(ink, title, words_r.width() - 2.0 * ROW_PAD * u);
            ink.say_in(ROW_TEXT, words_r, Align::Min, ROW_PAD * u, &fit, if on || resp.hovered() { TEXT } else { BODY });
        }
        // The chosen course: its pictures in turn, its name and its words
        if let Some(id) = self.chosen_course() {
            let brief = self.briefing_of(&id);
            let pics: Vec<String> = brief.as_ref().map(|b| b.pictures.clone()).unwrap_or_default();
            self.training.preview.pick(&id, &pics, now);
            self.training.preview.tick(&pics, now);
            let pic = Rect::from_min_size(preview_col.min, Vec2::new(preview_col.width(), preview_col.width() * PICTURE_ASPECT));
            if pics.is_empty() {
                ink.fill(pic, Color32::BLACK);
                let gl = ink.body_galley(BODY_TEXT, NO_PICTURE, DIM, f32::INFINITY);
                let sz = gl.size();
                cx.p.galley(pic.center() - sz / 2.0, gl, DIM);
            } else {
                let index = self.training.preview.index.min(pics.len() - 1);
                let alpha = self.training.preview.alpha(now);
                let under = self.training.preview.fading.clone().filter(|_| alpha < 1.0).and_then(|(n, _)| self.well_of(&n));
                match under {
                    Some(w) => widgets::well(ink, &w, pic, None),
                    None => ink.fill(pic, Color32::BLACK),
                }
                if let Some(w) = self.well_of(&pics[index]) {
                    widgets::well_faded(ink, &w, pic, None, alpha);
                }
            }
            let title = courses.get(self.training.course).map(|(t, _)| t.clone()).unwrap_or_default();
            let name_r = Rect::from_min_size(Pos2::new(pic.left(), pic.bottom() + UNDER_PICTURE * u), Vec2::new(pic.width(), HEAD_H * u));
            ink.say_in(NAME_TEXT, name_r, Align::Min, 0.0, &lay::fit(&title, name_r.width(), |t| ink.text_w(NAME_TEXT, t)), TEXT);
            let text: Vec<String> = brief.map(|b| b.briefs.into_iter().map(|b| b.text).filter(|t| !t.is_empty()).collect()).unwrap_or_default();
            let text_r = Rect::from_min_max(Pos2::new(pic.left(), name_r.bottom()), preview_col.max);
            let line = ink.body_galley(BODY_TEXT, "Ag", BODY, f32::INFINITY).size().y.max(1.0);
            ink.body(text_r, BODY_TEXT, (text_r.height() / line).floor() as usize, &text.join("\n\n"), BODY);
        }
        // The button row: LOAD (A), OPTIONS (O), MAIN MENU (B)
        let row = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - BUTTONS_H * u), inner.max);
        let mut focus = self.training.row;
        let loadable = !courses.is_empty();
        let used = widgets::action_row(
            ink,
            g,
            set,
            ui,
            egui::Id::new("training-actions"),
            row,
            None,
            &[(Action::Options, words.options.as_str()), (Action::Back, words.main.as_str())],
            Some((Action::Confirm, words.load.as_str(), loadable)),
            row_acts,
            &mut focus,
        );
        self.training.row = focus;
        used
    }
}

/// A list's row: SELECTED with an ACCENT foot when chosen, the ring when it has the focus
fn chosen_row(ink: &Ink, r: Rect, on: bool, ring: bool) {
    let u = ink.cx.u;
    if on {
        ink.round(r, RADIUS, SELECTED);
        ink.fill(Rect::from_min_size(Pos2::new(r.left(), r.bottom() - FOOT * u), Vec2::new(r.width(), FOOT * u)), ACCENT);
    }
    if ring {
        ink.ring(r);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::catalog::{MissionRef, Mode};
    use super::super::super::focus::{Action, Dir};
    use super::super::super::ops_gear::Page as Tab;
    use super::super::super::plan_pick;
    use super::super::{Launcher, Origin, Screen};
    use super::*;
    use eframe::egui;
    use std::path::Path;

    fn course(id: &str) -> MissionRef {
        MissionRef { id: id.into(), title: format!("Course {id}"), mode: Mode::Training, picture: None, viewer: None }
    }

    /// A launcher on HOME over an empty install with two skill sets: "Basics" (P1, a plan that starts at once, and M1, a
    /// course with a mission file) and "Rooms" (R1 and R2, mission files)
    fn trainer(dir: &Path) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.catalog.training = vec![("Basics".into(), vec![course("P1"), course("M1")]), ("Rooms".into(), vec![course("R1"), course("R2")])];
        l.catalog.plan_courses = ["p1".to_string()].into_iter().collect();
        l
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>) {
        step_with(l, ctx, events, Vec::new());
    }

    fn step_with(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn key(k: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn tap(l: &mut Launcher, ctx: &egui::Context, k: egui::Key) {
        step(l, ctx, vec![key(k, true)]);
        step(l, ctx, vec![key(k, false)]);
    }

    fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2, button: egui::PointerButton) {
        let b = |pressed| egui::Event::PointerButton { pos: at, button, pressed, modifiers: egui::Modifiers::NONE };
        step(l, ctx, vec![egui::Event::PointerMoved(at)]);
        step(l, ctx, vec![b(true)]);
        step(l, ctx, vec![b(false)]);
    }

    /// The launcher on its TRAINING page, as HOME's TRAINING opens it
    fn on_training(dir: &Path, ctx: &egui::Context) -> Launcher {
        let mut l = trainer(dir);
        step(&mut l, ctx, vec![]);
        l.open_screen(Screen::Training);
        step(&mut l, ctx, vec![]);
        assert_eq!(l.screen, Screen::Training, "HOME's TRAINING opens the TRAINING page");
        l
    }

    #[test]
    fn a_pln_course_plays_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_training(dir.path(), &ctx);
        assert_eq!((l.training.set, l.training.course), (0, 0), "P1 is chosen");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let tried = l.running.is_some() || l.last.as_deref().is_some_and(|t| t.starts_with("Not started: "));
        assert!(tried, "LOAD on a plan starts the game: {:?}", l.last);
        assert!(l.queued_play.is_none(), "it waits for no plan list");
        assert_eq!(l.screen, Screen::Training, "the planning pages are not opened");
    }

    #[test]
    fn a_mis_course_enters_the_flow_at_briefing_with_eight_places() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_training(dir.path(), &ctx);
        // A roster wider than the game's: a training course takes eight
        l.gear().team_size = 6;
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Down)]);
        assert_eq!(l.training.course, 1, "M1 is chosen");
        step_with(&mut l, &ctx, vec![], vec![Action::Confirm]);
        let next = Tab::Briefing;
        assert_eq!(l.screen, Screen::Flow(next), "LOAD on a mission file opens the planning pages");
        assert_eq!((l.origin, l.mode, l.picked.as_deref()), (Origin::Training, Mode::Training, Some("M1")));
        assert!(l.running.is_none(), "nothing is started");
        assert_eq!(l.opsgear.as_ref().unwrap().roster_total(), 8, "the roster takes eight");
        // Back through the flow comes back to TRAINING
        l.go(Screen::Flow(Tab::Mission));
        l.go_back();
        assert_eq!(l.screen, Screen::Training);
    }

    #[test]
    fn a_course_has_a_roster_of_its_own_and_the_custom_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_training(dir.path(), &ctx);
        l.men = 6;
        let man = |name: &str, slot| crate::plan::Member { name: name.into(), team: 0, slot, ..Default::default() };
        let og = l.gear();
        og.set_team_size(6);
        og.load_roster((0..6).map(|i| man(&format!("M{i}"), i)).collect());
        // They came with a plan chosen for the custom mission
        l.picked = Some("A_ASL".into());
        l.catalog.custom = vec![(l.mode, vec![MissionRef { id: "A_ASL".into(), title: "A".into(), mode: l.mode, picture: None, viewer: None }])];
        l.textures.insert("rr:a_asl".to_string(), None);
        let key = l.plan_key("A_ASL");
        let entry = |kind, path: Option<&str>| plan_pick::PlanEntry { kind, name: "p".into(), path: path.map(Into::into), modified: None, plan: Ok(Default::default()) };
        l.plan_flow.refresh(&key, || vec![entry(plan_pick::Kind::Default, None), entry(plan_pick::Kind::Saved, Some("mine.pln"))], None);
        l.plan_flow.pick = 1;
        l.training.course = 1;
        l.enter_course("M1");
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.gear().members(), l.gear().team_size), (0, 4), "the course's roster is empty, four places a team");
        assert!(!l.dirty(), "entering is no change of the player's");
        l.gear().plan.members = vec![man("Trainee", 0)];
        l.gear().revision += 1;
        // The MISSION page of the course does not widen it, and a second course keeps the courses' squad
        l.go(Screen::Flow(Tab::Mission));
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.gear().members(), l.gear().team_size), (1, 4));
        l.go(Screen::Training);
        l.enter_course("R1");
        assert_eq!(l.gear().members(), 1);
        // CUSTOM MISSION: the squad built there, whole
        l.go(Screen::Home);
        l.open_screen(Screen::Flow(Tab::Mission));
        assert_ne!(l.mode, Mode::Training);
        assert_eq!(l.plan_flow.list.get(l.plan_flow.pick).and_then(|e| e.path.clone()), Some("mine.pln".into()), "the plan chosen there too");
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.gear().members(), l.gear().team_size), (6, 6));
        assert!(!l.dirty());
    }

    #[test]
    fn training_back_is_home() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        // B on the pad
        let mut l = on_training(dir.path(), &ctx);
        step_with(&mut l, &ctx, vec![], vec![Action::Back]);
        assert_eq!(l.screen, Screen::Home, "B");
        // Esc
        let mut l = on_training(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::Escape);
        assert_eq!(l.screen, Screen::Home, "Esc");
        // A right-click
        let mut l = on_training(dir.path(), &ctx);
        click(&mut l, &ctx, egui::pos2(4.0, 796.0), egui::PointerButton::Secondary);
        assert_eq!(l.screen, Screen::Home, "a right-click");
    }

    #[test]
    fn pad_mouse_and_keys_pick_a_course() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_training(dir.path(), &ctx);
        // The pad: Left to the sets, Down to Rooms (its first course chosen), Right and Down to its second
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Left), Action::Move(Dir::Down)]);
        assert_eq!((l.training.zone, l.training.set, l.training.course), (Zone::Sets, 1, 0));
        step_with(&mut l, &ctx, vec![], vec![Action::Move(Dir::Right), Action::Move(Dir::Down)]);
        assert_eq!((l.training.zone, l.training.set, l.training.course), (Zone::Courses, 1, 1));
        // The keys: Left, Up to Basics, Right, Down to M1
        for k in [egui::Key::ArrowLeft, egui::Key::ArrowUp, egui::Key::ArrowRight, egui::Key::ArrowDown] {
            tap(&mut l, &ctx, k);
        }
        assert_eq!((l.training.set, l.training.course), (0, 1));
        // The mouse: a click on Rooms, then on its second course
        let rooms = l.training.set_rects[1].center();
        click(&mut l, &ctx, rooms, egui::PointerButton::Primary);
        assert_eq!((l.training.set, l.training.course), (1, 0));
        let second = l.training.course_rects[1].center();
        click(&mut l, &ctx, second, egui::PointerButton::Primary);
        assert_eq!((l.training.set, l.training.course), (1, 1));
        assert_eq!(l.screen, Screen::Training, "a click chooses, it does not load");
    }

    fn step_at(l: &mut Launcher, ctx: &egui::Context, time: f64, pad: Vec<Action>) {
        let input = egui::RawInput { time: Some(time), focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    #[test]
    fn back_from_a_courses_planning_pages_training_shows_the_set_course_and_picture_it_had() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_training(dir.path(), &ctx);
        let pics = |l: &mut Launcher| l.briefing = Some((("R2".into(), l.difficulty), Some(super::super::briefing::Briefing { pictures: vec!["a".into(), "b".into(), "c".into()], ..Default::default() })));
        // Rooms' second course (a pick shows its second picture), then its pictures on to the third
        pics(&mut l);
        step_at(&mut l, &ctx, 0.0, vec![Action::Move(Dir::Left), Action::Move(Dir::Down), Action::Move(Dir::Right), Action::Move(Dir::Down)]);
        let later = l.training.preview.next_at + 0.1;
        pics(&mut l);
        step_at(&mut l, &ctx, later, vec![]);
        let had = (l.training.set, l.training.course, l.training.preview.mission.clone(), l.training.preview.index);
        assert_eq!(had, (1, 1, "R2".to_string(), 2), "R2 shows its third picture");
        // LOAD opens its planning pages; Back comes to TRAINING
        step_at(&mut l, &ctx, later, vec![Action::Confirm]);
        assert!(l.screen.in_flow(), "{:?}", l.screen);
        step_at(&mut l, &ctx, later, vec![]);
        for _ in 0..4 {
            if l.screen.in_flow() {
                l.go_back();
                step_at(&mut l, &ctx, later, vec![]);
            }
        }
        assert_eq!(l.screen, Screen::Training);
        pics(&mut l);
        step_at(&mut l, &ctx, later, vec![]);
        assert_eq!((l.training.set, l.training.course, l.training.preview.mission.clone(), l.training.preview.index), had);
        assert_eq!(l.training.preview.shown.as_deref(), Some("c"));
    }

    #[test]
    fn the_lists_moves_stay_in_their_list_and_down_past_the_last_course_goes_to_the_buttons() {
        let mut p = Page::default();
        let n = |set: usize| [2, 3][set];
        assert_eq!(act(&mut p, Action::Move(Dir::Up), 2, n), Out::Stay);
        assert_eq!(p.course, 0);
        act(&mut p, Action::Move(Dir::Down), 2, n);
        act(&mut p, Action::Move(Dir::Down), 2, n);
        assert_eq!((p.course, p.zone, p.row), (1, Zone::Buttons, Some(0)), "past the last course: the buttons");
        p.zone = Zone::Sets;
        p.row = None;
        act(&mut p, Action::Move(Dir::Down), 2, n);
        act(&mut p, Action::Move(Dir::Down), 2, n);
        assert_eq!((p.set, p.course), (1, 0), "a new set starts on its first course, and stays at the last set");
        assert_eq!(act(&mut p, Action::Confirm, 2, n), Out::Stay, "A on a set goes to its courses");
        assert_eq!(p.zone, Zone::Courses);
        assert_eq!(act(&mut p, Action::Confirm, 2, n), Out::Load);
        assert_eq!(act(&mut p, Action::Start, 2, n), Out::Load);
        assert_eq!(act(&mut p, Action::Back, 2, n), Out::Home);
        let mut empty = Page::default();
        assert_eq!(act(&mut empty, Action::Confirm, 0, |_| 0), Out::Stay, "nothing to load");
    }
}
