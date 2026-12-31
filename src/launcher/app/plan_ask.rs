//! The "Start from a plan?" question on the way out of BRIEFING (the launcher's own, the `ask_for_plan` setting): a
//! step on to OPERATORS, GEAR or PLAN asks once a mission whether to start from the draft, a saved plan, the mission's
//! own plan or an empty one, when the player has chosen none and built no squad. A campaign mission asks it too
//! (`plan_campaign`), its last row keeping the campaign's own start.

use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::super::draw::Ink;
use super::super::focus::{Action, Dir};
use super::super::launch_plan;
use super::mission_page::{plan_list_row, plan_small, PLAN_LIST_MOST, PLAN_LIST_ROW, READING_PLANS};
use super::super::ops_gear::{self, Page};
use super::super::ops_layout as lay;
use super::super::plan_flow::Nav;
use super::super::plan_pick::{Kind, PlanEntry};
use super::super::prompts::{self, Glyphs, Set};
use super::super::tokens::{ACCENT, BODY, DIM, EMPTY_EDGE, HOVER, LINE, MENU_EDGE, PANEL, RADIUS, RAISED, SELECTED, SPACE, TAG_RADIUS, TEXT};
use super::super::widgets;
use super::super::{input, roster_model};
use super::{plan_play, Launcher, Mode, Screen};
use crate::plan::Plan;

/// The panel's width, in units
const PANEL_W: f32 = 1040.0;
/// The panel's top to the rows: the padding, the title, the sentence under it and the gaps
const ROWS_Y: f32 = 96.0;
const TITLE_H: f32 = 26.0;
const SUB_Y: f32 = 58.0;
const SUB_H: f32 = 22.0;
/// The rule between the plans that scroll and the two rows always shown, with its gaps
const RULE_H: f32 = 17.0;
/// The scroll bar's width, and what the rows give up for it
const BAR_W: f32 = 6.0;
const BAR_ROOM: f32 = 12.0;
/// The tick box's side and its tick's line
const BOX: f32 = 20.0;
const TICK: f32 = 2.0;
/// The words' sizes: the title in the game's font, the sentence in egui's
const TITLE_TEXT: u32 = 22;
const BODY_TEXT: f32 = 16.0;
const HINT_TEXT: f32 = 14.0;

const TITLE: &str = "START FROM A PLAN?";
const SENTENCE: &str = "A plan brings its route and orders, its men and their gear.";
const TICK_WORDS: &str = "Don't ask again";
const HINT: &str = "OPTIONS, PLAY turns it back on";
const CHOOSE: &str = "CHOOSE";
const BACK: &str = "BACK";
const FRESH: &str = "Start fresh";
/// A campaign mission's last row: PLAY as it is without a choice
const NO_PLAN: &str = "No plan";
const NO_PLAN_SMALL: &str = "the last plan played, or the mission's own";

/// A row of the question
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// A row of the plan list
    List(usize),
    Fresh,
}

/// The question while it is up
pub struct Up {
    /// The tab the answer opens
    pub tab: Page,
    /// The row the ring is on
    pub cursor: usize,
    /// DON'T ASK AGAIN ticked
    pub tick: bool,
    /// The frame it was asked in: that frame's presses never answer it
    at: u32,
    /// How far the plans are scrolled, in points, and the row the scroll last followed
    top: f32,
    followed: Option<usize>,
}

#[derive(Default)]
pub struct PlanAsk {
    pub up: Option<Up>,
    /// The tab asked for while the plan list is still being read
    waiting: Option<Page>,
    /// The mission the question was answered for, and the mission the player chose a plan for himself
    answered: Option<String>,
    pub(super) chosen: Option<String>,
    /// The roster's revision after the last change that was the launcher's (AUTO on a new pick, a plan's men): another
    /// one is a squad the player built
    pub(super) mark: u64,
}

impl PlanAsk {
    /// A new planning session: the question comes again
    pub fn new_session(&mut self) {
        self.answered = None;
    }
}

/// What a click in the question asked
enum Did {
    Choose(usize),
    Back,
    Tick,
}

/// A row as drawn
struct Shown {
    name: String,
    small: Vec<(String, bool)>,
    usable: bool,
}

/// The panel's size in a window: `scroll` rows of plans that scroll and `fixed` rows always shown
pub fn panel_size(window: [f32; 2], u: f32, scroll: usize, fixed: usize) -> [f32; 2] {
    let rows = scroll.min(PLAN_LIST_MOST) as f32 * PLAN_LIST_ROW + if scroll > 0 { RULE_H } else { 0.0 } + fixed as f32 * PLAN_LIST_ROW;
    let h = ROWS_Y + rows + SPACE[2] + SPACE[4] + SPACE[2];
    [(PANEL_W * u).min(window[0] - 2.0 * lay::MARGIN * u), h * u]
}

impl Launcher {
    /// Whether the squad on the roster is one the player built or changed
    pub(super) fn roster_built(&self) -> bool {
        let mark = if self.campaign_session.is_some() { self.campaign_ask.mark } else { self.plan_ask.mark };
        self.opsgear.as_ref().is_some_and(|og| !og.from_pick() && og.revision != mark)
    }

    /// A change of the roster that is the launcher's own, not the player's
    pub(super) fn by_the_launcher(&mut self, f: impl FnOnce(&mut Self)) {
        let clean = !self.roster_built();
        f(self);
        self.follow_roster(clean);
    }

    /// After a change that was the launcher's: the roster stays unbuilt when it was (`clean`), and when it is a plan's
    pub(super) fn follow_roster(&mut self, clean: bool) {
        let campaign = self.campaign_session.is_some();
        if let Some(og) = self.opsgear.as_ref().filter(|og| (campaign || self.mode != Mode::Training) && (clean || og.from_pick())) {
            *(if campaign { &mut self.campaign_ask.mark } else { &mut self.plan_ask.mark }) = og.revision;
        }
    }

    /// Every frame: another mission forgets what was answered and chosen, and a question not on BRIEFING goes
    pub(super) fn plan_ask_keep(&mut self) {
        let ask = &mut self.plan_ask;
        let picked = self.picked.as_deref();
        if ask.answered.as_deref().is_some_and(|m| picked != Some(m)) {
            ask.answered = None;
        }
        if ask.chosen.as_deref().is_some_and(|m| picked != Some(m)) {
            ask.chosen = None;
        }
        if self.screen != Screen::Flow(Page::Briefing) {
            ask.up = None;
            if ask.waiting.take().is_some() {
                self.clear_reading_note();
            }
        }
    }

    fn clear_reading_note(&mut self) {
        if let Some(og) = self.opsgear.as_mut().filter(|og| og.note.as_deref() == Some(READING_PLANS)) {
            og.note = None;
        }
    }

    /// A step from BRIEFING on to `to`: whether it is held for the question (or for the plan list it needs)
    pub(super) fn ask_plan(&mut self, to: Page) -> bool {
        if !matches!(to, Page::Operators | Page::Gear | Page::Plan) || !self.options.ask_for_plan {
            return false;
        }
        let done = if self.campaign_session.is_some() {
            self.campaign_ask.answered
        } else {
            let Some(mission) = self.picked.as_deref().filter(|_| self.plannable()) else { return false };
            let done = |m: &Option<String>| m.as_deref() == Some(mission);
            done(&self.plan_ask.answered) || done(&self.plan_ask.chosen)
        };
        if done || self.roster_built() {
            return false;
        }
        if !self.ask_list_read() {
            if self.ask_failed() {
                return false;
            }
            self.plan_ask.waiting = Some(to);
            self.gear().note = Some(READING_PLANS.to_string());
            return true;
        }
        let load = self.ask_rows().into_iter().any(|row| match row {
            Row::List(i) => self.ask_list().list[i].plan.is_ok(),
            Row::Fresh => false,
        });
        if load {
            self.ask_open(to);
        }
        load
    }

    /// On BRIEFING every frame: the question (or the tab) comes once the plan list it waited for is read or failed
    pub(super) fn plan_ask_wait(&mut self) {
        let Some(to) = self.plan_ask.waiting else { return };
        if !self.ask_list_read() && !self.ask_failed() {
            return;
        }
        self.plan_ask.waiting = None;
        self.clear_reading_note();
        if !self.ask_plan(to) {
            self.go(Screen::Flow(to));
        }
    }

    pub(super) fn ask_open(&mut self, tab: Page) {
        let cursor = self.ask_rows().iter().position(|row| match row {
            Row::List(i) => self.ask_list().list[*i].plan.is_ok(),
            Row::Fresh => true,
        });
        self.plan_ask.up = Some(Up { tab, cursor: cursor.unwrap_or(0), tick: false, at: self.frames, top: 0.0, followed: None });
    }

    /// The draft, the saved plans newest first, the mission's own plan when it reads, and Start fresh
    pub(super) fn ask_rows(&self) -> Vec<Row> {
        let list = &self.ask_list().list;
        let of = |kind: Kind| list.iter().enumerate().filter(move |(_, e)| e.kind == kind).map(|(i, _)| i);
        let own = of(Kind::Default).filter(|i| list[*i].plan.is_ok());
        of(Kind::Draft).chain(of(Kind::Saved)).chain(own).map(Row::List).chain([Row::Fresh]).collect()
    }

    /// The name the saved plan the draft is worked on from has, while the draft is still that plan
    fn draft_saved_as(&mut self) -> Option<String> {
        let (data, (mission, difficulty)) = (self.data_dir()?, self.ask_mission()?);
        let draft = plan_play::draft_for(&mut self.plan_kept.drafts, &data, &mission, difficulty, || None)?;
        let current = draft.current.clone()?;
        (current.mark == launch_plan::mark(&draft.doc)).then_some(current.name)
    }

    /// A plan row's small line, here and on MISSION
    pub(super) fn row_small(&mut self, e: &PlanEntry) -> Vec<(String, bool)> {
        let saved_as = (e.kind == Kind::Draft).then(|| self.draft_saved_as()).flatten();
        let mut over = 0;
        if let Ok(plan) = &e.plan {
            let og = self.gear();
            let mut fits = Plan { members: plan.members.clone(), ..Plan::default() };
            over = roster_model::trim(&mut fits, og.team_size, og.roster_total()).len();
        }
        plan_small(e, saved_as.as_deref(), over)
    }

    fn ask_shown(&mut self, row: Row) -> Shown {
        match row {
            Row::Fresh if self.campaign_session.is_some() => Shown { name: NO_PLAN.to_string(), small: vec![(NO_PLAN_SMALL.to_string(), false)], usable: true },
            Row::Fresh => Shown { name: FRESH.to_string(), small: vec![("an empty plan".to_string(), false)], usable: true },
            Row::List(i) => {
                let e = self.ask_list().list[i].clone();
                Shown { small: self.row_small(&e), usable: e.plan.is_ok(), name: e.name }
            }
        }
    }

    /// The name, the small line and whether the row can be chosen
    #[cfg(test)]
    pub(super) fn ask_text_of(&mut self, row: Row) -> (String, String, bool) {
        let s = self.ask_shown(row);
        (s.name, s.small.into_iter().map(|p| p.0).collect(), s.usable)
    }

    /// An empty plan of the picked mission: its map, folder and mission lines
    fn fresh_plan(&self, mission: &str) -> Option<Plan> {
        let own = self.plan_flow.list.iter().find(|e| e.kind == Kind::Default).and_then(|e| e.plan.clone().ok());
        let base = own.or_else(|| launch_plan::base_for(mission, self.difficulty))?;
        Some(Plan { map: base.map, dir: base.dir, mission: base.mission, ..Plan::default() })
    }

    /// The row is chosen: its plan is loaded, the tick kept, and the tab asked for opens
    fn ask_choose(&mut self, row: Row) {
        let Some((mission, _)) = self.ask_mission() else { return };
        if matches!(row, Row::List(i) if self.ask_list().list.get(i).is_none_or(|e| e.plan.is_err())) {
            return;
        }
        let Some(up) = self.plan_ask.up.take() else { return };
        if self.campaign_session.is_some() {
            if let Row::List(i) = row {
                if let Ok(plan) = self.campaign_ask.flow.list[i].plan.clone() {
                    self.campaign_take(plan);
                }
            }
            self.campaign_ask.answered = true;
            return self.ask_answered(up);
        }
        self.by_the_launcher(|l| match row {
            Row::Fresh => {
                if let Some(plan) = l.fresh_plan(&mission) {
                    l.gear();
                    let og = l.opsgear.as_mut().expect("made above");
                    l.plan_flow.start_fresh(plan, og);
                    l.plan_choices += 1;
                }
            }
            // Your plan carries on as it is
            Row::List(i) if l.plan_flow.list[i].kind == Kind::Draft => {
                if i != l.plan_flow.pick {
                    l.gear();
                    let og = l.opsgear.as_mut().expect("made above");
                    l.plan_flow.cursor = i;
                    if l.plan_flow.apply(Nav::Pick, og).is_none() {
                        l.plan_choices += 1;
                    }
                }
            }
            Row::List(i) => l.choose_plan_as(i, true),
        });
        self.plan_ask.answered = Some(mission);
        self.ask_answered(up);
    }

    /// The tick kept and the tab asked for shown
    fn ask_answered(&mut self, up: Up) {
        if up.tick {
            self.options.ask_for_plan = false;
            self.save_options();
        }
        self.go(Screen::Flow(up.tab));
    }

    /// The question's frame: its keys, pad and clicks, and it drawn over the page. `fresh`: the pad's move was just
    /// pressed, not held
    pub(super) fn plan_ask_frame(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: &[Action], fresh: bool) {
        ops_gear::release_focus(ctx);
        let rows = self.ask_rows();
        let shown: Vec<Shown> = rows.iter().map(|r| self.ask_shown(*r)).collect();
        let fixed = rows.iter().filter(|r| matches!(r, Row::Fresh) || matches!(r, Row::List(i) if self.ask_list().list[*i].kind == Kind::Default)).count();
        let scrolls = rows.len() - fixed;
        let frames = self.frames;
        let Some(up) = self.plan_ask.up.as_mut() else { return };
        let mut acts: Vec<(Action, bool)> = pad.iter().map(|a| (*a, fresh)).collect();
        ctx.input(|i| {
            for e in &i.events {
                let repeat = matches!(e, egui::Event::Key { repeat: true, .. });
                acts.extend(input::key_actions(std::slice::from_ref(e)).into_iter().map(|a| (a, !repeat)));
            }
        });
        // The press that opened it never answers it
        if up.at == frames {
            acts.clear();
        }
        up.cursor = up.cursor.min(rows.len() - 1);
        let mut did = None;
        let mut scroll = Vec::new();
        for (a, fresh) in acts {
            match a {
                Action::Move(Dir::Up) if up.cursor == 0 && fresh => up.cursor = rows.len() - 1,
                Action::Move(Dir::Up) => up.cursor = up.cursor.saturating_sub(1),
                Action::Move(Dir::Down) => up.cursor = (up.cursor + 1).min(rows.len() - 1),
                Action::Confirm => did = did.or(Some(Did::Choose(up.cursor))),
                Action::Back => did = did.or(Some(Did::Back)),
                Action::X => up.tick = !up.tick,
                Action::Scroll(_) => scroll.push(a),
                _ => {}
            }
        }
        // A key or button answers before anything is drawn
        if did.is_none() {
            let (cursor, tick, mut top, followed) = (up.cursor, up.tick, up.top, up.followed);
            did = self.with_over(root, |ink, g, set| {
                let view = View { shown: &shown, scrolls, cursor, tick, followed, scroll: &scroll };
                draw(ink, g, set, root, &view, &mut top)
            });
            if let Some(up) = self.plan_ask.up.as_mut() {
                (up.top, up.followed) = (top, Some(cursor));
            }
        }
        match did {
            Some(Did::Choose(at)) => {
                if let Some(row) = rows.get(at).filter(|_| shown[at].usable) {
                    self.ask_choose(*row);
                }
            }
            Some(Did::Back) => self.plan_ask.up = None,
            Some(Did::Tick) => {
                if let Some(up) = self.plan_ask.up.as_mut() {
                    up.tick = !up.tick;
                }
            }
            None => {}
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(super::mission_page::REPAINT_MS));
    }

    /// The picture `--proof plan-ask` asks for: the question up over BRIEFING once the list is read
    pub(super) fn plan_ask_proof(&mut self) {
        if self.state_proof.as_deref() == Some("plan-ask") && self.ask_list_read() {
            self.state_proof = None;
            self.ask_open(Page::Operators);
        }
    }
}

/// What the question draws
struct View<'a> {
    shown: &'a [Shown],
    /// The first rows that scroll; the rest stay under the rule
    scrolls: usize,
    cursor: usize,
    tick: bool,
    followed: Option<usize>,
    scroll: &'a [Action],
}

/// The question over the page; what a click asked
fn draw(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, v: &View, top: &mut f32) -> Option<Did> {
    let u = ink.cx.u;
    let window = ink.cx.ctx.content_rect();
    let [w, h] = panel_size([window.width(), window.height()], u, v.scrolls, v.shown.len() - v.scrolls);
    let panel = Rect::from_center_size(window.center(), egui::vec2(w, h));
    let id = egui::Id::new("launcher-plan-ask");
    widgets::overlay(ink, ui, id, panel, |aui, ink| {
        let mut did = None;
        let p = &ink.cx.p;
        p.rect_filled(panel, RADIUS * u, PANEL);
        p.rect_stroke(panel, RADIUS * u, Stroke::new(u.max(1.0), MENU_EDGE), StrokeKind::Inside);
        let pad = SPACE[2] * u;
        let (left, right) = (panel.left() + pad, panel.right() - pad);
        let line = |y: f32, h: f32| Rect::from_min_max(Pos2::new(left, panel.top() + y * u), Pos2::new(right, panel.top() + (y + h) * u));
        ink.say_in(TITLE_TEXT, line(SPACE[2], TITLE_H), egui::Align::Min, 0.0, TITLE, TEXT);
        let sub = ink.body_galley(BODY_TEXT, SENTENCE, BODY, f32::INFINITY);
        p.galley(Pos2::new(left, line(SUB_Y, SUB_H).center().y - sub.size().y / 2.0), sub, BODY);

        let row_h = PLAN_LIST_ROW * u;
        let area = Rect::from_min_size(Pos2::new(left, panel.top() + ROWS_Y * u), egui::vec2(right - left, v.scrolls.min(PLAN_LIST_MOST) as f32 * row_h));
        let total = v.scrolls as f32 * row_h;
        let bar = total > area.height() + 0.5;
        // The scroll follows the ring when it moves
        if v.followed != Some(v.cursor) && v.cursor < v.scrolls {
            let at = v.cursor as f32 * row_h;
            // (one row's height and the area's can differ by a rounding: never past `at`)
            *top = top.clamp((at + row_h - area.height()).max(0.0).min(at), at);
        }
        if v.scrolls > 0 {
            let track = Rect::from_min_max(Pos2::new(area.right() - BAR_W * u, area.top()), area.max);
            widgets::scrollbar(ink, aui, id.with("bar"), area, track, area.height(), total, top, v.scroll);
        }
        let mut row = |aui: &mut egui::Ui, i: usize, r: Rect, clip: Rect| {
            let s = &v.shown[i];
            let p = ink.cx.p.with_clip_rect(clip);
            let cx = super::super::draw::Cx { ctx: ink.cx.ctx.clone(), p, u, origin: ink.cx.origin };
            let ink = Ink { cx: &cx, face: ink.face };
            let seen = r.intersect(clip);
            let resp = (seen.height() > 0.0).then(|| aui.interact(seen, egui::Id::new(("plan-ask-row", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand));
            if i == v.cursor {
                ink.round(r, RADIUS, SELECTED);
                ink.ring(r.shrink(SPACE[0] * u / 2.0));
            }
            plan_list_row(&ink, r, &s.name, s.usable, &s.small);
            if let Some(resp) = resp {
                if resp.hovered() {
                    ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
                }
                if resp.clicked() && s.usable {
                    did = Some(Did::Choose(i));
                }
            }
        };
        let width = area.width() - if bar { BAR_ROOM * u } else { 0.0 };
        for i in 0..v.scrolls {
            let y = area.top() + i as f32 * row_h - *top;
            row(aui, i, Rect::from_min_size(Pos2::new(left, y), egui::vec2(width, row_h)), area);
        }
        let mut y = area.bottom();
        if v.scrolls > 0 {
            p.hline(left..=right, y + RULE_H * u / 2.0, Stroke::new(u.max(1.0), LINE));
            y += RULE_H * u;
        }
        for i in v.scrolls..v.shown.len() {
            let r = Rect::from_min_size(Pos2::new(left, y), egui::vec2(right - left, row_h));
            row(aui, i, r, r.expand(SPACE[0] * u));
            y += row_h;
        }

        // The foot: the tick at the left, CHOOSE and BACK at the right
        let foot = Rect::from_min_size(Pos2::new(left, y + pad), egui::vec2(right - left, SPACE[4] * u));
        let act = input::binding(Action::X);
        let kw = prompts::draw(ink, g, set, Pos2::new(left, widgets::key_top(foot, u)), Action::X, act.label, false);
        let gap = if kw > 0.0 { 12.0 * u } else { 0.0 };
        let boxed = Rect::from_min_size(Pos2::new(left + kw + gap, foot.center().y - BOX * u / 2.0), egui::vec2(BOX * u, BOX * u));
        ink.round(boxed, TAG_RADIUS, RAISED);
        p.rect_stroke(boxed, TAG_RADIUS * u, Stroke::new(u.max(1.0), EMPTY_EDGE), StrokeKind::Inside);
        if v.tick {
            let at = |x: f32, y: f32| boxed.min + egui::vec2(x, y) * boxed.width();
            p.add(egui::Shape::line(vec![at(0.2, 0.5), at(0.42, 0.72), at(0.8, 0.28)], Stroke::new(TICK * u, ACCENT)));
        }
        let say = |x: f32, size: f32, text: &str, colour: Color32| {
            let gl = ink.body_galley(size, text, colour, f32::INFINITY);
            let w = gl.size().x;
            p.galley(Pos2::new(x, foot.center().y - gl.size().y / 2.0), gl, colour);
            x + w
        };
        let words_end = say(boxed.right() + SPACE[0] * u, BODY_TEXT, TICK_WORDS, TEXT);
        say(words_end + SPACE[1] * u, HINT_TEXT, HINT, DIM);
        let hit = Rect::from_min_max(Pos2::new(left, foot.top()), Pos2::new(words_end, foot.bottom()));
        if aui.interact(hit, id.with("tick"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            did = Some(Did::Tick);
        }
        let back = widgets::button_size(ink, g, set, Action::Back, BACK);
        let choose = widgets::button_size(ink, g, set, Action::Confirm, CHOOSE);
        let back_r = Rect::from_min_size(Pos2::new(right - back.x, foot.top()), back);
        let choose_r = Rect::from_min_size(Pos2::new(back_r.left() - SPACE[1] * u - choose.x, foot.top()), choose);
        for (r, act, word, primary, answer) in [(choose_r, Action::Confirm, CHOOSE, true, Did::Choose(v.cursor)), (back_r, Action::Back, BACK, false, Did::Back)] {
            let resp = aui.interact(r, id.with(word), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            widgets::draw_button(ink, g, set, r, act, word, primary, resp.hovered());
            if resp.clicked() {
                did = Some(answer);
            }
        }
        did
    })
}
