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
use super::roster_page::{box_origin, member_rect_of, quadrant, MOST_ON_TEAM, team_members, TEAMS, TEAM_COLOURS, TEAM_KEYS};
use super::tables::Rgb;
use super::{contains, Cvar, Dir, Draw, Effect, Shell, Spot, GRID};
use super::debrief::{objective_texts, shown_name};
use crate::plan::{Plan, Step};

/// The page's screen name
pub const EXECUTE: &str = "planning_execute";

/// The setting behind the question's "disable this dialog" box (the original's
/// PromptForExecutePlan, on to begin with)
pub const PROMPT_CVAR: &str = "prompt_execute";

/// The frame of the page lights' art when dark
const DARK_LIGHT: u32 = 2;
/// The light of a page whose forward is blocked
const RED_LIGHT: u32 = 3;

/// What the prompt's answer leads to
pub const ACTION: &str = "action";
/// What the delete question's YES leads to
pub const DELETE: &str = "delete_plan";
/// What the window does after its question about another plan's name (`plan_names`)
pub const REPLACE: &str = "replace_plan";

/// An EXECUTE page for menus that list none: the TEAM page's frame, bar, title and arrows, without
/// the roster list, the labels and the ADD and PROMOTE buttons.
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

/// The EXECUTE page's widgets: the WATCH MODE box, each team's two counters (go codes, then
/// waypoints) and the objectives' list
pub const WATCH_ID: i64 = 11;
pub const CODES_ID: i64 = 12;
pub const POINTS_ID: i64 = 16;
pub const OBJECTIVES_ID: i64 = 20;

const SMALL: &str = "OCRB10";
const BIG: &str = "IMPACT14_A";

/// What the focus can be on among the page's own parts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Team(usize),
    Watch,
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
            std::cmp::Ordering::Equal if self.page_blocked() => RED_LIGHT,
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
        // The launcher's planning has the launcher's own count, or none
        let takes = match &self.launcher_plan {
            Some(handed) => handed.terrorists.is_some(),
            None => self.cm_takes_terrorists() && self.camp_play.is_none() && !self.training_play,
        };
        if self.go_to_action(&root) && takes {
            // A hunt or lone wolf mission goes on with the terrorists chosen
            let n = match &self.launcher_plan {
                Some(_) => self.terrorists.to_string(),
                None => self.terrorists.min(self.most_terrorists()).to_string(),
            };
            if let Some(Effect::Start(w)) = self.effects.last_mut() {
                w.extend(["--terrorists".to_string(), n]);
            }
        }
    }

    /// Mission name, place and date with time, from the briefing file the mission names, then its
    /// objectives (the primary goals of its victory conditions)
    pub(super) fn exec_details(&self) -> (Vec<String>, Vec<String>) {
        let Some(p) = self.planner.as_ref() else { return (vec![], vec![]) };
        let text = self.brief_of(&p.mission).and_then(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let keys = briefing_keys(&text);
        let say = |k: usize| keys.get(k).map(|key| self.tables.text(key)).unwrap_or_default();
        // The name without its first word (a course's whole), all three in capitals
        let details = vec![shown_name(&say(0), self.training_play).to_uppercase(), say(1).to_uppercase(), format!("{} {}", say(2), say(3)).trim().to_uppercase()];
        let goals = objective_texts(&self.assets, &self.tables, &p.mission, p.difficulty);
        (details, goals)
    }

    // ------------------------------------------------------------------ pointer, focus, keys

    fn exec_widget(&self, id: i64) -> Option<usize> {
        self.widgets().iter().position(|w| w.id == id && w.kind != Kind::Label)
    }

    /// The WATCH MODE box: the menus' frame round its check box, or the check box alone
    fn exec_watch_rect(&self) -> Option<[f32; 4]> {
        let ws = self.widgets();
        let check = &ws[self.exec_widget(WATCH_ID)?];
        let at = [check.x as f32, check.y as f32];
        let rect = |w: &super::layout::Widget| [w.x as f32, w.y as f32, w.w as f32, w.h as f32];
        Some(ws.iter().filter(|w| w.kind == Kind::Frame).map(rect).find(|r| contains(*r, at)).unwrap_or_else(|| super::rect_of(check, &self.assets, &self.tables)))
    }

    /// The box under a point that is no widget: a team's quarter (not one with no members), or the
    /// WATCH MODE box's words
    fn exec_part_at(&self, at: [f32; 2]) -> Option<Part> {
        let plan = &self.planner.as_ref()?.plan;
        if self.exec_watch_rect().is_some_and(|r| contains(r, at)) {
            return Some(Part::Watch);
        }
        (0..TEAMS).find(|t| contains(quadrant(*t), at) && !team_members(plan, *t).is_empty()).map(Part::Team)
    }

    pub(super) fn exec_hover(&mut self, at: [f32; 2]) {
        match self.exec_part_at(at) {
            Some(Part::Watch) => {
                self.focus = self.exec_widget(WATCH_ID);
                self.exec_focus = None;
            }
            Some(p) => {
                self.exec_focus = Some(p);
                self.focus = None;
            }
            None => {}
        }
    }

    pub(super) fn exec_click(&mut self) -> bool {
        let Some(p) = self.exec_part_at(self.pointer) else { return false };
        self.exec_hover(self.pointer);
        self.exec_choose(p);
        true
    }

    /// A team picked leads it; WATCH MODE ticked or cleared
    pub(super) fn exec_set(&mut self, p: Part) {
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

    /// The same, with its sound (a widget's press plays its own)
    pub(super) fn exec_choose(&mut self, p: Part) {
        self.effects.push(Effect::Sound("I_Select.wav".to_string()));
        self.exec_set(p);
    }

    pub(super) fn exec_confirm(&mut self) -> bool {
        if self.focus.is_some() {
            return false;
        }
        let Some(p) = self.exec_focus else { return false };
        self.exec_choose(p);
        true
    }

    /// The arrows and the stick: to the nearest of the page's buttons, the counters and WATCH MODE
    /// among them. A team whose menus list no counter is picked by its quarter
    pub(super) fn exec_nav(&mut self, dir: Dir) {
        let plan = self.planner.as_ref().map(|p| p.plan.clone()).unwrap_or_default();
        let mut spots: Vec<(Option<usize>, Option<Part>, [f32; 4])> = self.focusable().into_iter().map(|(i, r)| (Some(i), None, r)).collect();
        let bare = |t: &usize| !team_members(&plan, *t).is_empty() && self.exec_widget(CODES_ID + *t as i64).is_none();
        spots.extend((0..TEAMS).filter(bare).map(|t| (None, Some(Part::Team(t)), quadrant(t))));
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

    // ------------------------------------------------------------------ the objectives' box

    fn exec_list(&self) -> Option<&super::layout::Widget> {
        self.widgets().iter().find(|w| w.id == OBJECTIVES_ID && w.kind == Kind::List)
    }

    /// The box's rows: its title, a gap, then the objectives wrapped to the box
    fn exec_rows(&self, w: &super::layout::Widget) -> Vec<(&'static str, String, Rgb)> {
        let t = &self.tables;
        let (title, words) = (t.colour(Some("RSC_PME_OBJECTIVES_TEXT_HIGHLIGHTED")), t.colour(Some("RSC_PME_OBJECTIVES_TEXT")));
        let mut rows = vec![(BIG, t.text("PMEW_OBJECTIVES"), title), (super::brief_pages::GAP, String::new(), words)];
        for goal in self.exec_details().1 {
            rows.extend(self.wrap(SMALL, &goal, Self::wrap_width(w)).into_iter().map(|l| (SMALL, l, words)));
        }
        rows
    }

    pub(super) fn draw_exec_objectives(&self, out: &mut Vec<Draw>, w: &super::layout::Widget) {
        self.draw_rows(out, w, &self.exec_rows(w), self.exec_top);
    }

    pub(super) fn exec_bar(&self) -> Option<super::scrollbar::Spec> {
        if !self.execute_active() {
            return None;
        }
        let w = self.exec_list()?;
        let rows: Vec<(&str, String)> = self.exec_rows(w).into_iter().map(|(f, t, _)| (f, t)).collect();
        self.box_bar(super::scrollbar::Key::ExecObj, w, &self.row_heights(&rows), self.exec_top)
    }

    /// Scroll the box a row: `by` above 0 up
    pub(super) fn exec_scroll(&mut self, by: f32) {
        let most = self.exec_bar().map_or(0, |b| b.max);
        self.exec_top = if by > 0.0 { self.exec_top.saturating_sub(1) } else { (self.exec_top + 1).min(most) };
    }

    /// The wheel over the box scrolls it
    pub(super) fn exec_wheel(&mut self, by: f32) -> bool {
        let over = self.exec_list().is_some_and(|w| contains([w.x as f32, w.y as f32, w.w as f32, w.h as f32], self.pointer));
        if over {
            self.exec_scroll(by);
        }
        over
    }

    // ------------------------------------------------------------------ drawing

    /// What the menus file cannot hold of the page: each team's name and members, the lead team's
    /// quarter and the line about what is pointed at
    pub(super) fn draw_execute(&self, out: &mut Vec<Draw>) {
        let t = &self.tables;
        let Some(plan) = self.planner.as_ref().map(|p| &p.plan) else { return };
        let lead = if self.exec_watching() { None } else { player_team(plan) };
        for team in 0..TEAMS {
            let [bx, by] = box_origin(team);
            let colour = t.colour(Some(TEAM_COLOURS[team]));
            let name = t.text(TEAM_KEYS[team].replace("PMTW", "PMEW").as_str());
            let (w, h) = (self.assets.text_width(BIG, None, &name), self.assets.text_height(BIG));
            self.text(out, BIG, None, &name, (bx + 57.0 + (42.0 - w) / 2.0).round(), (by + 12.0 - h / 2.0).round(), colour);
            // Teams larger than the original's (the team_size setting) share the four rows' height
            let size = crate::plan::size_for(plan).max(MOST_ON_TEAM);
            for (k, i) in team_members(plan, team).into_iter().enumerate() {
                let [x, y, _, h] = member_rect_of(team, k, size);
                let Some(m) = plan.members.get(i) else { continue };
                let on = lead == Some(team) && (if plan.avatar().is_some() { m.avatar } else { k == 0 });
                self.draw_member_row(out, m, team, [x, y], on, h, 0);
            }
            if lead == Some(team) {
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

    fn draw_exec_help(&self, out: &mut Vec<Draw>) {
        let focused = self.focus.and_then(|f| self.widgets().get(f)).filter(|w| w.kind.is_button()).map(|w| w.id);
        let Some(key) = focused.and_then(exec_help_key) else { return };
        self.draw_help_strip(out, &self.tables.text(key));
    }
}

/// The help line's key of the EXECUTE page's button `id`
fn exec_help_key(id: i64) -> Option<&'static str> {
    Some(match id {
        0 => "PMEW_LEFT",
        1 => "PMEW_RIGHT",
        2 => "PMEW_PDA_1",
        3 => "PMEW_PDA_2",
        4 => "PMEW_PDA_3",
        5 => "PMEW_LOAD_SAVE",
        6 => "PMEW_HELP",
        7 => "PMEW_SELECTION",
        11 => "PMEW_WATCH_MODE",
        12..=15 => "PMEW_GOCODES_HELP",
        16..=19 => "PMEW_WAYPOINTS_HELP",
        _ => return None,
    })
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

/// Every `.pln` of the game's `data/plan` and of our folder, as (name, path, whether it is in our folder), by name
fn walk_plans(game: &[PathBuf], ours: Option<&Path>) -> Vec<(String, PathBuf, bool)> {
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
    found
}

/// The plans to list: every `.pln` of our folder and of the game's `data/plan`, but the multiplayer
/// one, whose third header line (the mission file) is `mission`'s, compared in capitals. The
/// original lists in the order its file system gives; here that is by name, upper and lower case
/// alike, every one of them (no cap on the files looked at), and a name found twice is listed twice.
pub fn list_plans(game: &[PathBuf], ours: Option<&Path>, mission: &str) -> Listing {
    let found = walk_plans(game, ours);
    let looked = found.len();
    let want = mission.to_uppercase();
    let files = found
        .into_iter()
        .filter(|(name, _, _)| !name.eq_ignore_ascii_case(MULTIPLAYER_PLAN))
        .filter(|(_, path, _)| header_of(path).is_some_and(|h| h[2].to_uppercase() == want))
        .map(|(name, path, ours)| PlanFile { name, path, ours })
        .collect();
    Listing { files, looked }
}

/// `list_plans`, then (`level`: the plan's map and folder, when the setting `map_plans` is on) the plans of the same
/// map made for other kinds of mission
pub fn list_plans_with(game: &[PathBuf], ours: Option<&Path>, mission: &str, level: Option<(&str, &str)>) -> Listing {
    let mut listing = list_plans(game, ours, mission);
    let Some((map, dir)) = level else { return listing };
    let other = |path: &Path| header_of(path).is_some_and(|[a, b, c]| crate::plan::maps::other_type(&(unquoted(&a), unquoted(&b), unquoted(&c)), map, dir, mission));
    let mut more: Vec<PlanFile> = walk_plans(game, ours)
        .into_iter()
        .filter(|(name, _, _)| ![MULTIPLAYER_PLAN, "mileston.pln"].iter().any(|n| name.eq_ignore_ascii_case(n)))
        .filter(|(_, path, _)| other(path))
        .map(|(name, path, ours)| PlanFile { name, path, ours })
        .collect();
    listing.files.append(&mut more);
    listing
}

/// A header line without the quotes and the comment a plan file may give it
fn unquoted(line: &str) -> String {
    line.split("//").next().unwrap_or_default().trim().trim_matches('"').to_string()
}

const MULTIPLAYER_PLAN: &str = "multiplayer.pln";

/// A plan of the same map made for another kind of mission, just loaded, made one of the mission `held` is for: its
/// mission line, one man where the mission takes one, and its starts in the mission's insertion zones
fn adopt_loaded(loaded: &mut crate::plan::planner::Planner, held: &crate::plan::planner::Planner) {
    let head = (loaded.plan.map.clone(), loaded.plan.dir.clone(), loaded.plan.mission.clone());
    if !crate::plan::maps::other_type(&head, &held.plan.map, &held.plan.dir, &held.plan.mission) {
        return;
    }
    let file = crate::mission::named(&held.mission, held.difficulty);
    let zones = file.as_deref().map(|f| crate::mission::layout(f).insertions).unwrap_or_default();
    let alone = file.as_deref().is_some_and(|f| crate::mission::kind_of(f).alone());
    // Teams are moved, never refused: there is nothing to refuse
    let _ = crate::plan::maps::adopt(&mut loaded.plan, &held.plan.mission, &zones, alone, true);
}

/// The setting `plan_names` as this process has it
static NAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_names_on(on: bool) {
    NAMES.store(on, std::sync::atomic::Ordering::Relaxed);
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
    pub places: PlanPlaces,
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

/// Where the window's parts go and how its words look, on the screen: from the menus'
/// `plan_window`, whose places are from the window's corner; `PlanWindow`'s numbers where the menus
/// list none
#[derive(Clone, Debug, PartialEq)]
pub struct PlanPlaces {
    title: [f32; 4],
    name: [f32; 4],
    status: [f32; 4],
    list: [f32; 2],
    /// The first row's corner
    rows: [f32; 2],
    bar: [f32; 4],
    /// The height of an arrow of the bar, and of its thumb
    arrow: f32,
    /// DELETE, LOAD, SAVE and CLOSE
    buttons: [[f32; 4]; 4],
    title_look: (String, String),
    row_font: String,
    edit_look: (String, String),
    button_font: String,
    /// The buttons' words: at rest, pointed at, held
    button_colours: [String; 3],
}

impl PlanPlaces {
    fn of(menus: &Menus, assets: &super::assets::Assets) -> PlanPlaces {
        let abs = PlanWindow::abs;
        let edit = [287.0, 17.0];
        let mut p = PlanPlaces {
            title: abs([0.0, 0.0], [PlanWindow::SIZE[0], 2.0 * PlanWindow::TITLE_Y]),
            name: abs(PlanWindow::NAME_BOX, edit),
            status: abs(PlanWindow::STATUS_BOX, edit),
            list: [abs(PlanWindow::LIST_BG, edit)[0], abs(PlanWindow::LIST_BG, edit)[1]],
            rows: [abs(PlanWindow::ROW_AT, edit)[0], abs(PlanWindow::ROW_AT, edit)[1]],
            bar: abs(PlanWindow::BAR_AT, [15.0, 180.0]),
            arrow: assets.bitmap_size("ls_plan_up_arrow").map_or(14.0, |(_, h)| h as f32 / 4.0),
            buttons: PlanWindow::BUTTON_X.map(|x| abs([x, PlanWindow::BUTTON_Y], PlanWindow::BUTTON_SIZE)),
            title_look: (BIG.into(), "RSC_LSPLAN_TITLE_TEXT".into()),
            row_font: BIG.into(),
            edit_look: (BIG.into(), "RSC_LSPLAN_EDIT_TEXT".into()),
            button_font: BIG.into(),
            button_colours: ["RSC_LSPLAN_NORMAL", "RSC_LSPLAN_HIGHLIGHTED", "RSC_LSPLAN_NORMAL"].map(String::from),
        };
        let Some(screen) = menus.screen("plan_window") else { return p };
        // The upper edit box is the name's, the lower the status line's
        let top_box = screen.widgets.iter().filter(|w| w.kind == Kind::EditBox).map(|w| w.y).min();
        for w in &screen.widgets {
            let r = abs([w.x as f32, w.y as f32], [w.w as f32, w.h as f32]);
            match (w.kind, w.id) {
                (Kind::Label, _) => {
                    p.title = r;
                    p.title_look = (w.font.clone().unwrap_or_else(|| BIG.into()), w.colour.clone().unwrap_or_default());
                }
                (Kind::TextButton, 0..=3) => {
                    let (bw, bh) = w.bitmap.as_deref().and_then(|b| assets.bitmap_size(b)).map_or((PlanWindow::BUTTON_SIZE[0], PlanWindow::BUTTON_SIZE[1]), |(bw, bh)| (bw as f32, bh as f32 / w.frames.max(1) as f32));
                    p.buttons[w.id as usize] = [r[0], r[1], bw, bh];
                    p.button_font = w.font.clone().unwrap_or_else(|| BIG.into());
                    p.button_colours = [&w.colour_normal, &w.colour_highlighted, &w.colour_pressed].map(|c| c.clone().unwrap_or_default());
                }
                (Kind::List, _) => {
                    p.list = [r[0], r[1]];
                    // The words stand the list's inset in, 4 from the row's edge
                    p.rows = [r[0] + w.list_text_inset.first().copied().unwrap_or(0) as f32 - 4.0, r[1]];
                    p.row_font = w.font.clone().unwrap_or_else(|| BIG.into());
                    if let [x, y, width, height] = w.list_scrollbar_rect[..] {
                        p.bar = [r[0] + x as f32, r[1] + y as f32, width as f32, height as f32];
                    }
                }
                (Kind::EditBox, _) => {
                    if Some(w.y) == top_box {
                        p.name = r;
                        p.edit_look = (w.font.clone().unwrap_or_else(|| BIG.into()), w.colours.first().cloned().unwrap_or_default());
                    } else {
                        p.status = r;
                    }
                }
                _ => {}
            }
        }
        p
    }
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

    pub fn row_rect(&self, n: usize) -> [f32; 4] {
        let [x, y] = self.places.rows;
        [x, y + Self::ROW * n as f32, 286.0, 17.0]
    }

    pub fn button_rect(&self, f: Focus) -> [f32; 4] {
        let k = match f {
            Focus::Delete => 0,
            Focus::Load => 1,
            Focus::Save => 2,
            _ => 3,
        };
        self.places.buttons[k]
    }

    fn bar_up(&self) -> [f32; 4] {
        let [x, y, w, _] = self.places.bar;
        [x, y, w, self.places.arrow]
    }

    fn bar_down(&self) -> [f32; 4] {
        let [x, y, w, h] = self.places.bar;
        [x, y + h - self.places.arrow, w, self.places.arrow]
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
        (0..Self::ROWS).find(|n| contains(self.row_rect(*n), p)).map(|n| self.top + n).filter(|k| *k < self.files.len())
    }

    fn button_at(&self, p: [f32; 2]) -> Option<Focus> {
        [Focus::Delete, Focus::Load, Focus::Save, Focus::Close].into_iter().find(|f| contains(self.button_rect(*f), p) && self.can(*f))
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
        let level = crate::plan::maps::on().then(|| (p.plan.map.as_str(), p.plan.dir.as_str()));
        list_plans_with(&game, self.plan_user_dir().as_deref(), &p.plan.mission, level)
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
        self.plan_win = Some(PlanWindow { places: PlanPlaces::of(&self.menus, &self.assets), load_ok, save_ok, name, files, looked, selected, top: 0, at: Focus::List });
        if self.plan_names_on() {
            self.plan_win_start();
        }
        self.focus = None;
        self.kit_focus = None;
        self.plan_focus = None;
        self.exec_focus = None;
    }

    /// Whether the window knows the plan being worked on (the setting `plan_names`)
    fn plan_names_on(&self) -> bool {
        self.plan_names.unwrap_or_else(|| NAMES.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// The window starts on the plan being worked on, its row lit; a new plan has a ready name, on SAVE
    fn plan_win_start(&mut self) {
        let worked = self.plan_worked.as_ref().map(|n| format!("{n}.pln"));
        let Some(save_ok) = self.plan_win.as_ref().map(|w| w.save_ok) else { return };
        let row = self.plan_win.as_ref().and_then(|w| w.files.iter().position(|f| f.ours && Some(&f.name) == worked.as_ref()));
        match (row, worked) {
            (Some(k), _) => self.plan_win_pick(k),
            // Its file is gone: saved again under its name
            (None, Some(name)) if save_ok => self.plan_win_name(name),
            (None, None) if save_ok => {
                let name = self.plan_ready_name();
                self.plan_win_name(name);
            }
            // A page that only loads starts as it always did
            _ => return,
        }
        if let Some(w) = self.plan_win.as_mut().filter(|w| w.save_ok) {
            w.at = Focus::Save;
        }
    }

    /// A name no row has goes in the box
    fn plan_win_name(&mut self, name: String) {
        if let Some(w) = self.plan_win.as_mut() {
            (w.name, w.selected, w.at) = (name, None, Focus::Save);
        }
    }

    fn plan_data_dir(&self) -> Option<PathBuf> {
        self.plan_user_dir().and_then(|d| d.parent().map(Path::to_path_buf))
    }

    /// The ready name of a new plan, as the launcher makes it: the map, the kind of mission and the first free number
    fn plan_ready_name(&self) -> String {
        use crate::launcher::{launch_plan, names};
        let (Some(p), Some(data)) = (self.planner.as_ref(), self.plan_data_dir()) else { return String::new() };
        // The mission as the custom mission's lists name it, whose place says its kind; a campaign's mission has its
        // map's name from any of them
        let listed = |fits: &dyn Fn(&str) -> bool| self.content.levels.iter().enumerate().find_map(|(t, l)| l.iter().find(|e| fits(&e.mission)).map(|e| (t, e)));
        let own = listed(&|m| m.eq_ignore_ascii_case(&p.mission));
        let map_of = own.or_else(|| listed(&|m| m.split('_').next().is_some_and(|code| code.eq_ignore_ascii_case(&p.mission))));
        let title = map_of.map_or(p.mission.as_str(), |(_, e)| e.name.as_str());
        let map = names::level_name(&p.mission, title, &self.tables.strings, None).map;
        let kind = own.and_then(|(t, _)| super::content::mission_types().get(t).map(|t| names::title_case(&self.tables.text(&t.key)))).unwrap_or_default();
        format!("{}.pln", launch_plan::ready_name(&data, &map, &kind))
    }

    /// With `plan_names`, the pad's X and Insert put a new name in the box: the next free number. False when there is
    /// no such window to take it
    pub fn plan_new_name(&mut self) -> bool {
        if !self.plan_names_on() || !self.plan_win_open() || !self.plan_win.as_ref().is_some_and(|w| w.save_ok) {
            return false;
        }
        let name = match (self.plan_worked.as_ref(), self.plan_data_dir()) {
            (Some(worked), Some(data)) => format!("{}.pln", crate::launcher::launch_plan::next_name(&data, worked)),
            _ => self.plan_ready_name(),
        };
        self.plan_win_name(name);
        true
    }

    /// Whether the space bar only types: with `plan_names` SAVE is lit while a name is typed
    pub fn space_types(&self) -> bool {
        self.camp_typing() || self.plan_names_on() && self.plan_win_open() && self.plan_win.as_ref().is_some_and(|w| w.save_ok)
    }

    /// With `plan_names`, the question before SAVE writes over a plan that is not the one being worked on. True when asked
    fn plan_win_asks(&mut self, w: &PlanWindow) -> bool {
        let (Some(name), Some(dir)) = (file_name(&w.name), self.plan_user_dir()) else { return false };
        let stem = name.strip_suffix(".pln").unwrap_or(&name);
        if !self.plan_names_on() || self.plan_worked.as_deref() == Some(stem) || !dir.join(&name).exists() {
            return false;
        }
        self.show_prompt("prompt", &crate::launcher::launch_plan::replace_question(stem), REPLACE, false)
    }

    /// That question's YES
    pub(super) fn plan_win_replace(&mut self) {
        if let Some(w) = self.plan_win.take() {
            self.plan_win_save(&w);
        }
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
                if self.plan_win_asks(&w) {
                    return;
                }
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
            Ok(mut loaded) => {
                if crate::plan::maps::on() {
                    adopt_loaded(&mut loaded, p);
                }
                // A plan made for another kind of mission is never the one worked on: SAVE would change what it is for
                let same = header_of(path).is_some_and(|h| unquoted(&h[2]).eq_ignore_ascii_case(&unquoted(&p.plan.mission)));
                let worked = self.plan_data_dir().filter(|_| same).and_then(|data| crate::launcher::launch_plan::saved_name(&data, path));
                self.plan_worked = worked;
                self.plan_carried = crate::plan::orders_file::Carried::load(path);
                self.planner = Some(loaded);
                self.plan_replaced();
                self.goto("planning_roster");
                self.say_launcher_orders();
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
        let (file, stem) = (dir.join(&name), name.strip_suffix(".pln").unwrap_or(&name));
        // With `plan_names` the version there is kept first; if that fails nothing is written over it
        if self.plan_names_on() && file.exists() {
            if let Err(e) = crate::launcher::launch_plan::keep_last(&file, dir.parent().unwrap_or(&dir), stem) {
                self.message = Some(format!("could not save {name}: its last version could not be kept: {e}"));
                return;
            }
        }
        match self.plan_carried.save(&p.plan, &file, false) {
            Ok(()) => self.plan_worked = Some(stem.to_string()),
            Err(e) => self.message = Some(format!("could not save {name}: {e:#}")),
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
            // The plan worked on is a new one again once its file is deleted
            if self.plan_worked.as_deref().is_some_and(|n| path.file_stem().is_some_and(|s| s == n)) {
                self.plan_worked = None;
            }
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
        if contains(w.bar_up(), p) {
            return w.scroll(-1);
        }
        if contains(w.bar_down(), p) {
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
        // Over the page's window only (the frame, lamps and bar stay as they are)
        self.haze_over(out, WINDOW_AREA);
    }

    /// The haze tiled over `area` (x, y, width, height)
    pub(super) fn haze_over(&self, out: &mut Vec<Draw>, area: [f32; 4]) {
        let (hw, hh) = self.assets.bitmap_size("haze").filter(|(a, b)| *a > 0 && *b > 0).unwrap_or((64, 64));
        let [ax, ay, aw, ah] = area;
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
        let p = &w.places;
        let text_y = |h: f32, top: f32, box_h: f32| (top + (box_h - h) / 2.0).round();
        let title = t.text("LSD_TITLE_PLAN");
        let (font, colour) = (p.title_look.0.as_str(), t.colour(Some(&p.title_look.1)));
        let tw = self.assets.text_width(font, None, &title);
        let [x, y, bw, bh] = p.title;
        self.text(out, font, None, &title, (x + (bw - tw) / 2.0).round(), text_y(self.assets.text_height(font), y, bh), colour);
        // The name box and the status line under the list
        let [nx, ny, nw, nh] = p.name;
        self.bitmap(out, "ls_plan_edit_bg", 0, 1, nx, ny);
        self.bitmap(out, "ls_plan_edit_bg", 0, 1, p.status[0], p.status[1]);
        let (font, colour) = (p.edit_look.0.as_str(), t.colour(Some(&p.edit_look.1)));
        let name = self.clipped(font, &w.name, nw - 12.0);
        self.text(out, font, None, &name, nx + 4.0, text_y(self.assets.text_height(font), ny, nh), colour);
        // The list
        self.bitmap(out, "ls_plan_list_bg", 0, 1, p.list[0], p.list[1]);
        let picked = w.selected;
        for n in 0..PlanWindow::ROWS {
            let Some(f) = w.files.get(w.top + n) else { break };
            let [rx, ry, _, rh] = w.row_rect(n);
            let lit = picked == Some(w.top + n);
            if lit {
                // On the list's own edge, over the row's frame: only the words are moved in
                self.bitmap(out, "ls_plan_list_hilite", 0, 1, p.list[0], ry);
            }
            let key = if lit { "RSC_LSPLAN_MESSAGE_TEXT_HIGHLIGHTED" } else { "RSC_LSPLAN_MESSAGE_TEXT" };
            let font = p.row_font.as_str();
            let line = self.clipped(font, &f.name, 276.0);
            self.text(out, font, None, &line, rx + 4.0, text_y(self.assets.text_height(font), ry, rh), t.colour(Some(key)));
        }
        // The bar: its arrows, and its thumb when the list is longer than the window
        let [bx, by, _, _] = w.bar_up();
        self.bitmap(out, "ls_plan_up_arrow", 0, 4, bx, by);
        let [dx, dy, _, _] = w.bar_down();
        self.bitmap(out, "ls_plan_dn_arrow", 0, 4, dx, dy);
        if w.files.len() > PlanWindow::ROWS {
            let room = p.bar[3] - 3.0 * p.arrow;
            let k = w.top as f32 / (w.files.len() - PlanWindow::ROWS) as f32;
            self.bitmap(out, "ls_plan_scrollbar", 0, 4, bx, by + p.arrow + (room * k).round());
        }
        if w.save_ok && self.plan_names_on() {
            // In the status line, as the name is in its box
            let [_, top, _, _] = p.status;
            self.text(out, font, None, "X or Insert: a new name", nx + 4.0, text_y(self.assets.text_height(font), top, nh), colour);
        }
        // The buttons
        for (f, key) in [(Focus::Delete, "LSD_DELETE"), (Focus::Load, "LSD_LOAD"), (Focus::Save, "LSD_SAVE"), (Focus::Close, "LSD_CLOSE")] {
            let r = w.button_rect(f);
            let usable = w.can(f);
            let look = self.own_look(r, usable, usable && w.at == f);
            self.bitmap(out, "dial1_btn", super::button_frame(look, false, false), 4, r[0], r[1]);
            let [normal, pointed, held] = &p.button_colours;
            let c = match look {
                super::Look::Disabled => dim(t.colour(Some(normal)), 0.5),
                super::Look::Pressed => t.colour(Some(held)),
                super::Look::Highlighted => t.colour(Some(pointed)),
                super::Look::Normal => t.colour(Some(normal)),
            };
            let font = p.button_font.as_str();
            let text = t.text(key);
            let tw = self.assets.text_width(font, None, &text);
            self.text(out, font, None, &text, (r[0] + (r[2] - tw) / 2.0).round(), text_y(self.assets.text_height(font), r[1], r[3]), c);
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
        // The language's folder, else the english one, else the name as it is
        let found = crate::langpath::find_with(&format!("text/interface/english/{file}"), |r| self.assets.dp.find(r)).or_else(|| self.assets.dp.find(file));
        self.message = None;
        self.open_help(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_of_the_execute_page_has_its_help_line() {
        let got: Vec<_> = (0..=20).filter_map(|id| exec_help_key(id).map(|k| (id, k))).collect();
        assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 13, 14, 15, 16, 17, 18, 19]);
        assert_eq!((exec_help_key(3), exec_help_key(11), exec_help_key(15), exec_help_key(16)), (Some("PMEW_PDA_2"), Some("PMEW_WATCH_MODE"), Some("PMEW_GOCODES_HELP"), Some("PMEW_WAYPOINTS_HELP")));
    }
}
