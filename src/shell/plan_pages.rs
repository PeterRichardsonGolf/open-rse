//! The planning pages' last page (EXECUTE), the "continue on to action phase" prompt, and the
//! LOAD/SAVE MISSION PLAN window every planning page opens from its floppy button.
//!
//! EXECUTE: the mission's details on the left (name, place, date and time from the briefing file,
//! the objectives, a WATCH MODE box), the four teams with their members and two counts (go codes
//! and waypoints) and the arrows; the team the player leads is lit. Going on asks "Do you wish to
//! continue on to action phase?" with the box that turns that question off; the answer writes the
//! plan as the milestone plan and starts the mission from it.
//!
//! LOAD/SAVE: the plan files of the mission (every `.pln` but the multiplayer one whose three
//! header lines are the current plan's; the original stops after 255 files, so a player's own
//! plans dropped off its list behind the game's; this list holds them all), a name box, DELETE, LOAD, SAVE and
//! CLOSE. Our files live in `plan/` under our user data folder, beside the milestone plan.

use std::path::{Path, PathBuf};

use super::layout::{Kind, Menus};
use super::roster_page::{box_origin, box_row, member_rect_of, quadrant, MOST_ON_TEAM, team_members, BOX_HEAD, BOX_ROW, BOX_WIDTH, TEAMS, TEAM_ART, TEAM_COLOURS, TEAM_KEYS};
use super::tables::Rgb;
use super::{contains, Cvar, Dir, Draw, Effect, Shell, Spot, GRID};
use super::debrief::{after_first_word, objective_texts};
use crate::plan::{Plan, Step};

/// The page's screen name
pub const EXECUTE: &str = "planning_execute";

/// The setting behind the question's "disable this dialog" box (the original's
/// PromptForExecutePlan, on to begin with)
pub const PROMPT_CVAR: &str = "prompt_execute";

/// The frame of the page lights' art when dark
const DARK_LIGHT: u32 = 2;

/// What the prompt's answer leads to
pub const ACTION: &str = "action";
/// What the delete question's YES leads to
pub const DELETE: &str = "delete_plan";

/// The EXECUTE page's own screen: the TEAM page's frame, bar, title and arrows, without the
/// roster list, the labels and the ADD and PROMOTE buttons. The original's page is not in the
/// extractor yet; its frame is the same art in the same places in the shots.
pub fn add_execute_page(menus: &mut Menus) {
    if menus.screen(EXECUTE).is_some() {
        return;
    }
    let Some(team) = menus.screen("planning_team") else { return };
    let mut page = team.clone();
    page.widgets.retain(|w| match w.kind {
        Kind::TextButton => false,
        Kind::Bitmap => w.bitmap.as_deref() != Some("pmw_rosterlistbg"),
        Kind::Label => (w.x, w.y) == (248, 430),
        _ => true,
    });
    menus.screens.insert(EXECUTE.to_string(), page);
}

// ------------------------------------------------------------------ the page's layout

/// The window of the planning pages (the grid's rectangle)
const WINDOW_AREA: [f32; 4] = [20.0, 37.0, 599.0, 382.0];

/// The boxes down the left: header art, details, logo, objectives, watch mode
const HEADER_AT: [f32; 2] = [25.0, 43.0];
const DETAILS: [f32; 4] = [25.0, 66.0, 154.0, 60.0];
const LOGO_BOX: [f32; 4] = [25.0, 128.0, 154.0, 138.0];
const OBJECTIVES: [f32; 4] = [25.0, 268.0, 154.0, 93.0];
const WATCH_BOX: [f32; 4] = [25.0, 363.0, 154.0, 23.0];
const BASE_AT: [f32; 2] = [25.0, 378.0];
/// The watch mode check box, and its words
const CHECK_AT: [f32; 2] = [30.0, 368.0];
const WATCH_TEXT_X: f32 = 55.0;

const FONT: &str = "OCRB12";
const SMALL: &str = "OCRB10";
const BIG: &str = "IMPACT14_A";

const BORDER: &str = "RSC_PME_RECT_BORDER";
const INK: &str = "RSC_PME_OBJECTIVES_TEXT";
const GOLD: &str = "RSC_PME_OBJECTIVES_TEXT_HIGHLIGHTED";
const WATCH: &str = "RSC_PME_TEXT_BUTTON";
const WATCH_LIT: &str = "RSC_PME_TEXT_BUTTON_HIGHLIGHTED";

/// What the focus can be on among the page's own parts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Team(usize),
    Watch,
}

impl Part {
    fn rect(self) -> [f32; 4] {
        match self {
            Part::Team(t) => quadrant(t),
            Part::Watch => WATCH_BOX,
        }
    }
}

/// How many go codes and waypoints a team's plan has: a waypoint is a `MoveTo` the planner shows
/// (its flag 0) or an action set at one, and a go code is held by a waypoint, as a `WaitFor` or
/// inside the action's own line
pub fn counts(plan: &Plan, team: usize) -> (usize, usize) {
    let Some(t) = plan.teams.iter().find(|t| t.number as usize == team) else { return (0, 0) };
    let (mut codes, mut points) = (0, 0);
    for s in &t.orders {
        match s {
            Step::MoveTo { flag: 0, .. } => points += 1,
            Step::WaitFor { code } if *code >= 0 => codes += 1,
            Step::Cover { code, .. } | Step::Defend { code, .. } | Step::Snipe { code, .. } => {
                points += 1;
                codes += usize::from(*code >= 0);
            }
            Step::GrenadeRoom { n: code, .. } | Step::BreachDoor { n: code, .. } => {
                points += 1;
                codes += usize::from(*code >= 0);
            }
            _ => {}
        }
    }
    (codes, points)
}

/// The team the player leads: his own member's, else the first team with a member
pub fn player_team(plan: &Plan) -> Option<usize> {
    plan.avatar().and_then(|m| usize::try_from(m.team).ok()).filter(|t| *t < TEAMS).or_else(|| (0..TEAMS).find(|t| !team_members(plan, *t).is_empty()))
}

/// Make the first member of `team` the player: the plan marks one member as the player's own, and
/// the game starts him at the head of his team
pub fn lead_team(plan: &mut Plan, team: usize) -> bool {
    let Some(&first) = team_members(plan, team).first() else { return false };
    for (i, m) in plan.members.iter_mut().enumerate() {
        m.avatar = i == first;
    }
    true
}

/// The four lines at the top of a briefing file that are not comments: name, place, date, time
/// (string table keys)
pub fn briefing_keys(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).take(4).map(str::to_string).collect()
}

/// The EXECUTE page's third top lamp: it rests on frame 6 of the lamp art (green) and, when idle,
/// each paint has a one in two chance to start a three second sweep through frames 0 to 6 (or
/// 6 to 0). The other two lamps stay on frame 0 (green).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    /// Seconds into the sweep and whether it runs forward, while one runs
    run: Option<(f32, bool)>,
    rest: u32,
    seed: u32,
}

impl Default for Lamp {
    fn default() -> Lamp {
        Lamp { run: None, rest: Lamp::LAST, seed: 0x2545_f491 }
    }
}

impl Lamp {
    pub const LAST: u32 = 6;
    /// A sweep's length, shared out over its frames
    pub const SWEEP: f32 = 3.0;

    /// The frame to show
    pub fn frame(&self) -> u32 {
        match self.run {
            None => self.rest,
            Some((t, forward)) => {
                let step = ((t / (Self::SWEEP / (Self::LAST + 1) as f32)) as u32).min(Self::LAST);
                if forward { step } else { Self::LAST - step }
            }
        }
    }

    /// One paint, with the draw of the chance (true: it starts)
    pub fn paint(&mut self, dt: f32, coin: bool) {
        match &mut self.run {
            Some((t, forward)) => {
                *t += dt;
                if *t >= Self::SWEEP {
                    self.rest = if *forward { Self::LAST } else { 0 };
                    self.run = None;
                }
            }
            // It runs from the end it rests on to the other
            None if coin => self.run = Some((0.0, self.rest == 0)),
            None => {}
        }
    }

    /// The same, with the chance drawn here
    pub fn tick(&mut self, dt: f32) {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.paint(dt, self.seed & 1 == 1);
    }
}

fn dim(c: Rgb, by: f32) -> Rgb {
    [(c[0] as f32 * by) as u8, (c[1] as f32 * by) as u8, (c[2] as f32 * by) as u8]
}

impl Shell {
    /// The frame an EXECUTE page lamp or light shows, when `widgets[i]` is one: the three top
    /// lamps (the third sweeps) and the seven lights along the foot (the last is lit)
    pub(super) fn exec_lamp_frame(&self, widgets: &[super::layout::Widget], i: usize) -> Option<u32> {
        if self.screen != EXECUTE {
            return None;
        }
        let name = widgets[i].bitmap.as_deref().filter(|n| matches!(*n, "pmw_screenpower" | "pmw_screenlight"))?;
        let nth = widgets[..i].iter().filter(|w| w.bitmap.as_deref() == Some(name)).count();
        Some(match (name, nth) {
            ("pmw_screenpower", 2) => self.lamp.frame(),
            ("pmw_screenlight", 6) => 1,
            _ => 0,
        })
    }

    /// The seven lights along the foot of a planning page (not EXECUTE's own): the page's one
    /// bright, the ones before it lit, the rest dark (measured on the original's frames: b02, c01,
    /// d02, d07, d09, d11)
    pub(super) fn page_lamp_frame(&self, widgets: &[super::layout::Widget], i: usize) -> Option<u32> {
        if widgets[i].bitmap.as_deref() != Some("pmw_screenlight") {
            return None;
        }
        let page = super::planning_page(&self.screen).filter(|_| self.screen != EXECUTE)?;
        let nth = widgets[..i].iter().filter(|w| w.bitmap.as_deref() == Some("pmw_screenlight")).count();
        Some(match nth.cmp(&page) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Equal => 1,
            std::cmp::Ordering::Greater => DARK_LIGHT,
        })
    }

    pub(super) fn execute_active(&self) -> bool {
        self.screen == EXECUTE && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.plan_win.is_none()
    }

    fn exec_watching(&self) -> bool {
        self.exec_watch
    }

    /// The prompt's "disable this dialog" setting is on (the original's default)
    fn prompt_wanted(&self) -> bool {
        !matches!(self.cvars.get(PROMPT_CVAR), Some(Cvar::Bool(false)))
    }

    /// Going on from EXECUTE: the question when it is on, else straight to action
    pub(super) fn exec_proceed(&mut self) {
        if self.planner.is_none() {
            return;
        }
        if self.prompt_wanted() && self.menus.screen("prompt").is_some() {
            self.message = None;
            self.show_prompt("prompt", "PMEW_CONTINUE_PROMPT", ACTION, true);
        } else {
            self.proceed_to_action();
        }
    }

    /// The question answered (yes or no, the box says whether it asks again); yes goes on
    pub(super) fn action_answered(&mut self, yes: bool, ticked: bool) {
        if ticked != !self.prompt_wanted() {
            self.cvars.insert(PROMPT_CVAR.to_string(), Cvar::Bool(!ticked));
            self.effects.push(Effect::Cvar(format!("{PROMPT_CVAR} {}", u8::from(!ticked))));
        }
        if yes {
            self.proceed_to_action();
        }
    }

    /// Write the milestone plan and start the mission from it
    pub(super) fn proceed_to_action(&mut self) {
        let Some(root) = self.plan_root.clone().or_else(crate::testrun::data_dir) else {
            self.message = Some("no folder to keep the plan in".to_string());
            return;
        };
        // A campaign mission (or its practice) plays its own mission file: the custom screen's count is not its
        if self.go_to_action(&root) && self.cm_takes_terrorists() && self.camp_play.is_none() {
            // A hunt or lone wolf mission goes on with the terrorists chosen
            let n = self.terrorists.min(self.most_terrorists()).to_string();
            if let Some(Effect::Start(w)) = self.effects.last_mut() {
                w.extend(["--terrorists".to_string(), n]);
            }
        }
    }

    /// Mission name, place and date with time, from the briefing file the mission names, then its
    /// objectives (the primary goals of its victory conditions)
    fn exec_details(&self) -> (Vec<String>, Vec<String>) {
        let Some(p) = self.planner.as_ref() else { return (vec![], vec![]) };
        let text = self.assets.dp.find(&format!("text/briefing/{}.brf", p.mission)).and_then(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let keys = briefing_keys(&text);
        let say = |k: usize| keys.get(k).map(|key| self.tables.text(key)).unwrap_or_default();
        // The name without its first word, all three in capitals
        let details = vec![after_first_word(&say(0)).to_uppercase(), say(1).to_uppercase(), format!("{} {}", say(2), say(3)).trim().to_uppercase()];
        let goals = objective_texts(&self.assets, &self.tables, &p.mission, p.difficulty);
        (details, goals)
    }

    /// Words wrapped to a width, a line at a time
    fn wrapped(&self, font: &str, text: &str, width: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            match lines.last_mut() {
                Some(l) if self.assets.text_width(font, None, &format!("{l} {word}")) <= width => {
                    l.push(' ');
                    l.push_str(word);
                }
                _ => lines.push(word.to_string()),
            }
        }
        lines
    }

    // ------------------------------------------------------------------ pointer, focus, keys

    fn exec_parts(&self) -> Vec<Part> {
        let mut v: Vec<Part> = (0..TEAMS).map(Part::Team).collect();
        v.push(Part::Watch);
        v
    }

    fn exec_part_at(&self, at: [f32; 2]) -> Option<Part> {
        // The team boxes of a plan with no members are not buttons
        let plan = &self.planner.as_ref()?.plan;
        self.exec_parts().into_iter().find(|p| contains(p.rect(), at) && !matches!(p, Part::Team(t) if team_members(plan, *t).is_empty()))
    }

    pub(super) fn exec_hover(&mut self, at: [f32; 2]) {
        if let Some(p) = self.exec_part_at(at) {
            self.exec_focus = Some(p);
            self.focus = None;
        }
    }

    pub(super) fn exec_click(&mut self) -> bool {
        let Some(p) = self.exec_part_at(self.pointer) else { return false };
        self.exec_focus = Some(p);
        self.focus = None;
        self.exec_choose(p);
        true
    }

    /// A team picked leads it; WATCH MODE ticked or cleared
    pub(super) fn exec_choose(&mut self, p: Part) {
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        match p {
            Part::Watch => self.exec_watch = !self.exec_watch,
            // While WATCH MODE is ticked all teams are AI: the team buttons do nothing (they are not greyed)
            Part::Team(_) if self.exec_watch => {}
            Part::Team(t) => {
                if let Some(pl) = self.planner.as_mut() {
                    lead_team(&mut pl.plan, t);
                }
            }
        }
    }

    pub(super) fn exec_confirm(&mut self) -> bool {
        if self.focus.is_some() {
            return false;
        }
        let Some(p) = self.exec_focus else { return false };
        self.exec_choose(p);
        true
    }

    /// The arrows and the stick: to the nearest of the page's buttons, boxes and WATCH MODE
    pub(super) fn exec_nav(&mut self, dir: Dir) {
        let plan = self.planner.as_ref().map(|p| p.plan.clone()).unwrap_or_default();
        let mut spots: Vec<(Option<usize>, Option<Part>, [f32; 4])> = self.focusable().into_iter().map(|(i, r)| (Some(i), None, r)).collect();
        spots.extend(self.exec_parts().into_iter().filter(|p| !matches!(p, Part::Team(t) if team_members(&plan, *t).is_empty())).map(|p| (None, Some(p), p.rect())));
        let here = spots.iter().position(|(w, p, _)| (w.is_some() && *w == self.focus) || (p.is_some() && *p == self.exec_focus));
        let list: Vec<Spot> = spots.iter().map(|(_, _, r)| Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let to = match here {
            Some(k) => super::nav::step(&list, k, dir),
            None => spots.iter().position(|(w, p, _)| w.is_some() || p.is_some()),
        };
        if let Some((w, p, _)) = to.map(|k| spots[k].clone()) {
            self.focus = w;
            self.exec_focus = p;
        }
    }

    // ------------------------------------------------------------------ drawing

    fn exec_text(&self, out: &mut Vec<Draw>, font: &str, text: &str, x: f32, centre_y: f32, colour: Rgb) {
        let h = self.assets.text_height(font);
        self.text(out, font, None, text, x, (centre_y - h / 2.0).round(), colour);
    }

    /// The page over its frame: the details on the left, each team's counts, names and members
    pub(super) fn draw_execute(&self, out: &mut Vec<Draw>) {
        let t = &self.tables;
        let Some(plan) = self.planner.as_ref().map(|p| &p.plan) else { return };
        // The left column
        self.bitmap(out, "pmw_exe_misheader", 0, 1, HEADER_AT[0], HEADER_AT[1]);
        let title = t.text("PMEW_MISSION_DETAILS");
        let tw = self.assets.text_width(BIG, Some(1), &title);
        self.text(out, BIG, Some(1), &title, (HEADER_AT[0] + (154.0 - tw) / 2.0).round(), HEADER_AT[1] + 4.0, t.colour(Some(GOLD)));
        for r in [DETAILS, LOGO_BOX, OBJECTIVES, WATCH_BOX] {
            out.push(Draw::Fill { rect: r, colour: t.colour(Some("RSC_PME_RECT_FILL")) });
            out.push(Draw::Outline { rect: r, colour: t.colour(Some(BORDER)) });
        }
        self.bitmap(out, "pmw_exe_misbase", 0, 1, BASE_AT[0], BASE_AT[1]);
        let (details, goals) = self.exec_details();
        for (k, line) in details.iter().enumerate() {
            self.exec_text(out, FONT, line, 29.0, 77.0 + 18.0 * k as f32, t.colour(Some(INK)));
        }
        if let Some((w, h)) = self.assets.bitmap_size("pmw_exe_mislogo") {
            self.bitmap(out, "pmw_exe_mislogo", 0, 1, LOGO_BOX[0] + ((LOGO_BOX[2] - w as f32) / 2.0).floor(), LOGO_BOX[1] + ((LOGO_BOX[3] - h as f32) / 2.0).floor());
        }
        self.exec_text(out, BIG, &t.text("PMEW_OBJECTIVES"), 31.0, 282.0, t.colour(Some(GOLD)));
        let mut y = 300.0;
        for goal in &goals {
            for line in self.wrapped(SMALL, goal, OBJECTIVES[2] - 12.0) {
                self.exec_text(out, SMALL, &line, 31.0, y, t.colour(Some(INK)));
                y += 11.0;
            }
        }
        // WATCH MODE: its box, ticked or not, and its words, lit when the focus is on it
        let lit = self.exec_focus == Some(Part::Watch);
        let frame = if self.exec_watching() { 1 } else { 0 };
        self.bitmap(out, "dial1_checkbox", frame, 4, CHECK_AT[0], CHECK_AT[1]);
        self.exec_text(out, BIG, &t.text("PMEW_WATCH_MODE"), WATCH_TEXT_X, 375.0, t.colour(Some(if lit { WATCH_LIT } else { WATCH })));
        // The teams
        let lead = if self.exec_watching() { None } else { player_team(plan) };
        for team in 0..TEAMS {
            let [bx, by] = box_origin(team);
            let colour = t.colour(Some(TEAM_COLOURS[team]));
            let art = TEAM_ART[team];
            let (codes, points) = counts(plan, team);
            self.bitmap(out, &format!("pmw_team_{art}_gocodes_btn"), 0, 4, bx, by + 3.0);
            self.bitmap(out, &format!("pmw_team_{art}_waypoints_btn"), 0, 4, bx + 98.0, by + 3.0);
            self.exec_text(out, BIG, &codes.to_string(), bx + 24.0, by + 12.0, colour);
            self.exec_text(out, BIG, &points.to_string(), bx + 121.0, by + 12.0, colour);
            let name = t.text(TEAM_KEYS[team].replace("PMTW", "PMEW").as_str());
            let w = self.assets.text_width(BIG, None, &name);
            self.exec_text(out, BIG, &name, (bx + 57.0 + (42.0 - w) / 2.0).round(), by + 12.0, colour);
            // Teams larger than the original's (the team_size setting) share the four rows' height
            let size = crate::plan::size_for(plan).max(MOST_ON_TEAM);
            for (k, i) in team_members(plan, team).into_iter().enumerate() {
                let [x, y, _, h] = member_rect_of(team, k, size);
                let Some(m) = plan.members.get(i) else { continue };
                let on = lead == Some(team) && (if plan.avatar().is_some() { m.avatar } else { k == 0 });
                self.draw_exec_member(out, m, [x, y], colour, on, h);
            }
            if lead == Some(team) {
                out.push(Draw::Outline { rect: [bx - 1.0, by - 1.0, BOX_WIDTH + 2.0, BOX_HEAD + box_row(size) * team_members(plan, team).len() as f32 + 6.0], colour });
                // The team the player leads has its quarter of the page framed three pixels deep in
                // its colour, as the original's page shows it
                let [qx, qy, qw, qh] = quadrant(team);
                for k in 0..3 {
                    let k = k as f32;
                    out.push(Draw::Outline { rect: [qx + k, qy + k, qw - 2.0 * k, qh - 2.0 * k], colour });
                }
            }
        }
        if let Some(Part::Team(team)) = self.exec_focus.filter(|_| self.focus.is_none()) {
            out.push(Draw::Outline { rect: quadrant(team), colour: t.colour(Some("RSC_PMC_TEXT_PLAN_TITLE_1")) });
        }
        // The line over the foot of the page: what the control under the pointer or the focus does
        self.draw_exec_help(out);
    }

    /// A member's row, `h` tall: the box's row, smaller for teams larger than the original's (the
    /// team_size setting), with the portrait as much smaller and the lines that fit (12 apart)
    fn draw_exec_member(&self, out: &mut Vec<Draw>, m: &crate::plan::Member, [x, y]: [f32; 2], colour: Rgb, on: bool, h: f32) {
        let t = &self.tables;
        let rows = super::kit_page::roster(&Plan { members: vec![m.clone()], ..Plan::default() }, self.kit_catalogue(), t);
        let Some(row) = rows.first() else { return };
        let s = h / BOX_ROW;
        if let Some(p) = &row.portrait {
            self.bitmap_scaled(out, p, 0, 3, x + 6.0, y + 2.0 * s, s);
        }
        if on {
            out.push(Draw::Outline { rect: [x + 5.0, y + s, 33.0 * s, 33.0 * s], colour: [255, 255, 255] });
        } else {
            out.push(Draw::Shade { rect: [x + 41.0, y + 12.0, 108.0, (h - 14.0).max(0.0)], alpha: 0.2 });
        }
        out.push(Draw::Fill { rect: [x + 41.0, y, 108.0, 12.0], colour: if on { [230, 230, 230] } else { [170, 170, 170] } });
        self.exec_text(out, "OCRB10", &row.name, x + 43.0, y + 6.0, if on { colour } else { [30, 30, 30] });
        let line = colour;
        for (text, k) in [(&row.primary, 1.0), (&row.uniform, 2.0)] {
            if (k + 1.0) * 12.0 <= h + 0.01 {
                self.exec_text(out, "OCRB10", text, x + 43.0, y + 6.0 + 12.0 * k, line);
            }
        }
    }

    fn draw_exec_help(&self, out: &mut Vec<Draw>) {
        let focused = self.focus.and_then(|f| self.widgets().get(f)).filter(|w| w.kind.is_button()).map(|w| w.id);
        let key = match (focused, self.exec_focus.filter(|_| self.focus.is_none())) {
            (Some(0), _) => Some("PMEW_LEFT"),
            (Some(1), _) => Some("PMEW_RIGHT"),
            (Some(5), _) => Some("PMEW_LOAD_SAVE"),
            (Some(6), _) => Some("PMEW_HELP"),
            (Some(7), _) => Some("PMEW_SELECTION"),
            (None, Some(Part::Watch)) => Some("PMEW_WATCH_MODE"),
            _ => None,
        };
        let Some(key) = key else { return };
        let h = self.assets.text_height("OCRB10");
        let text = self.clipped("OCRB10", &self.tables.text(key), 585.0);
        self.text(out, "OCRB10", None, &text, 28.0, (400.0 + (15.0 - h) / 2.0).round(), self.tables.colour(Some("RSC_HT_TEXT_NORMAL")));
    }
}

// ------------------------------------------------------------------ the plan files

/// One plan file the window lists
#[derive(Clone, Debug, PartialEq)]
pub struct PlanFile {
    pub name: String,
    pub path: PathBuf,
    /// In our user plan folder (it can be deleted), not in the game's data
    pub ours: bool,
}


/// What a walk of the plan folders found: the rows to list, and how many files it looked at
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub files: Vec<PlanFile>,
    pub looked: usize,
}

/// A plan's three header lines, trimmed: the map file, its folder and the mission file
pub fn header_of(path: &Path) -> Option<[String; 3]> {
    use std::io::{BufRead, BufReader};
    let file = std::fs::File::open(path).ok()?;
    let mut lines = BufReader::new(file).split(b'\n').map_while(Result::ok).map(|l| String::from_utf8_lossy(&l).trim().to_string());
    Some([lines.next()?, lines.next()?, lines.next()?])
}

/// The plans to list: every `.pln` of our folder and of the game's `data/plan`, but the multiplayer
/// one, whose third header line (the mission file) is `mission`'s, compared in capitals. The
/// original lists in the order its file system gives; here that is by name, upper and lower case
/// alike, every one of them (no cap on the files looked at), and a name found twice is listed twice.
pub fn list_plans(game: &[PathBuf], ours: Option<&Path>, mission: &str) -> Listing {
    let mut found: Vec<(String, PathBuf, bool)> = Vec::new();
    let mut add = |path: PathBuf, own: bool| {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
        // Our copy of the plan last played is the launcher's, not a plan of the game's: neither listed nor counted
        if name.to_ascii_lowercase().ends_with(".pln") && !(own && name.eq_ignore_ascii_case(crate::plan::last_played::FILE)) {
            found.push((name, path, own));
        }
    };
    game.iter().cloned().for_each(|p| add(p, false));
    if let Some(dir) = ours {
        std::fs::read_dir(dir).into_iter().flatten().flatten().for_each(|e| add(e.path(), true));
    }
    found.sort_by_key(|(name, _, _)| name.to_lowercase());
    let looked = found.len();
    let want = mission.to_uppercase();
    let files = found
        .into_iter()
        .filter(|(name, _, _)| !name.eq_ignore_ascii_case("multiplayer.pln"))
        .filter(|(_, path, _)| header_of(path).is_some_and(|h| h[2].to_uppercase() == want))
        .map(|(name, path, ours)| PlanFile { name, path, ours })
        .collect();
    Listing { files, looked }
}

/// The most characters the name box takes
pub const NAME_MAX: usize = 50;

/// A name typed for a plan, as a file name: ".pln" is added when the name is shorter than 4
/// characters or does not end in exactly ".pln" (case counts: "A.PLN" becomes "A.PLN.pln"). None
/// for an empty name and for one this file system cannot hold (a path separator or a NUL): the
/// save then writes nothing.
pub fn file_name(typed: &str) -> Option<String> {
    if typed.is_empty() {
        return None;
    }
    let name = if typed.chars().count() < 4 || !typed.ends_with(".pln") { format!("{typed}.pln") } else { typed.to_string() };
    (!name.contains(['/', '\0'])).then_some(name)
}

/// What a page lets the window do, as (load, save): BRIEFING and INTEL only load, the rest both
pub fn page_allows(screen: &str) -> (bool, bool) {
    (true, !matches!(screen, "planning_briefing" | "planning_intel"))
}

// ------------------------------------------------------------------ the window

/// What the window's focus is on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Delete,
    Load,
    Save,
    Close,
}

/// The LOAD/SAVE MISSION PLAN window
#[derive(Clone, Debug, PartialEq)]
pub struct PlanWindow {
    /// What the page lets it do: LOAD, SAVE
    pub load_ok: bool,
    pub save_ok: bool,
    pub name: String,
    pub files: Vec<PlanFile>,
    /// How many files the walk looked at (DELETE is greyed when it found none)
    pub looked: usize,
    /// The row picked, whose name went in the box
    pub selected: Option<usize>,
    /// The first row shown
    pub top: usize,
    pub at: Focus,
}

impl PlanWindow {
    pub const SIZE: [f32; 2] = [322.0, 298.0];
    pub const ROWS: usize = 10;
    pub const ROW: f32 = 18.0;
    /// Everything below is from the window's top left
    pub const TITLE_Y: f32 = 13.0;
    pub const NAME_BOX: [f32; 2] = [16.0, 35.0];
    pub const LIST_BG: [f32; 2] = [9.0, 62.0];
    pub const ROW_AT: [f32; 2] = [14.0, 63.0];
    pub const BAR_AT: [f32; 2] = [299.0, 62.0];
    pub const STATUS_BOX: [f32; 2] = [16.0, 253.0];
    pub const BUTTON_Y: f32 = 273.0;
    pub const BUTTON_X: [f32; 4] = [17.0, 93.0, 169.0, 245.0];
    pub const BUTTON_SIZE: [f32; 2] = [63.0, 17.0];

    pub fn origin() -> [f32; 2] {
        [((GRID[0] - Self::SIZE[0]) / 2.0).floor(), ((GRID[1] - Self::SIZE[1]) / 2.0).floor()]
    }

    fn abs(at: [f32; 2], size: [f32; 2]) -> [f32; 4] {
        let [ox, oy] = Self::origin();
        [ox + at[0], oy + at[1], size[0], size[1]]
    }

    pub fn row_rect(n: usize) -> [f32; 4] {
        Self::abs([Self::ROW_AT[0], Self::ROW_AT[1] + Self::ROW * n as f32], [286.0, 17.0])
    }

    pub fn button_rect(f: Focus) -> [f32; 4] {
        let k = match f {
            Focus::Delete => 0,
            Focus::Load => 1,
            Focus::Save => 2,
            _ => 3,
        };
        Self::abs([Self::BUTTON_X[k], Self::BUTTON_Y], Self::BUTTON_SIZE)
    }

    fn bar_up() -> [f32; 4] {
        Self::abs(Self::BAR_AT, [15.0, 14.0])
    }

    fn bar_down() -> [f32; 4] {
        Self::abs([Self::BAR_AT[0], Self::BAR_AT[1] + 180.0 - 14.0], [15.0, 14.0])
    }

    /// Whether a button is lit (not greyed): LOAD and SAVE by the page, DELETE unless the walk
    /// found no file at all. Typing never changes it.
    pub fn can(&self, f: Focus) -> bool {
        match f {
            Focus::Load => self.load_ok,
            Focus::Save => self.save_ok,
            Focus::Delete => self.looked > 0,
            Focus::Close | Focus::List => true,
        }
    }

    /// What Enter in the name box does: LOAD or SAVE, when that is the one action the page allows
    pub fn enter_does(&self) -> Option<Focus> {
        match (self.load_ok, self.save_ok) {
            (true, false) => Some(Focus::Load),
            (false, true) => Some(Focus::Save),
            _ => None,
        }
    }

    fn keep_in_view(&mut self, k: usize) {
        if k < self.top {
            self.top = k;
        } else if k >= self.top + Self::ROWS {
            self.top = k + 1 - Self::ROWS;
        }
    }

    fn scroll(&mut self, by: i32) {
        let most = self.files.len().saturating_sub(Self::ROWS);
        self.top = (self.top as i32 + by).clamp(0, most as i32) as usize;
    }

    /// The row under a point
    fn row_at(&self, p: [f32; 2]) -> Option<usize> {
        (0..Self::ROWS).find(|n| contains(Self::row_rect(*n), p)).map(|n| self.top + n).filter(|k| *k < self.files.len())
    }

    fn button_at(&self, p: [f32; 2]) -> Option<Focus> {
        [Focus::Delete, Focus::Load, Focus::Save, Focus::Close].into_iter().find(|f| contains(Self::button_rect(*f), p) && self.can(*f))
    }
}

impl Shell {
    /// Where plans are saved and deleted: our plan folder (a campaign's own plan folder is not
    /// modelled yet)
    pub(super) fn plan_user_dir(&self) -> Option<PathBuf> {
        self.plan_root.clone().or_else(crate::testrun::data_dir).map(|r| r.join("plan"))
    }

    /// The main menu starting a mode, and PRACTICE, LONE WOLF and TERRORIST HUNT on the campaign
    /// screen, delete the milestone plan the last game was started from, our copy of it kept first
    /// (in the user data folder only: the game's data is never touched)
    pub(super) fn forget_milestone(&self) {
        if let Some(dir) = self.plan_user_dir() {
            crate::plan::last_played::forget(dir.parent().unwrap_or(&dir));
        }
    }

    fn plan_win_listing(&self) -> Listing {
        let Some(p) = self.planner.as_ref() else { return Listing::default() };
        let game = crate::gamedata::list_from(&self.assets.dp.roots, "data/plan");
        list_plans(&game, self.plan_user_dir().as_deref(), &p.plan.mission)
    }

    /// The floppy button of a planning page: the window opens
    pub(super) fn open_plan_window(&mut self) {
        if self.planner.is_none() {
            return;
        }
        let (load_ok, save_ok) = page_allows(&self.screen);
        let Listing { files, looked } = self.plan_win_listing();
        // The first row is picked and its name is in the box
        let name = files.first().map(|f| f.name.clone()).unwrap_or_default();
        let selected = (!files.is_empty()).then_some(0);
        self.plan_win = Some(PlanWindow { load_ok, save_ok, name, files, looked, selected, top: 0, at: Focus::List });
        self.focus = None;
        self.kit_focus = None;
        self.plan_focus = None;
        self.exec_focus = None;
    }

    pub(super) fn plan_win_open(&self) -> bool {
        self.plan_win.is_some() && self.prompt.is_none()
    }

    /// The window is open with the keys: the name box takes typing
    pub fn typing(&self) -> bool {
        self.plan_win_open() || self.camp_typing()
    }

    pub fn typed(&mut self, ch: char) {
        if self.camp_typing() {
            return self.camp_typed(ch);
        }
        let Some(w) = self.plan_win.as_mut().filter(|_| self.prompt.is_none()) else { return };
        // Every printable character, up to the box's length; a page that cannot save has the box read-only
        if w.save_ok && !ch.is_control() && w.name.chars().count() < NAME_MAX {
            w.name.push(ch);
        }
    }

    pub fn backspace(&mut self) {
        if self.camp_typing() {
            return self.camp_backspace();
        }
        if let Some(w) = self.plan_win.as_mut().filter(|w| w.save_ok).filter(|_| self.prompt.is_none()) {
            w.name.pop();
        }
    }

    /// Pick a listed file: its name goes in the box
    fn plan_win_pick(&mut self, k: usize) {
        if let Some(w) = self.plan_win.as_mut() {
            if let Some(f) = w.files.get(k) {
                w.name = f.name.clone();
                w.selected = Some(k);
                w.keep_in_view(k);
            }
        }
    }

    fn plan_win_close(&mut self) {
        self.plan_win = None;
    }

    pub(super) fn plan_win_activate(&mut self, f: Focus) {
        let Some(w) = self.plan_win.clone() else { return };
        if !w.can(f) {
            return;
        }
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        match f {
            Focus::Close => self.plan_win_close(),
            // LOAD and SAVE close the window, whatever comes of them
            Focus::List | Focus::Load => {
                self.plan_win_close();
                self.plan_win_load(&w);
            }
            Focus::Save => {
                self.plan_win_close();
                self.plan_win_save(&w);
            }
            // DELETE asks first; it needs a row picked and a name in the box
            Focus::Delete => {
                if w.selected.is_some() && !w.name.is_empty() {
                    self.show_prompt("prompt", "LSD_PROMPT", DELETE, false);
                }
            }
        }
    }

    /// LOAD: the file the box names replaces the plan the pages hold, and the planner goes to the
    /// ROSTER page
    fn plan_win_load(&mut self, w: &PlanWindow) {
        let Some(name) = file_name(&w.name) else { return };
        let path = w.files.iter().find(|f| f.name == name).map(|f| f.path.clone()).or_else(|| self.plan_user_dir().map(|d| d.join(&name)));
        let Some(path) = path else { return };
        self.load_plan_file(&path);
    }

    /// The plan file replaces the plan the pages hold, and the planner goes to the ROSTER page (the
    /// LOAD button's way, and the question's YES)
    pub(super) fn load_plan_file(&mut self, path: &Path) {
        let Some(p) = self.planner.as_ref() else { return };
        match crate::plan::planner::Planner::load(&p.mission, p.difficulty, path) {
            Ok(loaded) => {
                self.planner = Some(loaded);
                self.plan_replaced();
                self.goto("planning_roster");
            }
            Err(e) => self.message = Some(format!("{e:#}")),
        }
    }

    /// What the pages keep about the plan they showed is made again for the one now held
    pub(super) fn plan_replaced(&mut self) {
        self.roster_tile = None;
        (self.team_left, self.team_box) = (None, None);
        let n = self.plan_members().len();
        self.kit_selected = self.kit_selected.min(n.saturating_sub(1));
        self.kit_open = None;
        self.plan_roster_pick = [0; 4];
        self.plan_roster_focus = None;
        if let Some(map) = self.plan_map.as_mut() {
            map.arc_turn.clear();
        }
        self.plan_select_after_load();
        if let Some(ops) = self.roster_ops.get_mut() {
            super::roster_page::start_state(ops, self.camp_saved.as_deref(), self.roster_mods.as_ref());
        }
    }

    /// SAVE: the whole plan under the name in the box, in our plan folder, over a file of that name
    /// when there is one (no question). A name the file system cannot hold writes nothing.
    fn plan_win_save(&mut self, w: &PlanWindow) {
        let (Some(name), Some(dir), Some(p)) = (file_name(&w.name), self.plan_user_dir(), self.planner.as_ref()) else { return };
        if let Err(e) = crate::plan::write::save(&p.plan, &dir.join(&name)) {
            self.message = Some(format!("could not save {name}: {e:#}"));
        }
    }

    /// The delete question's YES: the file the box names is deleted when it is in our plan folder,
    /// and the picked row goes; the next row is picked. A plan in the game's data stays, listed.
    pub(super) fn plan_win_delete(&mut self) {
        let dir = self.plan_user_dir();
        let Some(w) = self.plan_win.as_mut() else { return };
        let (Some(k), Some(dir)) = (w.selected, dir) else { return };
        if w.name.is_empty() || w.name.contains(['/', '\0']) {
            return;
        }
        let path = dir.join(&w.name);
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            if k < w.files.len() {
                w.files.remove(k);
            }
            w.looked = w.looked.saturating_sub(1);
            w.selected = (!w.files.is_empty()).then(|| k.min(w.files.len() - 1));
            w.name = w.selected.map(|s| w.files[s].name.clone()).unwrap_or_default();
            w.scroll(0);
        }
    }

    // ---- input

    pub(super) fn plan_win_nav(&mut self, dir: Dir) {
        let Some(w) = self.plan_win.as_mut() else { return };
        let buttons = [Focus::Delete, Focus::Load, Focus::Save, Focus::Close];
        match (w.at, dir) {
            (Focus::List, Dir::Up | Dir::Down) => {
                let at = w.selected;
                let last = w.files.len().saturating_sub(1);
                let to = match (at, dir) {
                    (None, Dir::Down) => Some(0),
                    (None, _) => Some(last),
                    (Some(k), Dir::Up) => k.checked_sub(1),
                    (Some(k), _) => (k < last).then_some(k + 1),
                };
                match to.filter(|_| !w.files.is_empty()) {
                    Some(k) => self.plan_win_pick(k),
                    None if dir == Dir::Down => {
                        w.at = [Focus::Load, Focus::Save, Focus::Close, Focus::Delete].into_iter().find(|f| w.can(*f)).unwrap_or(Focus::Close);
                    }
                    None => {}
                }
            }
            (Focus::List, _) => {}
            (f, Dir::Up) if buttons.contains(&f) => w.at = Focus::List,
            (f, Dir::Left | Dir::Right) => {
                let usable: Vec<Focus> = buttons.into_iter().filter(|b| w.can(*b)).collect();
                if let Some(k) = usable.iter().position(|b| *b == f) {
                    let to = if dir == Dir::Left { k.saturating_sub(1) } else { (k + 1).min(usable.len() - 1) };
                    w.at = usable[to];
                }
            }
            _ => {}
        }
    }

    /// Enter: on a button, that button; in the box, LOAD or SAVE when that is the one action allowed
    pub(super) fn plan_win_confirm(&mut self) {
        let Some(w) = self.plan_win.as_ref() else { return };
        let to = if w.at == Focus::List { w.enter_does() } else { Some(w.at) };
        if let Some(f) = to {
            self.plan_win_activate(f);
        }
    }

    pub(super) fn plan_win_back(&mut self) {
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        self.plan_win_close();
    }

    pub(super) fn plan_win_hover(&mut self) {
        let p = self.pointer;
        if let Some(w) = self.plan_win.as_mut() {
            if let Some(f) = w.button_at(p) {
                w.at = f;
            } else if w.row_at(p).is_some() {
                w.at = Focus::List;
            }
        }
    }

    /// A click: on a row picks it, on a button does it, on the bar's arrows scrolls
    pub(super) fn plan_win_press(&mut self) {
        let p = self.pointer;
        let Some(w) = self.plan_win.as_mut() else { return };
        if let Some(k) = w.row_at(p) {
            w.at = Focus::List;
            return self.plan_win_pick(k);
        }
        if contains(PlanWindow::bar_up(), p) {
            return w.scroll(-1);
        }
        if contains(PlanWindow::bar_down(), p) {
            return w.scroll(1);
        }
        if let Some(f) = w.button_at(p) {
            w.at = f;
            self.plan_win_activate(f);
        }
    }

    pub(super) fn plan_win_wheel(&mut self, by: f32) {
        if let Some(w) = self.plan_win.as_mut() {
            w.scroll(-by as i32);
        }
    }

    // ---- drawing

    /// The page behind a window or a question is dimmed by the original's haze, tiled over the screen
    pub(super) fn draw_haze(&self, out: &mut Vec<Draw>) {
        let (hw, hh) = self.assets.bitmap_size("haze").filter(|(a, b)| *a > 0 && *b > 0).unwrap_or((64, 64));
        // Over the page's window only (the frame, lamps and bar stay as they are)
        let [ax, ay, aw, ah] = WINDOW_AREA;
        let mut y = 0.0;
        while y < ah {
            let mut x = 0.0;
            while x < aw {
                out.push(Draw::Bitmap { name: "haze".into(), frame: 0, frames: 1, x: ax + x, y: ay + y, src: Some([0.0, 0.0, (aw - x).min(hw as f32), (ah - y).min(hh as f32)]), size: None, alpha: 1.0 });
                x += hw as f32;
            }
            y += hh as f32;
        }
    }

    pub(super) fn draw_plan_win(&self, out: &mut Vec<Draw>) {
        let Some(w) = &self.plan_win else { return };
        let t = &self.tables;
        self.draw_haze(out);
        let [ox, oy] = PlanWindow::origin();
        self.bitmap(out, "ls_plan_bg", 0, 1, ox, oy);
        let title = t.text("LSD_TITLE_PLAN");
        let tw = self.assets.text_width(BIG, None, &title);
        self.text(out, BIG, None, &title, (ox + (PlanWindow::SIZE[0] - tw) / 2.0).round(), (oy + PlanWindow::TITLE_Y - self.assets.text_height(BIG) / 2.0).round(), t.colour(Some("RSC_LSPLAN_TITLE_TEXT")));
        // The name box and the status line under the list
        let [nx, ny, _, nh] = PlanWindow::abs(PlanWindow::NAME_BOX, [287.0, 17.0]);
        self.bitmap(out, "ls_plan_edit_bg", 0, 1, nx, ny);
        self.bitmap(out, "ls_plan_edit_bg", 0, 1, ox + PlanWindow::STATUS_BOX[0], oy + PlanWindow::STATUS_BOX[1]);
        let text_y = |h: f32, top: f32, box_h: f32| (top + (box_h - h) / 2.0).round();
        let name = self.clipped(BIG, &w.name, 275.0);
        self.text(out, BIG, None, &name, nx + 4.0, text_y(self.assets.text_height(BIG), ny, nh), t.colour(Some("RSC_LSPLAN_EDIT_TEXT")));
        // The list
        self.bitmap(out, "ls_plan_list_bg", 0, 1, ox + PlanWindow::LIST_BG[0], oy + PlanWindow::LIST_BG[1]);
        let picked = w.selected;
        for n in 0..PlanWindow::ROWS {
            let Some(f) = w.files.get(w.top + n) else { break };
            let [rx, ry, _, rh] = PlanWindow::row_rect(n);
            let lit = picked == Some(w.top + n);
            if lit {
                self.bitmap(out, "ls_plan_list_hilite", 0, 1, rx, ry);
            }
            let key = if lit { "RSC_LSPLAN_MESSAGE_TEXT_HIGHLIGHTED" } else { "RSC_LSPLAN_MESSAGE_TEXT" };
            let line = self.clipped(BIG, &f.name, 276.0);
            self.text(out, BIG, None, &line, rx + 4.0, text_y(self.assets.text_height(BIG), ry, rh), t.colour(Some(key)));
        }
        // The bar: its arrows, and its thumb when the list is longer than the window
        let [bx, by, _, _] = PlanWindow::bar_up();
        self.bitmap(out, "ls_plan_up_arrow", 0, 4, bx, by);
        let [dx, dy, _, _] = PlanWindow::bar_down();
        self.bitmap(out, "ls_plan_dn_arrow", 0, 4, dx, dy);
        if w.files.len() > PlanWindow::ROWS {
            let room = 180.0 - 28.0 - 14.0;
            let k = w.top as f32 / (w.files.len() - PlanWindow::ROWS) as f32;
            self.bitmap(out, "ls_plan_scrollbar", 0, 4, bx, by + 14.0 + (room * k).round());
        }
        // The buttons
        for (f, key) in [(Focus::Delete, "LSD_DELETE"), (Focus::Load, "LSD_LOAD"), (Focus::Save, "LSD_SAVE"), (Focus::Close, "LSD_CLOSE")] {
            let r = PlanWindow::button_rect(f);
            let usable = w.can(f);
            let lit = usable && w.at == f;
            self.bitmap(out, "dial1_btn", if !usable { 3 } else { u32::from(lit) }, 4, r[0], r[1]);
            let colour = if !usable { "RSC_LSPLAN_NORMAL" } else if lit { "RSC_LSPLAN_HIGHLIGHTED" } else { "RSC_LSPLAN_NORMAL" };
            let text = t.text(key);
            let tw = self.assets.text_width(BIG, None, &text);
            let c = if usable { t.colour(Some(colour)) } else { dim(t.colour(Some(colour)), 0.5) };
            self.text(out, BIG, None, &text, (r[0] + (r[2] - tw) / 2.0).round(), text_y(self.assets.text_height(BIG), r[1], r[3]), c);
        }
        // The list's own focus: the row is already lit by its name
        let _ = picked;
    }

    // ------------------------------------------------------------------ the page help window

    /// Open the help window for the current planning page (from `?` or SELECT -> HELP MENU)
    pub(super) fn open_plan_help(&mut self) {
        let file = match self.screen.as_str() {
            "planning_briefing" => "PMBriefingHelp1.txt",
            "planning_intel" => "PMIntelHelp1.txt",
            "planning_roster" => "PMRosterHelp1.txt",
            "planning_team" => "PMTeamHelp1.txt",
            "planning_kit" => "PMKitHelp1.txt",
            "planning_plan" => "PMPlanHelp1.txt",
            EXECUTE => "PMExecuteHelp1.txt",
            _ => return,
        };
        let text = crate::langpath::find_with(&format!("text/interface/english/{file}"), |r| self.assets.dp.find(r))
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.tables.text("HELP_NO_HELP_AVAILABLE"));
        self.message = None;
        if self.show_prompt("prompt", &format!("@{text}"), "ok", false) {
            if let Some(p) = self.prompt.as_mut() {
                for w in p.widgets.iter_mut().filter(|w| w.kind.is_button() && w.optional.is_none()) {
                    w.text_key = Some("HELP_EXIT".to_string());
                }
            }
        }
    }
}
