//! The launcher's RESULTS page: the game's RESULTS window, in the launcher's take, from the results file rr wrote when
//! its own results opened (`results_file`). Shown when rr ends with a results file newer than its start; a run with
//! none (a crash, a quit) shows no page. Every man's row, AI-led ones too, his team first, then the record's order; a watch-mode run
//! gets the same page. The pad, the keyboard and the mouse do everything:
//! - in the table, the d-pad (arrows) picks the man (his banner on the right follows), down from the last row goes
//!   to the action row and up from it comes back; LT / RT (Z / C) sort by the previous or next column, a click on a
//!   column's heading sorts by it (again: the other way); the Menu button (M) or a right-click opens the row's menu;
//! - LB / RB (Q / E) step through the timeline's events, A (Enter) on one watches the replay from there;
//! - A is CONTINUE, X RETRY, Y VIEW REPLAY, Back/View SAVE REPLAY, B SELECTION MENU, each also a click on its button.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Vec2};

use super::super::bitmap_text::Typeface;
use super::super::draw::{Cx, Ink};
use super::super::focus::{Action, Dir};
use super::super::flow::{Ask, Screen};
use super::super::input;
use super::super::ops_gear;
use super::super::ops_layout::R;
use super::super::prompts::{self, Glyphs};
use super::super::results_layout::{self as lay, Layout};
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, LINE, ON_ACCENT, PANEL, RAISED, SELECTED, TEXT};
use super::super::widgets::{self, MenuItem};
use crate::results_file::{self as rf, AiEnd, EventKind, GoalState, Health, Man, Results};

/// Where the pad's focus is
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Table,
    Foot,
    /// The Columns button
    Columns,
}

/// A column the table can be sorted by: one of the game's four number columns, or an extra stat's
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Kills,
    HitPercent,
    Fired,
    Taken,
    Extra(Stat),
}

/// The extra stats the Columns menu adds to the table (with the results' extra stats only)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    Head,
    Chest,
    Stomach,
    Legs,
    FirstContact,
    Contact,
    Alive,
    Flashbangs,
    Stunned,
    Charges,
    Doors,
}

impl Stat {
    pub const ALL: [Stat; 11] = [Stat::Head, Stat::Chest, Stat::Stomach, Stat::Legs, Stat::FirstContact, Stat::Contact, Stat::Alive, Stat::Flashbangs, Stat::Stunned, Stat::Charges, Stat::Doors];

    pub fn word(self) -> &'static str {
        match self {
            Stat::Head => "Head",
            Stat::Chest => "Chest",
            Stat::Stomach => "Stomach",
            Stat::Legs => "Legs",
            Stat::FirstContact => "Opened fire first",
            Stat::Contact => "To first contact",
            Stat::Alive => "Time alive",
            Stat::Flashbangs => "Flashbangs",
            Stat::Stunned => "Men stunned",
            Stat::Charges => "Charges",
            Stat::Doors => "Doors breached",
        }
    }

    /// The stat's value for sorting (seconds for the times; a man with no contact sorts last)
    fn value(self, e: &rf::ManExtra) -> f32 {
        match self {
            Stat::Head => e.parts[0] as f32,
            Stat::Chest => e.parts[1] as f32,
            Stat::Stomach => e.parts[2] as f32,
            Stat::Legs => e.parts[3] as f32,
            Stat::FirstContact => f32::from(u8::from(e.first_contact)),
            Stat::Contact => e.contact_s.unwrap_or(f32::INFINITY),
            Stat::Alive => e.alive_s,
            Stat::Flashbangs => e.flashbangs as f32,
            Stat::Stunned => e.stunned as f32,
            Stat::Charges => e.charges as f32,
            Stat::Doors => e.doors as f32,
        }
    }

    /// The stat as a cell shows it
    fn text(self, e: &rf::ManExtra) -> String {
        match self {
            Stat::FirstContact => if e.first_contact { "Yes" } else { "No" }.to_string(),
            Stat::Contact => e.contact_s.map_or("-".to_string(), clock_short),
            Stat::Alive => clock_short(e.alive_s),
            _ => (self.value(e) as u32).to_string(),
        }
    }
}

/// The most extra columns the table takes at once
pub const MOST_EXTRA_COLUMNS: usize = 4;

/// What the page asks of the launcher
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    Stay,
    Continue,
    Retry,
    ViewReplay,
    SaveReplay,
    Selection,
    /// A line of the RETRY or SELECT window picked
    Picked(Pick),
    /// HOME, with nothing asked (no results to show)
    Home,
    /// The replay from this time of the mission (seconds; rr's replays start from the beginning)
    Watch(f32),
    /// The man's biography (his row in the record)
    Biography(usize),
}

/// How the run the results are of was started: what CONTINUE, RETRY and the SELECT window offer
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Run {
    /// A custom mission
    #[default]
    Custom,
    /// A split-screen hunt (par+: splitscreen)
    Couch,
    /// A training course; `plan`: one played from its own plan file (a .pln course)
    Training { plan: bool },
    /// A campaign mission: its campaign and file, whether it was won, and the mission CONTINUE goes on to
    Campaign { pack: String, folder: String, mission: String, won: bool, next: Option<String>, last: bool, continued: bool },
    /// A campaign mission practised
    Practice,
    /// A recording played back
    Replay,
}

/// Where CONTINUE goes
#[derive(Clone, Debug, PartialEq)]
pub enum Onward {
    To(Screen),
    /// The campaign's next mission, on its BRIEFING
    NextMission { pack: String, folder: String, mission: String },
    /// The game's credits (the campaign's last mission won)
    Credits,
}

/// Where RETRY PLAN goes
#[derive(Clone, Debug, PartialEq)]
pub enum Replan {
    /// The custom mission's flow, on BRIEFING
    Flow(String),
    /// The course's flow, on BRIEFING
    Course(String),
    /// The campaign mission's flow, its save read again
    Campaign { pack: String, folder: String, mission: String },
    /// The same start again (a practice: the game's planning of it)
    Again,
}

/// The windows over the page: RETRY's and SELECTION MENU's
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Retry,
    Selection,
}

/// A line of those windows
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    RetryAction,
    RetryPlan,
    MainMenu,
    ReplaysMenu,
    Exit,
    Cancel,
}

/// The run as the launcher started it: `shell_return` rr's state (a campaign mission's or a practice's), `play` a
/// recording played, `training` Some for a course (true: one played from its own plan file); the results give a campaign
/// mission's outcome and next mission. Anything else is a custom mission
pub fn run_of(shell_return: Option<&str>, play: bool, training: Option<bool>, r: &Results) -> Run {
    if play {
        return Run::Replay;
    }
    if let Some(plan) = training {
        return Run::Training { plan };
    }
    // A campaign mission is the results' own campaign mission, never the start's: rr may have gone on to other missions
    // of its own after the launcher started it
    match &r.campaign {
        Some(c) => match &c.mission {
            Some(mission) => Run::Campaign {
                pack: c.pack.clone(),
                folder: c.folder.clone(),
                mission: mission.clone(),
                won: r.outcome == rf::Outcome::Complete,
                next: c.next_mission.clone(),
                last: c.last,
                continued: c.continued,
            },
            None => Run::Practice,
        },
        // A campaign start whose results name no campaign mission: nothing to go on from
        None if shell_return.is_some_and(|s| s.starts_with("campaign:")) => Run::Practice,
        None => Run::Custom,
    }
}

/// Whether the launcher's CONTINUE writes the campaign's save: only for a won campaign mission whose next mission rr's
/// own CONTINUE did not save
pub fn launcher_saves(run: &Run) -> bool {
    matches!(run, Run::Campaign { won: true, continued: false, next: Some(_), .. })
}

/// Where CONTINUE goes, as the game's CONTINUE goes for the run's start: a custom mission to its screen, a course to
/// TRAINING, a won campaign mission to the next one's planning, the campaign's last one won to the credits. None: the
/// game's button is off (a lost campaign mission, a practice). A replay: off, the neutral state
pub fn onward(run: &Run) -> Option<Onward> {
    match run {
        Run::Custom => Some(Onward::To(Screen::Flow(super::super::ops_gear::Page::Mission))),
        Run::Couch => Some(Onward::To(Screen::Flow(super::super::ops_gear::Page::Players))),
        Run::Training { .. } => Some(Onward::To(Screen::Training)),
        Run::Campaign { won: false, .. } | Run::Practice | Run::Replay => None,
        Run::Campaign { next: None, last: true, .. } => Some(Onward::Credits),
        // The list could not be read: no end, no next mission
        Run::Campaign { next: None, .. } => None,
        Run::Campaign { pack, folder, next: Some(next), .. } => Some(Onward::NextMission { pack: pack.clone(), folder: folder.clone(), mission: next.clone() }),
    }
}

/// Where RETRY PLAN goes (`mission` the mission or course played): the mission's planning anew
pub fn replan(run: &Run, mission: &str) -> Replan {
    match run {
        Run::Custom | Run::Couch => Replan::Flow(mission.to_string()),
        Run::Training { .. } => Replan::Course(mission.to_string()),
        Run::Campaign { pack, folder, mission, .. } => Replan::Campaign { pack: pack.clone(), folder: folder.clone(), mission: mission.clone() },
        Run::Practice | Run::Replay => Replan::Again,
    }
}

/// Whether RETRY can be used: off for a course played from its own plan file, as the game's is for a .pln mission, and
/// after a replay (the neutral state)
pub fn retry_on(run: &Run) -> bool {
    !matches!(run, Run::Training { plan: true } | Run::Replay)
}

/// Whether RETRY ACTION and RETRY PLAN can be used. A practice has no start of its own to make again: its RETRY
/// ACTION is off (the neutral state)
fn retries(run: &Run) -> (bool, bool) {
    let on = retry_on(run);
    (on && *run != Run::Practice, on)
}

/// The lines of a window and whether each can be picked: RETRY's RETRY ACTION, RETRY PLAN; SELECTION MENU's RETRY
/// ACTION, RETRY PLAN, MAIN MENU (REPLAYS MENU after a replay), EXIT; each with CANCEL last, as the game's windows
pub fn picks(w: Window, run: &Run) -> Vec<(Pick, bool)> {
    let (action, plan) = retries(run);
    let mut out = vec![(Pick::RetryAction, action), (Pick::RetryPlan, plan)];
    if w == Window::Selection {
        out.push((if *run == Run::Replay { Pick::ReplaysMenu } else { Pick::MainMenu }, true));
        out.push((Pick::Exit, true));
    }
    out.push((Pick::Cancel, true));
    out
}

impl Pick {
    /// Its words' string table key
    pub fn key(self) -> &'static str {
        match self {
            Pick::RetryAction => "EGSW_RETRY_ACTION",
            Pick::RetryPlan => "EGSW_RETRY_PLAN",
            Pick::MainMenu => "EGSW_MAIN",
            Pick::ReplaysMenu => "EGSW_REPLAYS_MENU",
            Pick::Exit => "EGSW_EXIT",
            Pick::Cancel => "SDW_CANCEL",
        }
    }

    /// Its words for an install whose string table has not its key
    pub fn own_word(self) -> &'static str {
        match self {
            Pick::RetryAction => "RETRY ACTION",
            Pick::RetryPlan => "RETRY PLAN",
            Pick::MainMenu => "MAIN MENU",
            Pick::ReplaysMenu => "REPLAYS MENU",
            Pick::Exit => "EXIT",
            Pick::Cancel => "CANCEL",
        }
    }
}

/// The question a line asks before it acts: MAIN MENU, REPLAYS MENU and EXIT ask with the game's own words
pub fn ask_of(p: Pick) -> Option<Ask> {
    match p {
        Pick::MainMenu => Some(Ask::Text { key: "PROMPT_MAIN_MENU".to_string(), yes: Some(Screen::Home) }),
        Pick::ReplaysMenu => Some(Ask::Text { key: "PROMPT_REPLAYS_MENU".to_string(), yes: Some(Screen::Replays) }),
        Pick::Exit => Some(Ask::Quit),
        Pick::RetryAction | Pick::RetryPlan | Pick::Cancel => None,
    }
}

/// A start as the launcher made it: what RETRY makes again
#[derive(Clone)]
pub struct Start {
    pub spec: super::super::run::LaunchSpec,
    pub recent: Option<super::super::recent::Recent>,
    pub planned: Option<super::Planned>,
}

/// The page's own state; made again for each results file
#[derive(Default)]
pub struct State {
    pub results: Option<Results>,
    /// How the run was started
    pub run: Run,
    /// The start the results are of, kept with them: RETRY makes it again whatever was started since (CREDITS, a replay)
    pub start: Option<Start>,
    /// The window open over the page
    pub window: Option<Window>,
    /// The screen CONTINUE goes back to
    pub back_to: Option<Screen>,
    /// The rows in the table's order: indices into the record's men
    pub order: Vec<usize>,
    /// The picked row (an index into `order`)
    pub pick: usize,
    pub zone: Zone,
    /// The action row's item with the ring (in the Foot zone)
    pub foot: Option<usize>,
    /// The column sorted by, and whether from the largest down
    pub sort: Option<(Column, bool)>,
    /// The timeline's event stepped to (LB / RB)
    pub event: Option<usize>,
    /// The extra columns chosen in the Columns menu
    pub cols: Vec<Stat>,
    pub columns_open: bool,
    /// The row whose menu is open (an index into `order`)
    pub row_menu: Option<usize>,
    /// The man whose biography is shown (his row in the record)
    pub bio: Option<usize>,
    /// When the page was first drawn (seconds of the window's clock), for the medal line's fade and the logo's turn
    pub shown_at: Option<f64>,
    /// The game's pictures, read once: by name, frame and frame count
    pics: HashMap<(String, u32, u32), Option<egui::TextureHandle>>,
    /// The operatives' files (flags, faces, specialties, biographies), read once
    pub(super) ops: Vec<crate::shell::roster_page::Operative>,
    /// Each actor file's team window picture (its second line), read once
    faces: HashMap<String, Option<String>>,
}

impl State {
    /// The page for `r`, the first row picked, the ring in the table; CONTINUE goes back to `back_to`
    pub fn load(r: Results, back_to: Screen) -> State {
        let order = team_first(&r);
        State { results: Some(r), back_to: Some(back_to), order, ..State::default() }
    }

    /// The pick moved by the mouse (a click, the wheel): onto another man it lets go of a timeline event stepped to,
    /// as the pad's moves do
    pub fn click_row(&mut self, at: usize) {
        if at != self.pick {
            self.event = None;
        }
        self.pick = at;
    }

    /// The man picked (his row in the record)
    pub fn picked(&self) -> Option<usize> {
        self.order.get(self.pick).copied()
    }

    /// The timeline's events the pad steps through: the results' timeline, by time
    pub fn events(&self) -> &[rf::Event] {
        self.results.as_ref().and_then(|r| r.extra.as_ref()).map_or(&[], |e| e.timeline.as_slice())
    }

    /// Sorts the rows by `col` (None: his team first, then the record's order), keeping the man picked picked
    pub fn sort_by(&mut self, col: Option<(Column, bool)>) {
        let Some(r) = self.results.as_ref() else { return };
        let man = self.picked();
        self.order = sort_order(r, col);
        self.sort = col;
        self.pick = man.and_then(|m| self.order.iter().position(|&k| k == m)).unwrap_or(0);
    }

    /// The columns LT / RT step through: the game's four, then the extra ones chosen
    fn sortable(&self) -> Vec<Column> {
        let mut out = vec![Column::Kills, Column::HitPercent, Column::Fired, Column::Taken];
        out.extend(self.cols.iter().map(|s| Column::Extra(*s)));
        out
    }

    /// LT (back) or RT (on): the previous or next column to sort by, from the largest down; past either end, the
    /// record's order
    fn step_sort(&mut self, on: bool) {
        let cols = self.sortable();
        let at = self.sort.and_then(|(c, _)| cols.iter().position(|x| *x == c));
        let next = match (at, on) {
            (None, true) => Some(0),
            (None, false) => Some(cols.len() - 1),
            (Some(k), true) => (k + 1 < cols.len()).then_some(k + 1),
            (Some(k), false) => k.checked_sub(1),
        };
        self.sort_by(next.map(|k| (cols[k], true)));
    }

    /// A click on a column's heading: sorted by it from the largest down, again the other way
    pub fn click_sort(&mut self, col: Column) {
        let desc = !matches!(self.sort, Some((c, true)) if c == col);
        self.sort_by(Some((col, desc)));
    }
}

/// The rows' order with no sort: the player's team first (the team of a man he drove; owner 2026-12-20), each team's
/// men in the record's order (the plan's member order). Watching, no man was his: the record's order
pub fn team_first(r: &Results) -> Vec<usize> {
    let mut order: Vec<usize> = (0..r.men.len()).collect();
    if let Some(team) = r.men.iter().find(|m| m.was_player).map(|m| m.team) {
        order.sort_by_key(|&k| r.men[k].team != team);
    }
    order
}

/// The rows' order for a sort (None: `team_first`). Equal values keep that order
pub fn sort_order(r: &Results, col: Option<(Column, bool)>) -> Vec<usize> {
    let mut order = team_first(r);
    let Some((col, desc)) = col else { return order };
    let key = |k: usize| -> f32 {
        let m = &r.men[k];
        match col {
            Column::Kills => m.kills as f32,
            Column::HitPercent => m.hit_percent() as f32,
            Column::Fired => m.shots as f32,
            Column::Taken => m.taken as f32,
            Column::Extra(s) => r.extra.as_ref().and_then(|e| e.men.get(k)).map_or(0.0, |e| s.value(e)),
        }
    };
    order.sort_by(|a, b| {
        let o = key(*a).total_cmp(&key(*b));
        if desc { o.reverse() } else { o }
    });
    order
}

/// What an action does on the page with no menu open. `on_last` says whether the picked row is the last one
pub fn act(st: &mut State, a: Action) -> Out {
    let n = st.order.len();
    let replay = st.results.as_ref().is_some_and(|r| replay_reason(r).is_none());
    match a {
        Action::LB | Action::RB => {
            let count = st.events().len();
            if count > 0 {
                st.event = Some(match (st.event, a == Action::RB) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(k), true) => (k + 1).min(count - 1),
                    (Some(k), false) => k.saturating_sub(1),
                });
            }
        }
        Action::LT => st.step_sort(false),
        Action::RT => st.step_sort(true),
        Action::Back => return Out::Selection,
        Action::X if retry_on(&st.run) => return Out::Retry,
        Action::Y if replay => return Out::ViewReplay,
        // SAVE REPLAY waits for the squad recordings (`SAVE_REPLAY_OFF`)
        _ if st.zone == Zone::Columns => match a {
            // A opens the Columns menu when the results have the extra stats; Down goes back to the table
            Action::Confirm => st.columns_open = st.results.as_ref().is_some_and(|r| r.extra.is_some()),
            Action::Move(Dir::Down) => st.zone = Zone::Table,
            _ => {}
        },
        _ if st.zone == Zone::Foot => {
            // The action row takes its own moves and A; Up comes back to the table
            if a == Action::Move(Dir::Up) {
                st.zone = Zone::Table;
                st.foot = None;
            }
        }
        Action::Confirm => {
            return match st.event.and_then(|k| st.events().get(k)) {
                Some(e) if replay => Out::Watch(e.t),
                _ if onward(&st.run).is_some() => Out::Continue,
                _ => Out::Stay,
            };
        }
        Action::Menu if n > 0 => st.row_menu = Some(st.pick),
        // Moving the pick lets go of a timeline event stepped to: A is CONTINUE again
        Action::Move(Dir::Up) if st.pick == 0 => {
            st.event = None;
            st.zone = Zone::Columns;
        }
        Action::Move(Dir::Left | Dir::Up) => {
            st.event = None;
            st.pick = st.pick.saturating_sub(1);
        }
        Action::Move(Dir::Right) => {
            st.event = None;
            st.pick = (st.pick + 1).min(n.saturating_sub(1));
        }
        Action::Move(Dir::Down) => {
            st.event = None;
            if st.pick + 1 >= n {
                st.zone = Zone::Foot;
                st.foot = Some(FOOT_PRIMARY);
            } else {
                st.pick += 1;
            }
        }
        _ => {}
    }
    Out::Stay
}

/// The action row's items, left to right: SELECTION MENU, RETRY, VIEW REPLAY, SAVE REPLAY, CONTINUE (the primary)
pub const FOOT_PRIMARY: usize = 4;

/// CONTINUE's help line when the campaign list could not be read after a win
pub const NEXT_NOT_FOUND: &str = "The campaign's next mission could not be found";
/// Columns' help line without the extra stats: the setting that turns them on
pub const COLUMNS_OFF: &str = "The extra stats were off for this mission: turn on Extra results stats in OPTIONS, PLAY, and the next mission keeps them";
/// SAVE REPLAY's help line: it comes with the squad recordings
pub const SAVE_REPLAY_OFF: &str = "SAVE REPLAY is not in this build yet: the REPLAYS page keeps every recording";

/// The results as rr's debrief had them, from the results file: what the campaign's save is made from. `word` gives a
/// goal's words
pub fn debrief_of(r: &Results, word: &dyn Fn(&str) -> String) -> crate::shell::debrief::Debrief {
    use crate::shell::debrief::{Debrief, Operative, Outcome};
    let team = r.men.iter().map(|m| Operative {
        name: m.name.clone(),
        health: m.health,
        fatigued: m.fatigued,
        team: m.team,
        kills: m.kills,
        wounds: m.wounds,
        leg_wounds: m.leg_wounds,
        hit_percent: m.hit_percent(),
        hit_ratio: m.hit_ratio(),
        fired: m.shots,
        taken: m.taken,
        face: m.face.clone(),
        actor: m.actor.clone(),
        ..Operative::default()
    }).collect();
    let objectives = r.goals.iter().map(|g| crate::shell::debrief::Objective {
        failed: g.state == GoalState::Failed && !g.by_end,
        reason: g.reason.as_deref().map(word),
        additional: g.kind == rf::GoalKind::Additional,
        ..crate::shell::debrief::Objective::new(word(&g.key), match g.state {
            GoalState::Met => Some(true),
            GoalState::Failed => Some(false),
            GoalState::Open => None,
        })
    }).collect();
    let outcome = match r.outcome {
        rf::Outcome::Complete => Outcome::Success,
        rf::Outcome::Failed => Outcome::Failure,
        rf::Outcome::Aborted => Outcome::Aborted,
    };
    Debrief { outcome, picture: None, objectives, mission: String::new(), location: String::new(), date: String::new(), elapsed: clock(r.seconds), team, in_game: false, shown: true, seed: 0 }
}

/// The timeline's marks that share one place (`xs` their places, `w` a mark's hit width): each group's events, by
/// place, in their order; a click on a group steps through it
pub fn mark_groups(xs: &[f32], w: f32) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_by(|a, b| xs[*a].total_cmp(&xs[*b]).then(a.cmp(b)));
    let mut out: Vec<Vec<usize>> = Vec::new();
    for k in order {
        match out.last_mut() {
            Some(g) if (xs[k] - xs[g[0]]).abs() < w / 2.0 => g.push(k),
            _ => out.push(vec![k]),
        }
    }
    for g in &mut out {
        g.sort_unstable();
    }
    out
}

/// The event a click on a group picks: the one after the event picked when it is in the group, else the first
pub fn next_in_group(group: &[usize], current: Option<usize>) -> usize {
    match current.and_then(|c| group.iter().position(|k| *k == c)) {
        Some(at) => group[(at + 1) % group.len()],
        None => group.first().copied().unwrap_or(0),
    }
}

/// A timeline mark's hit width, in units (par+: launcher_results)
const MARK_HIT: f32 = 12.0;

/// Why RETRY cannot be used, for its help line
fn retry_off_reason(run: &Run) -> &'static str {
    match run {
        Run::Replay => "No RETRY after a replay",
        _ => "A course played from its own plan has no RETRY",
    }
}

/// Why CONTINUE cannot be used, for its help line
fn continue_off_reason(run: &Run) -> &'static str {
    match run {
        Run::Practice => "A practice has no CONTINUE",
        Run::Replay => "No CONTINUE after a replay",
        Run::Campaign { won: true, next: None, last: false, .. } => NEXT_NOT_FOUND,
        _ => "CONTINUE goes on from a mission won",
    }
}

/// The RETRY and SELECT window's width, and its gap over the action row and under its title (the launcher's own layout)
const WINDOW_W: f32 = 320.0;
const WINDOW_GAP: f32 = 8.0;

/// Why VIEW REPLAY and SAVE REPLAY cannot be used (None: they can)
pub fn replay_reason(r: &Results) -> Option<&'static str> {
    match (&r.recording, r.men.len()) {
        (Some(_), _) => None,
        (None, n) if n > 1 => Some(SQUAD_NOT_RECORDED),
        (None, _) => Some(NOT_RECORDED),
    }
}

pub const NOT_RECORDED: &str = "This run was not recorded";
pub const SQUAD_NOT_RECORDED: &str = "Squad missions cannot be recorded yet";

/// The string table's key of a man's status on his banner: READY, or FATIGUED when he came out of the mission so,
/// WOUNDED, INCAPACITATED, or K.I.A. for a dead man
pub fn status_key(m: &Man) -> &'static str {
    match m.health {
        Health::Whole if m.fatigued => "OPS_HEALTH_FATIGUED",
        Health::Whole => "OPS_HEALTH_READY",
        Health::Wounded => "OPS_HEALTH_WOUNDED",
        Health::Incapacitated => "OPS_HEALTH_INCAPACITATED",
        Health::Dead => "OPS_HEALTH_DEAD",
    }
}

/// The team table's health light for a man's state
pub fn health_light(h: Health) -> &'static str {
    match h {
        Health::Whole => "ss_health_g",
        Health::Wounded => "ss_health_y",
        Health::Incapacitated => "ss_health_o",
        Health::Dead => "ss_health_r",
    }
}

/// The team picture's letter: blue, red, green, gold
pub fn team_letter(team: u32) -> char {
    ['b', 'r', 'g', 'd'][team.min(3) as usize]
}

/// MISSION in the mission box: the briefing's name with its first word left out ("M02 Cold Thunder" is "Cold
/// Thunder", "Generic Terrorist Hunt" is "Terrorist Hunt")
pub fn mission_name(name: &str) -> String {
    crate::shell::debrief::after_first_word(name).to_string()
}

/// A time as the mission box shows it: hours, minutes and seconds ("0:14:32")
pub fn clock(secs: u32) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// A time of the extra stats and the timeline: minutes and seconds ("4:31")
pub fn clock_short(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The TOTAL TEAM STATS row: kills, hit percentage, rounds fired, rounds taken
pub fn totals(r: &Results) -> [u32; 4] {
    let men = &r.men;
    [
        men.iter().map(|m| m.kills).sum(),
        rf::team_hit_percent(men.iter().map(|m| (m.hit_ratio(), m.shots))),
        men.iter().map(|m| m.shots).sum(),
        men.iter().map(|m| m.taken).sum(),
    ]
}

/// A man's four numbers in the table and on his big line
pub fn numbers(m: &Man) -> [u32; 4] {
    [m.kills, m.hit_percent(), m.shots, m.taken]
}

/// The timeline's kinds in the legend's order, with their words
pub const LEGEND: [(Mark, &str); 5] = [(Mark::Contact, "First contact"), (Mark::Kill, "Kill"), (Mark::Wound, "Wound"), (Mark::Death, "Death"), (Mark::Objective, "Objective")];

/// How a timeline event is drawn: by shape and colour
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Contact,
    Kill,
    Wound,
    Death,
    Objective,
}

impl Mark {
    pub fn of(k: EventKind) -> Mark {
        match k {
            EventKind::Kill => Mark::Kill,
            EventKind::Wound => Mark::Wound,
            EventKind::Death => Mark::Death,
            EventKind::Objective => Mark::Objective,
        }
    }

    fn colour(self) -> Color32 {
        match self {
            Mark::Contact => TEXT,
            Mark::Kill => ACCENT,
            Mark::Wound => WOUND,
            Mark::Death => DEATH,
            Mark::Objective => OBJECTIVE,
        }
    }
}

/// The timeline's own colours (par+: launcher_results): a wound's yellow, a death's red, an objective's green
const WOUND: Color32 = Color32::from_rgb(232, 214, 61);
const DEATH: Color32 = Color32::from_rgb(220, 64, 56);
const OBJECTIVE: Color32 = Color32::from_rgb(96, 196, 112);

/// What a timeline event says when hovered or stepped to: "4:31  Burke wounded in the leg"
pub fn event_line(r: &Results, e: &rf::Event, word: &dyn Fn(&str) -> String) -> String {
    let name = |slot: usize| r.men.iter().find(|m| m.slot == slot).map(|m| surname(&m.name)).unwrap_or_else(|| format!("p{slot}"));
    let who = e.who.map(name).unwrap_or_default();
    let target = |id: &str| -> String {
        match id.strip_prefix('p').and_then(|s| s.parse::<usize>().ok()) {
            Some(slot) => name(slot),
            None if id.starts_with('n') => "a terrorist".to_string(),
            None => id.to_string(),
        }
    };
    let what = match e.kind {
        EventKind::Kill => format!("{who} killed {}", target(&e.what)),
        EventKind::Wound => format!("{who} wounded in the {}", part_word(&e.what)),
        EventKind::Death if e.what.is_empty() => format!("{who} killed"),
        EventKind::Death => format!("{who} killed by {}", target(&e.what)),
        EventKind::Objective => match e.what.rsplit_once(' ') {
            Some((key, state)) => format!("{} : {}", word(key), word(if state == "met" { "EGSW_OBJ_SUCCESS" } else { "EGSW_OBJ_FAILURE" })),
            None => e.what.clone(),
        },
    };
    format!("{}  {what}", clock_short(e.t))
}

/// A body part as a sentence says it
fn part_word(part: &str) -> &'static str {
    match part {
        "Head" => "head",
        "Torso" => "chest",
        "Abdomen" => "stomach",
        "LeftLeg" | "RightLeg" => "leg",
        "LeftArm" | "RightArm" => "arm",
        _ => "body",
    }
}

/// The last word of a name ("Domingo Chavez" is "Chavez")
fn surname(name: &str) -> String {
    name.rsplit(' ').next().unwrap_or(name).to_string()
}

/// "First win at <difficulty> on this level", when this run's win was the level's first at that difficulty
pub fn first_win_line(r: &Results, difficulty_word: &str) -> Option<String> {
    let m = r.medal.as_ref()?;
    (m.wins_before == 0 && m.wins_after > 0).then(|| format!("First win at {difficulty_word} on this level"))
}

/// The logo's frame: one turn of its 12 frames every 2 seconds (par+: launcher_results)
pub fn logo_frame(seconds: f64) -> u32 {
    ((seconds.max(0.0) * LOGO_FRAMES as f64 / LOGO_TURN_S) as u64 % LOGO_FRAMES as u64) as u32
}

const LOGO_FRAMES: u32 = crate::loading::LOGO_FRAMES;
const LOGO_TURN_S: f64 = 2.0;
/// The medal line's fade in (par+: launcher_results)
const MEDAL_FADE_S: f64 = 0.3;

/// A picture with its colour key made clear, premultiplied, so a scaled picture has no fringe of the key's colour
pub fn premultiplied(px: &mut [u8]) {
    for c in px.chunks_exact_mut(4) {
        let a = c[3] as u32;
        for v in &mut c[..3] {
            *v = (*v as u32 * a / 255) as u8;
        }
    }
}

// ------------------------------------------------------------------------------------------------ drawing

/// The words sizes (the game's font): the title, the outcome (2x of its 24), a row, the heading's words, the mission
/// box, the banner's lines, the big line's numbers
const TAB_TEXT: u32 = 22;
const OUTCOME_SCALE: f32 = 2.0;
const ROW_TEXT: u32 = 16;
const SMALL_TEXT: u32 = 10;
const BOX_TEXT: u32 = 16;
const CARD_TEXT: u32 = 18;
const BIG_TEXT: u32 = 24;
/// egui's font for the objectives, the medal line, the blocks and the timeline
const LINE_TEXT: f32 = 17.0;
const BLOCK_TEXT: f32 = 15.0;
/// The flag's and the logo's scale; the game's table pictures' scale
const FLAG_SCALE: f32 = 1.7;
const PIC_SCALE: f32 = 2.0;
/// The game's sort pictures and row pictures have four frames: 0 as they rest, 1 lit (the sorted column, the picked row)
const FRAMES: u32 = 4;
const LIT: u32 = 1;
const LOGO: &str = crate::loading::LOGO;
/// The outcome's font, and the game's colour keys
const OUTCOME_FONT: &str = "IMPACT24_A";
const RESULTS_COLOURS: [&str; 3] = ["RSC_PMC_TEXT_PLAN_RESULTS_1", "RSC_PMC_TEXT_PLAN_RESULTS_2", "RSC_PMC_TEXT_PLAN_RESULTS_3"];
const LABEL_COLOUR: &str = "RSC_PMI_ADVISOR_TITLE";
const CARD_COLOUR: &str = "RSC_SPSA_TEXT";
const SORT_PICS: [&str; 4] = ["ss_sortkills", "ss_sorthitpercentage", "ss_sortroundsfired", "ss_sortroundstaken"];
const NUMBER_WORDS: [&str; 4] = ["SPSSW_KILLS", "SPSSW_HIT_PERCENTAGE", "SPSSW_ROUNDS_FIRED", "SPSSW_ROUNDS_TAKEN"];

impl super::Launcher {
    /// The results rr wrote for the game that just ended, when there are ones newer than its start: the page shows
    /// them, CONTINUE then going to `back_to`; none (a crash, a quit before the end), no page
    pub(super) fn results_after_game(&mut self, back_to: Screen) -> bool {
        let Some(dir) = self.data_dir() else { return false };
        let read = rf::read_last_for(&dir, self.launched_at, Some(&self.attempt));
        // The start is over: its pointer goes, read or not
        rf::forget(&dir, Some(&self.attempt));
        let Some(r) = read else { return false };
        // How the game was started decides CONTINUE, RETRY and the SELECT window
        let run = match self.last_launch.as_ref() {
            Some((spec, _)) if !spec.couch.is_empty() => Run::Couch,
            Some((spec, recent)) => {
                let training = recent.as_ref().filter(|r| super::super::recent::kind_mode(&r.kind) == Some(super::super::catalog::Mode::Training)).map(|r| self.catalog.plays_at_once(&r.mission));
                run_of(spec.shell_return.as_deref(), spec.play.is_some(), training, &r)
            }
            None => Run::Custom,
        };
        let start = self.last_launch.clone().map(|(spec, recent)| Start { spec, recent, planned: self.last_planned.clone() });
        self.results = State { run, start, ..State::load(r, back_to) };
        self.go(Screen::Results);
        true
    }

    /// The RESULTS page: its keys, pad and mouse, then its draw
    pub(super) fn results_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let mut acts = pad;
        if !ops_gear::typing(ctx) && !self.typed_before {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
            acts.extend(ctx.input(|i| ops_gear::shoulders(&i.events)));
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let now = ctx.input(|i| i.time);
        self.results.shown_at.get_or_insert(now);
        let out = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::layout([size.x, size.y], 1, 0, 0, false, 0).u, origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.results_draw(ui, &ink, &mut glyphs, set, &acts, now)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        // The logo turns
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        match out {
            Out::Stay => {}
            Out::Continue => self.results_continue(ctx),
            // B / Esc opens the SELECT window (par+: launcher_results; the game's Esc does nothing on its RESULTS)
            Out::Selection => self.results.window = Some(Window::Selection),
            Out::Retry => {
                if retry_on(&self.results.run) {
                    self.results.window = Some(Window::Retry);
                }
            }
            Out::Picked(p) => self.results_pick(ctx, p),
            Out::Home => self.go(Screen::Home),
            Out::ViewReplay => {
                let rec = self.results.results.as_ref().and_then(|r| r.recording.clone());
                if let Some(file) = rec {
                    self.watch_replay(ctx, Path::new(&file));
                }
            }
            Out::Watch(_) => {
                // rr's replays start from their beginning: the replay is played from there
                let rec = self.results.results.as_ref().and_then(|r| r.recording.clone());
                if let Some(file) = rec {
                    self.watch_replay(ctx, Path::new(&file));
                }
            }
            Out::SaveReplay => {
                self.last = Some("SAVE REPLAY: the replays page keeps the recording; it opens from HOME's REPLAYS".to_string());
            }
            Out::Biography(k) => self.results.bio = Some(k),
        }
    }

    /// CONTINUE: where the game's goes for the run's start (`onward`)
    fn results_continue(&mut self, ctx: &egui::Context) {
        match onward(&self.results.run) {
            None => {}
            Some(Onward::To(s)) => self.go(s),
            // The campaign's own credits, which its final movie follows
            Some(Onward::Credits) => self.play_credits_of("credits:final", ctx),
            Some(Onward::NextMission { pack, folder, mission }) => {
                // rr's own CONTINUE saves the next mission (the results say when it did); left some other way,
                // the launcher saves it from the results, as that CONTINUE does
                if let Err(why) = self.results_continue_save(&pack, &folder, &mission) {
                    self.go(Screen::Campaign);
                    self.campaign_reselect(&pack, &folder, &mission);
                    self.last = Some(format!("The campaign could not go on: {why}"));
                    self.last_alert = true;
                    return;
                }
                self.results_campaign_flow(&pack, &folder, &mission)
            }
        }
    }

    /// The won campaign mission's CONTINUE save (`campaign_ui::continue_save_to`), all of it from the results' own
    /// campaign (pack, folder, mission and next mission), unless the results say rr's own CONTINUE made it.
    /// When the campaign list now names another next mission, nothing is written
    fn results_continue_save(&mut self, pack: &str, folder: &str, next: &str) -> Result<(), String> {
        let run = self.results.run.clone();
        if !launcher_saves(&run) {
            return Ok(());
        }
        let (Run::Campaign { mission, .. }, Some(r)) = (run, self.results.results.clone()) else { return Ok(()) };
        let user = self.user.clone().ok_or("no user data folder to save in")?;
        let d = debrief_of(&r, &|k: &str| self.word(k));
        crate::shell::campaign_ui::continue_save_to(&self.root, &user, pack, folder, &mission, &d, next)
    }

    /// The campaign mission `mission` of `folder` in `pack` entered as RESUME enters it (its save read: BRIEFING with
    /// the roster it holds). One the campaign has not reached (the game's own CONTINUE saves the next mission) opens the
    /// CAMPAIGN page on that campaign and says so
    fn results_campaign_flow(&mut self, pack: &str, folder: &str, mission: &str) {
        self.campaign_read();
        let found = super::campaign_page::flat(&self.campaign_packs).into_iter().find(|c| c.pack == pack && c.folder.eq_ignore_ascii_case(folder)).and_then(|c| {
            let m = c.missions.iter().find(|m| m.file.eq_ignore_ascii_case(mission) && m.reached)?.clone();
            Some((c.clone(), m))
        });
        match found {
            Some((c, m)) => {
                self.campaign_resume(&c, &m);
                self.origin = super::super::flow::Origin::Campaign;
            }
            None => {
                self.go(Screen::Campaign);
                self.campaign_reselect(pack, folder, mission);
                self.last = Some(format!("{mission} is not reached in this campaign"));
                self.last_alert = true;
            }
        }
    }

    /// A line of the RETRY or SELECT window picked
    fn results_pick(&mut self, ctx: &egui::Context, p: Pick) {
        self.results.window = None;
        match p {
            Pick::Cancel => {}
            Pick::RetryAction => self.retry_last(ctx),
            Pick::RetryPlan => self.retry_plan(ctx),
            other => {
                if let Some(a) = ask_of(other) {
                    self.apply(super::super::flow::Back::Ask(a));
                }
            }
        }
    }

    /// RETRY PLAN, as the game's: the mission's planning anew, nothing of the run carried. A custom mission's flow on
    /// BRIEFING (its first show: brief 1 and its voice), the roster empty, the PLAN row on the mission's own plan; a
    /// course's flow the same; a campaign mission's flow with its save read again (the roster as at the mission's start,
    /// the plan from the campaign's milestone copy); a practice practised again
    pub(super) fn retry_plan(&mut self, ctx: &egui::Context) {
        let start = self.retry_start();
        let mission = start.as_ref().map(|(s, r, _)| r.as_ref().map_or_else(|| s.mission.clone(), |r| r.mission.clone())).unwrap_or_default();
        let to = replan(&self.results.run, &mission);
        if let Some((spec, ..)) = start.filter(|_| to != Replan::Again) {
            self.as_played(&spec, matches!(to, Replan::Campaign { .. }));
        }
        match to {
            Replan::Flow(m) => {
                self.go_to(&m);
                self.roster_for_mode();
                self.pick_seen = self.picked.clone();
                self.results_fresh_squad();
                self.go(Screen::Flow(super::super::ops_gear::Page::Briefing));
            }
            Replan::Course(id) => {
                self.enter_course(&id);
                self.pick_seen = self.picked.clone();
                self.results_fresh_squad();
                self.flow_mark = Some((self.roster_revision(), self.plan_choices));
                self.origin = super::super::flow::Origin::Training;
            }
            Replan::Campaign { pack, folder, mission } => self.results_campaign_flow(&pack, &folder, &mission),
            Replan::Again => self.retry_last(ctx),
        }
    }

    /// The pages' difficulty, watch mode and terrorists as the run `spec` was started with, whatever they were set to since
    /// (`campaign`: watch mode alone, as its difficulty is the campaign's)
    fn as_played(&mut self, spec: &super::super::run::LaunchSpec, campaign: bool) {
        self.observe = spec.observe || spec.shell_return.as_deref().is_some_and(|s| s.starts_with(super::super::campaign::WATCH_STATE));
        if !campaign {
            self.difficulty = spec.difficulty;
            self.terrorists = spec.terrorists.unwrap_or(self.terrorists);
        }
    }

    /// Nothing of the run carried into its planning: the roster empty, the PLAN row on the mission's own plan
    fn results_fresh_squad(&mut self) {
        self.plan_flow.pick = 0;
        self.plan_flow.cursor = 0;
        self.gear().load_roster(Vec::new());
    }

    /// A picture of the game: frame `frame` of `frames` stacked top to bottom; `keyed` clears the colour key (and is
    /// premultiplied) for pictures drawn over others
    fn results_pic(&mut self, ctx: &egui::Context, name: &str, frame: u32, frames: u32, keyed: bool) -> Option<egui::TextureHandle> {
        let key = (format!("{name}{}", if keyed { "#k" } else { "" }), frame, frames);
        if let Some(t) = self.results.pics.get(&key) {
            return t.clone();
        }
        let read = || -> Option<(u32, u32, Vec<u8>)> {
            if keyed {
                let path = self.dp.find_in(&crate::shell::assets::BITMAP_DIRS, name, "rsb")?;
                let rsb = crate::rsb::read(&path).ok()?;
                let mut px = rsb.to_rgba8_keyed_solid(self.transparent);
                premultiplied(&mut px);
                Some((rsb.width, rsb.height, px))
            } else {
                super::super::briefing::picture_rgba(&self.dp, name)
            }
        };
        let t = read().and_then(|(w, h, px)| {
            let fh = h / frames.max(1);
            let start = (frame.min(frames.max(1) - 1) * fh * w * 4) as usize;
            let end = start + (fh * w * 4) as usize;
            let slice = px.get(start..end)?;
            let img = if keyed {
                egui::ColorImage::from_rgba_premultiplied([w as usize, fh as usize], slice)
            } else {
                egui::ColorImage::from_rgba_unmultiplied([w as usize, fh as usize], slice)
            };
            Some(ctx.load_texture(format!("results:{}:{frame}:{frames}", key.0), img, egui::TextureOptions::LINEAR))
        });
        self.results.pics.insert(key, t.clone());
        t
    }

    /// Draws `name`'s frame at its size times `scale`, its top left at `at` (nothing when the game has no such picture)
    fn results_draw_pic(&mut self, ink: &Ink, name: &str, frame: u32, frames: u32, at: Pos2, scale: f32, keyed: bool) -> Option<Rect> {
        let t = self.results_pic(&ink.cx.ctx, name, frame, frames, keyed)?;
        let r = Rect::from_min_size(at, t.size_vec2() * scale * ink.cx.u);
        ink.cx.p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        Some(r)
    }

    fn results_colour(&self, key: &str) -> Color32 {
        self.colours.get(key).map_or(TEXT, |[r, g, b]| Color32::from_rgb(*r, *g, *b))
    }

    /// The page drawn; what it asks of the launcher
    fn results_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, acts: &[Action], now: f64) -> Out {
        let Some(r) = self.results.results.clone() else { return Out::Home };
        let cx = ink.cx;
        let size = [ui.max_rect().width(), ui.max_rect().height()];
        let n = r.men.len();
        let extra = r.extra.is_some();
        if !extra {
            self.results.cols.clear();
        }
        self.results.pick = self.results.pick.min(n.saturating_sub(1));
        let mut out = Out::Stay;
        // A menu or the biography open takes the keys
        let menu_open = self.results.columns_open || self.results.row_menu.is_some() || self.results.bio.is_some() || self.results.window.is_some();
        let mut foot_acts = Vec::new();
        if !menu_open {
            for &a in acts {
                if self.results.zone == Zone::Foot && matches!(a, Action::Move(Dir::Left | Dir::Right) | Action::Confirm) {
                    foot_acts.push(a);
                    continue;
                }
                if self.results.zone == Zone::Foot && a == Action::Move(Dir::Up) {
                    foot_acts.push(a);
                }
                let o = act(&mut self.results, a);
                if o != Out::Stay {
                    out = o;
                }
            }
        }
        let st_pick = self.results.pick;
        // With the extra stats, how the terrorists ended has the first line, over the objectives
        let ended = terrorists_line(&r).filter(|_| extra);
        let l = lay::layout(size, n, st_pick, r.goals.len() + ended.is_some() as usize, extra, self.results.cols.len());
        let u = l.u;
        let rect = |x: &R| cx.rect(x);
        // The header: HOME, the divider, RESULTS with its accent foot, the mission block's words at the right
        let band = rect(&l.header);
        ink.fill(band, PANEL);
        cx.p.hline(band.x_range(), band.bottom(), Stroke::new(1.0, LINE));
        let crumb = rect(&l.crumb);
        let resp = ui.interact(crumb, egui::Id::new("results-crumb"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ink.say_in(TAB_TEXT, crumb, Align::Min, 0.0, "HOME", if resp.hovered() { TEXT } else { DIM });
        if resp.clicked() {
            out = Out::Picked(Pick::MainMenu);
        }
        ink.fill(rect(&l.divider), LINE);
        let title = self.word("EGSW_TITLE");
        let tr = rect(&l.title);
        let tw = ink.text_w(TAB_TEXT, &title);
        ink.say_in(TAB_TEXT, tr, Align::Min, 0.0, &title, TEXT);
        ink.fill(Rect::from_min_size(Pos2::new(tr.left(), rect(&l.title_foot).top()), Vec2::new(tw, rect(&l.title_foot).height())), ACCENT);
        self.results_block(ink, &r, l.block_right + cx.origin.x);
        // The left column
        let hover_row = self.results_table(ui, ink, &r, &l, now);
        // TOTAL TEAM STATS
        ink.fill(rect(&l.total_rule), LINE);
        let total = rect(&l.total);
        ink.say_in(ROW_TEXT, Rect::from_min_max(Pos2::new(rect(&l.name).left(), total.top()), total.max), Align::Min, 0.0, &self.word("EGSW_TEAM_STATS"), TEXT);
        for (k, v) in totals(&r).iter().enumerate() {
            let c = rect(&l.numbers[k]);
            ink.say_in(ROW_TEXT, Rect::from_min_max(Pos2::new(c.left(), total.top()), Pos2::new(c.right(), total.bottom())), Align::Max, 12.0 * u, &v.to_string(), TEXT);
        }
        // The objectives: "<text> : Success" when met, else Failure (the mission is over)
        if let (Some(line), Some(rr)) = (&ended, l.objectives.first()) {
            let gl = ink.body_galley(LINE_TEXT, line, BODY, f32::INFINITY);
            cx.p.galley(Pos2::new(rect(rr).left(), rect(rr).center().y - gl.size().y / 2.0), gl, BODY);
        }
        for (k, rr) in l.objectives.iter().skip(ended.is_some() as usize).enumerate() {
            let Some(goal) = r.goals.get(k) else { break };
            let state = self.word(if goal.state == GoalState::Met { "EGSW_OBJ_SUCCESS" } else { "EGSW_OBJ_FAILURE" });
            // A goal that failed adds its reason after the word
            let line = match goal.reason.as_deref().filter(|_| goal.state == GoalState::Failed) {
                Some(why) => format!("{} : {} : {}", self.word(&goal.key), state, self.word(why)),
                None => format!("{} : {}", self.word(&goal.key), state),
            };
            let fit = widgets::body_fit(ink, LINE_TEXT, &line, rect(rr).width());
            let gl = ink.body_galley(LINE_TEXT, &fit, BODY, f32::INFINITY);
            cx.p.galley(Pos2::new(rect(rr).left(), rect(rr).center().y - gl.size().y / 2.0), gl, BODY);
        }
        // The timeline
        if let Some(t) = l.timeline {
            if let Some(o) = self.results_timeline(ui, ink, g, set, &r, &t, hover_row) {
                out = o;
            }
        }
        // The mission box
        self.results_mission_box(ink, &r, &l);
        // The right column
        self.results_right(ui, ink, &r, &l, now);
        // The foot: the rule and the action row
        ink.fill(rect(&l.foot_rule), LINE);
        if let Some(o) = self.results_foot(ui, ink, g, set, &r, rect(&l.action), &foot_acts) {
            out = o;
        }
        // The menus and the biography over the page
        if let Some(o) = self.results_menus(ui, ink, g, set, &r, &l, acts) {
            out = o;
        }
        out
    }

    /// The mission block at the header's right (spec 4.0, results-1080.png): the map's name over the mission's type in a
    /// well, a rule, the difficulty's medal and word, as every flow page's header has it
    fn results_block(&mut self, ink: &Ink, r: &Results, right: f32) {
        use super::super::ops_layout as ol;
        let cx = ink.cx;
        let u = cx.u;
        let stem = Path::new(&r.mission).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // A hunt beside a campaign mission of its name is listed with its type
        let stem = if self.mission(&r.mission).is_some() { r.mission.clone() } else { stem };
        let title = self.mission(&stem).map_or_else(|| stem.clone(), |m| m.title.clone());
        let map = super::super::names::level_name(&stem, &title, &self.strings, None).map;
        let one = ol::block_one_line(u);
        let name_size = if one { SMALL_TEXT_OCRB } else { BLOCK_NAME_TEXT };
        let most = ol::BLOCK_TEXT_MOST * u;
        let name = ol::fit(&map.to_uppercase(), most, |t| ink.text_w(name_size, t));
        let kind = ol::fit(&r.kind.as_deref().map(|k| self.word(k)).unwrap_or_default().to_uppercase(), most, |t| ink.text_w(SMALL_TEXT_OCRB, t));
        let difficulty = crate::mission::Difficulty::parse(&r.difficulty);
        let word = difficulty.map(|d| self.difficulty_name(d)).unwrap_or_default().to_uppercase();
        let row = difficulty.map(|d| crate::shell::rewards::difficulty_row(match d {
            crate::mission::Difficulty::Easy => 0,
            crate::mission::Difficulty::Medium => 1,
            crate::mission::Difficulty::Hard => 2,
        }));
        let ctx = cx.ctx.clone();
        let medal = row.and_then(|row| self.gear().medal(&ctx, row));
        let msz = medal.as_ref().map_or([0.0; 2], |t| (t.size_vec2() * BLOCK_MEDAL_SCALE * u).into());
        let b = ol::mission_block([cx.ctx.content_rect().width(), cx.ctx.content_rect().height()], right - cx.origin.x, ol::BlockWidths { name: ink.text_w(name_size, &name), kind: ink.text_w(SMALL_TEXT_OCRB, &kind), word: ink.text_w(BLOCK_NAME_TEXT, &word), medal: msz });
        let well = cx.rect(&b.well);
        ink.round(well, super::super::tokens::RADIUS, BG);
        cx.p.rect_stroke(well, super::super::tokens::RADIUS * u, Stroke::new(u.max(1.0), LINE), egui::StrokeKind::Inside);
        ink.say(name_size, cx.rect(&b.name).left_top(), Align::Min, &name, TEXT);
        ink.say(SMALL_TEXT_OCRB, cx.rect(&b.kind).left_top(), Align::Min, &kind, DIM);
        ink.fill(cx.rect(&b.rule), LINE);
        if let Some(t) = medal {
            cx.p.image(t.id(), cx.rect(&b.medal), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        ink.say(BLOCK_NAME_TEXT, cx.rect(&b.word).left_top(), Align::Min, &word, TEXT);
    }

    /// MISSION, LOCATION and DATE from the mission's briefing (the name without its first word, a course's whole), and ELAPSED TIME
    fn results_mission_texts(&self, r: &Results) -> [String; 4] {
        let stem = if crate::mission::typed_name(&r.mission).is_some() { r.mission.clone() } else { Path::new(&r.mission).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() };
        let difficulty = crate::mission::Difficulty::parse(&r.difficulty).unwrap_or_default();
        let keys = super::super::briefing::load(&self.dp, &self.strings, &stem, difficulty, &[]).map(|b| b.keys_text);
        let [name, location, date, time] = keys.unwrap_or_default();
        let course = matches!(self.results.run, Run::Training { .. });
        [crate::shell::debrief::shown_name(&name, course).to_string(), location, format!("{date} {time}").trim().to_string(), clock(r.seconds)]
    }

    /// The team table: the heading with the game's pictures and words, the Columns button, a row a man; the row the
    /// mouse is over
    fn results_table(&mut self, ui: &egui::Ui, ink: &Ink, r: &Results, l: &Layout, now: f64) -> Option<usize> {
        let cx = ink.cx;
        let u = l.u;
        let _ = now;
        let rect = |x: &R| cx.rect(x);
        // The heading: team, health and name pictures, then the number columns' pictures (lit when sorted by) and words
        self.results_draw_pic(ink, "ss_sortping", 0, FRAMES, rect(&l.ping).min, PIC_SCALE, false);
        self.results_draw_pic(ink, "ss_sorthealth", 0, FRAMES, rect(&l.health).min, PIC_SCALE, false);
        self.results_draw_pic(ink, "ss_sortname", 0, FRAMES, rect(&l.name).min, PIC_SCALE, false);
        ink.say(SMALL_TEXT, Pos2::new(rect(&l.name).left(), rect(&l.head).bottom() - 14.0 * u), Align::Min, &self.word("SPSSW_NAME").to_uppercase(), DIM);
        let cols: Vec<Column> = [Column::Kills, Column::HitPercent, Column::Fired, Column::Taken].into_iter().chain(self.results.cols.iter().map(|s| Column::Extra(*s))).collect();
        for (k, col) in cols.iter().enumerate() {
            let c = rect(&l.numbers[k]);
            let sorted = matches!(self.results.sort, Some((s, _)) if s == *col);
            let resp = ui.interact(c, egui::Id::new(("results-sort", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.results.click_sort(*col);
            }
            let word = match col {
                Column::Extra(s) => s.word().to_uppercase(),
                _ => self.word(NUMBER_WORDS[k]).to_uppercase(),
            };
            if k < 4 {
                let pic_w = 50.0 * u;
                let at = Pos2::new(c.right() - 12.0 * u - pic_w, c.top());
                self.results_draw_pic(ink, SORT_PICS[k], if sorted { LIT } else { 0 }, FRAMES, at, PIC_SCALE, false);
            } else if sorted {
                ink.fill(Rect::from_min_size(Pos2::new(c.left() + 8.0 * u, c.top() + 28.0 * u), Vec2::new(c.width() - 20.0 * u, 2.0 * u)), ACCENT);
            }
            let fit = widgets::body_fit(ink, 11.0, &word, c.width() - 12.0 * u);
            let gl = ink.body_galley(11.0, &fit, if sorted { TEXT } else { DIM }, f32::INFINITY);
            cx.p.galley(Pos2::new(c.right() - 12.0 * u - gl.size().x, c.bottom() - gl.size().y), gl, DIM);
            if resp.hovered() {
                ink.outline(c, 1.0, HOVER);
            }
        }
        // Columns: the extra stats' columns, when the results have them
        let cb = rect(&l.columns);
        let has_extra = r.extra.is_some();
        ink.round(cb, super::super::tokens::RADIUS, if has_extra { RAISED } else { PANEL });
        let resp = ui.interact(cb, egui::Id::new("results-columns"), Sense::click());
        let resp = if has_extra { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        ink.body(Rect::from_min_max(cb.min + Vec2::new(12.0 * u, 7.0 * u), cb.max - Vec2::new(28.0 * u, 0.0)), BLOCK_TEXT, 1, "Columns", if has_extra { TEXT } else { DIM });
        widgets::chevron(ink, Pos2::new(cb.right() - 16.0 * u, cb.center().y), true);
        if resp.clicked() && has_extra {
            self.results.columns_open = !self.results.columns_open;
        }
        // The pad's ring on it (Up from the first row); its help line says why it is off
        if self.results.zone == Zone::Columns {
            ink.ring(cb);
        }
        if (resp.hovered() || self.results.zone == Zone::Columns) && !has_extra {
            widgets::tooltip(ink, cb.left_bottom() + Vec2::new(0.0, 6.0 * u), &[], &[COLUMNS_OFF.to_string()], None);
        }
        // The rows
        let mut hovered = None;
        for (k, rr) in l.rows.iter().enumerate() {
            let at = l.first + k;
            let Some(&man) = self.results.order.get(at) else { break };
            let m = &r.men[man];
            let row = rect(rr);
            let picked = at == self.results.pick;
            let resp = ui.interact(row, egui::Id::new(("results-row", at)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() {
                self.results.click_row(at);
                self.results.zone = Zone::Table;
                self.results.foot = None;
            }
            if resp.secondary_clicked() {
                self.results.click_row(at);
                self.results.row_menu = Some(at);
            }
            if resp.hovered() {
                hovered = Some(man);
            }
            if picked {
                ink.fill(row, SELECTED);
            }
            let frame = if picked { LIT } else { 0 };
            let l_ = team_letter(m.team);
            self.results_draw_pic(ink, &format!("ss_ping_{l_}"), frame, FRAMES, Pos2::new(rect(&l.ping).left(), row.top() + 2.0 * u), PIC_SCALE, false);
            self.results_draw_pic(ink, health_light(m.health), frame, FRAMES, Pos2::new(rect(&l.health).left(), row.top() + 2.0 * u), PIC_SCALE, false);
            let name_end = l.numbers.first().map_or(rect(&l.name).right(), |n| rect(n).left());
            let name_box = Rect::from_min_max(Pos2::new(rect(&l.name).left(), row.top()), Pos2::new(name_end, row.bottom()));
            let (fit, _) = widgets::name_fit(ink, &m.name, name_box.width());
            ink.say_in(ROW_TEXT, name_box, Align::Min, 0.0, &fit, if picked || resp.hovered() { TEXT } else { BODY });
            let nums = numbers(m);
            let extra_row = r.extra.as_ref().and_then(|e| e.men.get(man));
            for (c, rc) in l.numbers.iter().enumerate() {
                let text = match c {
                    0..=3 => nums[c].to_string(),
                    _ => match (self.results.cols.get(c - 4), extra_row) {
                        (Some(s), Some(e)) => s.text(e),
                        _ => String::new(),
                    },
                };
                let cr = rect(rc);
                ink.say_in(ROW_TEXT, Rect::from_min_max(Pos2::new(cr.left(), row.top()), Pos2::new(cr.right(), row.bottom())), Align::Max, 12.0 * u, &text, TEXT);
            }
            if !picked {
                cx.p.hline(row.x_range(), row.bottom() + 4.0 * u, Stroke::new(1.0, LINE));
            }
            if picked && self.results.zone == Zone::Table {
                ink.outline(row, 1.0, super::super::tokens::FOCUS);
            }
            if resp.hovered() && !picked {
                ink.outline(row, 1.0, HOVER);
            }
            if resp.hovered() {
                let mut body = Vec::new();
                if let Some(e) = extra_row {
                    let parts: Vec<String> = ["head", "chest", "stomach", "legs"].iter().zip(e.parts).filter(|(_, n)| *n > 0).map(|(w, n)| format!("{w} {n}")).collect();
                    if !parts.is_empty() {
                        body.push(format!("Hit in the {}", parts.join(", ")));
                    }
                }
                widgets::tooltip(ink, ui.ctx().pointer_hover_pos().unwrap_or(row.center()) + Vec2::new(12.0 * u, 16.0 * u), &[(m.name.clone(), String::new())], &body, Some("Menu or right-click: more"));
            }
        }
        // The scroll bar for rows that do not all fit: the wheel and the stick move the pick
        if let Some(bar) = l.scrollbar {
            let track = rect(&bar);
            ink.round(track, 2.0, PANEL);
            let thumb = widgets::thumb_rect(track, lay::ROWS_SHOWN as f32, self.results.order.len() as f32, l.first as f32, u);
            ink.round(thumb, 2.0, DIM);
            crate::launcher::mouse::scrolls(ui.ctx(), rect(&l.rows_area), self.results.pick > 0, self.results.pick + 1 < self.results.order.len());
            let wheel = ui.ctx().input(|i| i.smooth_scroll_delta.y);
            if wheel != 0.0 && rect(&l.rows_area).contains(ui.ctx().pointer_hover_pos().unwrap_or(Pos2::ZERO)) {
                let n = self.results.order.len();
                let to = if wheel < 0.0 { (self.results.pick + 1).min(n - 1) } else { self.results.pick.saturating_sub(1) };
                self.results.click_row(to);
            }
        }
        hovered
    }

    /// The timeline: its heading, the drawn legend, the prompts, the track with an event a mark, the clock's ends;
    /// the hovered or stepped event's line; a click on an event watches from there
    #[allow(clippy::too_many_arguments)]
    fn results_timeline(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, r: &Results, t: &lay::Timeline, hover_row: Option<usize>) -> Option<Out> {
        let cx = ink.cx;
        let u = cx.u;
        let rect = |x: &R| cx.rect(x);
        let head = rect(&t.head);
        let label = self.results_colour(LABEL_COLOUR);
        ink.say_in(SMALL_TEXT, head, Align::Min, 0.0, "TIMELINE", label);
        // The legend: each kind's mark, then its word
        let mut x = rect(&t.legend).left();
        let y = rect(&t.legend).center().y;
        for (mark, word) in LEGEND {
            draw_mark(cx, mark, Pos2::new(x + 6.0 * u, y), u, false);
            let gl = ink.body_galley(BLOCK_TEXT, word, BODY, f32::INFINITY);
            let w = gl.size().x;
            cx.p.galley(Pos2::new(x + 16.0 * u, y - gl.size().y / 2.0), gl, BODY);
            x += 16.0 * u + w + 24.0 * u;
        }
        // The prompts: LB RB step events, A watch from here
        let pr = rect(&t.prompts);
        let key_y = pr.center().y - prompts::KEYCAP_H * u / 2.0;
        let watch = "Watch from here";
        let step = "Step events";
        let aw = prompts::width(ink, g, set, Action::Confirm, input::binding(Action::Confirm).label);
        let watch_w = ink.body_galley(BLOCK_TEXT, watch, BODY, f32::INFINITY).size().x;
        let mut px = pr.right() - watch_w;
        cx.p.galley(Pos2::new(px, pr.center().y - 9.0 * u), ink.body_galley(BLOCK_TEXT, watch, BODY, f32::INFINITY), BODY);
        px -= 8.0 * u + aw;
        prompts::draw(ink, g, set, Pos2::new(px, key_y), Action::Confirm, input::binding(Action::Confirm).label, false);
        let step_w = ink.body_galley(BLOCK_TEXT, step, BODY, f32::INFINITY).size().x;
        px -= 24.0 * u + step_w;
        cx.p.galley(Pos2::new(px, pr.center().y - 9.0 * u), ink.body_galley(BLOCK_TEXT, step, BODY, f32::INFINITY), BODY);
        let rbw = prompts::width(ink, g, set, Action::RB, input::binding(Action::RB).label);
        px -= 8.0 * u + rbw;
        prompts::draw(ink, g, set, Pos2::new(px, key_y), Action::RB, input::binding(Action::RB).label, false);
        let lbw = prompts::width(ink, g, set, Action::LB, input::binding(Action::LB).label);
        px -= 4.0 * u + lbw;
        prompts::draw(ink, g, set, Pos2::new(px, key_y), Action::LB, input::binding(Action::LB).label, false);
        // The track, the clock's ends, the marks
        let track = rect(&t.track);
        cx.p.hline(track.x_range(), track.center().y, Stroke::new(1.0, LINE));
        let end = (r.seconds as f32).max(1.0);
        let gl = ink.body_galley(BLOCK_TEXT, "0:00", BODY, f32::INFINITY);
        cx.p.galley(rect(&t.start).min, gl, BODY);
        let gl = ink.body_galley(BLOCK_TEXT, &clock_short(r.seconds as f32), BODY, f32::INFINITY);
        cx.p.galley(Pos2::new(rect(&t.end).right() - gl.size().x, rect(&t.end).top()), gl, BODY);
        let x_of = |s: f32| track.left() + (s / end).clamp(0.0, 1.0) * track.width();
        let extra = r.extra.as_ref()?;
        // First contact: the man who opened fire first, at his time
        if let Some(e) = extra.men.iter().find(|e| e.first_contact) {
            draw_mark(cx, Mark::Contact, Pos2::new(x_of(e.contact_s.unwrap_or(0.0)), track.center().y), u, false);
        }
        let hover_slot = hover_row.map(|k| r.men[k].slot);
        let mut shown_line = None;
        let mut out = None;
        let lines: Vec<String> = extra.timeline.iter().map(|e| event_line(r, e, &|k: &str| self.word(k))).collect();
        // Marks at one place share one hit: hovering shows the one picked in it (else its first), a click steps through
        // them (par+: launcher_results)
        let xs: Vec<f32> = extra.timeline.iter().map(|e| x_of(e.t)).collect();
        for group in mark_groups(&xs, MARK_HIT * u) {
            let first = group[0];
            let at = Pos2::new(xs[first], track.center().y);
            let hit = Rect::from_center_size(at, Vec2::new(MARK_HIT * u, track.height()));
            let resp = ui.interact(hit, egui::Id::new(("results-event", first)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let picked_here = self.results.event.filter(|e| group.contains(e));
            for &k in &group {
                let e = &extra.timeline[k];
                // The hovered man's events stand out (the table's hover lights his marks)
                let lit = resp.hovered() || self.results.event == Some(k) || (hover_slot.is_some() && e.who == hover_slot);
                draw_mark(cx, Mark::of(e.kind), Pos2::new(xs[k], track.center().y), u, lit);
            }
            if resp.hovered() || picked_here.is_some() {
                let k = picked_here.unwrap_or(first);
                let more = if group.len() > 1 { format!("  ({} of {})", group.iter().position(|g| *g == k).unwrap_or(0) + 1, group.len()) } else { String::new() };
                shown_line = Some((at, format!("{}{more}", lines[k])));
            }
            if resp.clicked() {
                let k = next_in_group(&group, self.results.event);
                self.results.event = Some(k);
                if replay_reason(r).is_none() && group.len() == 1 {
                    out = Some(Out::Watch(extra.timeline[k].t));
                }
            }
        }
        if let Some((at, line)) = shown_line {
            widgets::tooltip(ink, Pos2::new(at.x - 12.0 * u, track.bottom() + 2.0 * u), &[(line, String::new())], &[], replay_reason(r).or(Some("A or click: watch from here")));
        }
        out
    }

    /// MISSION, LOCATION, DATE, ELAPSED TIME: the game's labels in its colour, the values, a rule between rows
    fn results_mission_box(&self, ink: &Ink, r: &Results, l: &Layout) {
        let cx = ink.cx;
        let u = l.u;
        let label = self.results_colour(LABEL_COLOUR);
        let texts = self.results_mission_texts(r);
        for rule in &l.mission_rules {
            ink.fill(cx.rect(rule), LINE);
        }
        for (k, (lr, vr)) in l.mission.iter().enumerate() {
            ink.say_in(SMALL_TEXT, cx.rect(lr), Align::Min, 0.0, &self.word(&format!("EGSW_LABEL_{}", k + 1)), label);
            ink.say_in(BOX_TEXT, cx.rect(vr), Align::Min, 0.0, &texts[k], TEXT);
        }
        let _ = u;
    }

    /// The right column: the outcome, the medal line, his flag and banner, the extra blocks, his big line
    fn results_right(&mut self, ui: &egui::Ui, ink: &Ink, r: &Results, l: &Layout, now: f64) {
        let cx = ink.cx;
        let u = l.u;
        let rect = |x: &R| cx.rect(x);
        // The outcome in the game's font at 2x, its colour by the outcome
        let (key, colour) = match r.outcome {
            rf::Outcome::Complete => ("EGSW_SUCCESS", RESULTS_COLOURS[0]),
            rf::Outcome::Aborted => ("EGSW_ABORTED", RESULTS_COLOURS[1]),
            rf::Outcome::Failed => ("EGSW_FAILURE", RESULTS_COLOURS[2]),
        };
        let words = self.word(key);
        let banner = rect(&l.banner);
        let scale = (OUTCOME_SCALE * u * cx.ctx.pixels_per_point()).max(OUTCOME_SCALE) as u32;
        let line_h = ink.face.named_height(&cx.ctx, OUTCOME_FONT).unwrap_or(24.0) * scale as f32;
        let w = ink.face.named_width(&cx.ctx, &cx.p, OUTCOME_FONT, scale, 24.0, &words);
        let at = Pos2::new(banner.center().x - w / 2.0, banner.center().y - line_h / 2.0);
        ink.face.draw_named(&cx.ctx, &cx.p, OUTCOME_FONT, scale, 24.0, at, &words, self.results_colour(colour));
        // The medal line fades in
        let difficulty = Difficulty_word(self, &r.difficulty);
        if let Some(line) = first_win_line(r, &difficulty) {
            let since = now - self.results.shown_at.unwrap_or(now);
            let alpha = (since / MEDAL_FADE_S).clamp(0.0, 1.0) as f32;
            let colour = TEXT.gamma_multiply(alpha);
            let gl = ink.body_galley(LINE_TEXT, &line, colour, f32::INFINITY);
            let mr = rect(&l.medal);
            // The level list's medal at this difficulty, before the words
            let medal = crate::mission::Difficulty::parse(&r.difficulty)
                .map(|d| crate::shell::rewards::difficulty_row([crate::mission::Difficulty::Easy, crate::mission::Difficulty::Medium, crate::mission::Difficulty::Hard].iter().position(|x| *x == d).unwrap_or(0)))
                .and_then(|row| self.gear().medal(&cx.ctx, row));
            let mw = medal.as_ref().map_or(0.0, |t| t.size_vec2().x * u + 8.0 * u);
            let x = mr.center().x - (gl.size().x + mw) / 2.0;
            if let Some(t) = medal {
                let s = t.size_vec2() * u;
                cx.p.image(t.id(), Rect::from_min_size(Pos2::new(x, mr.center().y - s.y / 2.0), s), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE.gamma_multiply(alpha));
            }
            cx.p.galley(Pos2::new(x + mw, mr.center().y - gl.size().y / 2.0), gl, colour);
        }
        let Some(&man) = self.results.order.get(self.results.pick) else { return };
        let m = r.men[man].clone();
        let op = self.results_operative(&m);
        // His flag at 1.7x, centred in its band, keyed and premultiplied
        if let Some(flag) = op.as_ref().map(|o| format!("{}_el", o.flag)).filter(|f| f.len() > 3) {
            if let Some(t) = self.results_pic(&cx.ctx, &flag, 0, 1, true) {
                let fr = rect(&l.flag);
                let s = t.size_vec2() * FLAG_SCALE * u;
                let k = (fr.width() / s.x).min(fr.height() / s.y).min(1.0);
                let r2 = Rect::from_center_size(fr.center(), s * k);
                cx.p.image(t.id(), r2, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        }
        // His banner under it: the face at 2x, name, specialty, status; the logo turning in its corner
        let card = rect(&l.card);
        ink.round(card, super::super::tokens::RADIUS, PANEL);
        ink.outline(card, 1.0, self.results_team_colour(m.team));
        if let Some(face) = m.actor.as_deref().and_then(|a| self.results_face(a)) {
            self.results_draw_pic(ink, &format!("{}_el", strip_ext(&face)), 0, 1, rect(&l.face).min, PIC_SCALE, false);
        }
        let card_colour = self.results_colour(CARD_COLOUR);
        let specialty = op.as_ref().map(|o| o.specialty.clone()).unwrap_or_default();
        let status = self.word(status_key(&m));
        for (k, text) in [m.name.clone(), specialty, status].iter().enumerate() {
            let lr = rect(&l.lines[k]);
            let (fit, _) = widgets::name_fit(ink, text, lr.width());
            ink.say_in(CARD_TEXT, lr, Align::Min, 0.0, &fit, card_colour);
            if k < 2 {
                cx.p.hline(lr.x_range(), lr.bottom(), Stroke::new(1.0, LINE));
            }
        }
        let since = now - self.results.shown_at.unwrap_or(now);
        self.results_draw_pic(ink, LOGO, logo_frame(since), LOGO_FRAMES, rect(&l.logo).min, 1.0, true);
        // The extra stats' blocks for him
        if let (Some(blocks), Some(e)) = (l.blocks, r.extra.as_ref().and_then(|e| e.men.get(man))) {
            let label = self.results_colour(LABEL_COLOUR);
            let data: [(&str, Vec<(&str, String)>); 3] = [
                ("HITS LANDED", vec![("Head", e.parts[0].to_string()), ("Chest", e.parts[1].to_string()), ("Stomach", e.parts[2].to_string()), ("Legs", e.parts[3].to_string())]),
                ("CONTACT", vec![("Opened fire first", if e.first_contact { "Yes" } else { "No" }.to_string()), ("To first contact", e.contact_s.map_or("-".to_string(), clock_short)), ("Time alive", clock_short(e.alive_s))]),
                ("GADGETS", vec![("Flashbangs", e.flashbangs.to_string()), ("Men stunned", e.stunned.to_string()), ("Charges", e.charges.to_string()), ("Doors breached", e.doors.to_string())]),
            ];
            for (b, (head, rows)) in blocks.iter().zip(data.iter()) {
                let br = rect(b);
                ink.say(SMALL_TEXT, br.min, Align::Min, head, label);
                for (k, (w, v)) in rows.iter().enumerate() {
                    let y = br.top() + (24.0 + k as f32 * 24.0) * u;
                    let gl = ink.body_galley(BLOCK_TEXT, w, BODY, f32::INFINITY);
                    cx.p.galley(Pos2::new(br.left(), y), gl, BODY);
                    let gv = ink.body_galley(BLOCK_TEXT, v, TEXT, f32::INFINITY);
                    let vw = gv.size().x;
                    cx.p.galley(Pos2::new(br.right() - vw, y), gv, TEXT);
                }
            }
        }
        // His big line between the shared rules: the game's column pictures and words, his numbers large
        for rule in &l.right_rules {
            ink.fill(rect(rule), LINE);
        }
        let nums = numbers(&m);
        for (k, br) in l.big.iter().enumerate() {
            let b = rect(br);
            // Each number beside its own picture, the game's word under the two (owner 2026-12-20: a number far from its
            // picture reads as another column's); the word at the 12 px floor of body text (spec 4.7)
            let pic = self.results_draw_pic(ink, SORT_PICS[k], 0, FRAMES, Pos2::new(b.left(), b.top() + 12.0 * u), PIC_SCALE, false);
            let p = pic.unwrap_or_else(|| Rect::from_min_size(Pos2::new(b.left(), b.top() + 12.0 * u), Vec2::splat(36.0 * u)));
            let nx = p.right() + BIG_NUMBER_GAP * u;
            ink.say_in(BIG_TEXT, Rect::from_min_max(Pos2::new(nx, p.top()), Pos2::new(b.right(), p.bottom())), Align::Min, 0.0, &nums[k].to_string(), TEXT);
            let word = self.word(NUMBER_WORDS[k]).to_uppercase();
            let fit = widgets::body_fit(ink, BIG_WORD_TEXT, &word, b.width() - 8.0 * u);
            cx.p.galley(Pos2::new(b.left(), p.bottom() + 6.0 * u), ink.body_galley(BIG_WORD_TEXT, &fit, DIM, f32::INFINITY), DIM);
        }
        let _ = ui;
    }

    /// The team's colour, from the game's table (blue, red, green, gold)
    fn results_team_colour(&self, team: u32) -> Color32 {
        self.results_colour(crate::shell::roster_page::TEAM_COLOURS[(team as usize).min(3)])
    }

    /// The team window picture his actor file names (its second line), whose `_el` version is his banner's face
    fn results_face(&mut self, actor: &str) -> Option<String> {
        if let Some(f) = self.results.faces.get(actor) {
            return f.clone();
        }
        let stem = strip_ext(actor);
        let face = self.dp.find_in(&["actor"], stem, "act").and_then(|p| std::fs::read(p).ok()).and_then(|b| {
            let text = String::from_utf8_lossy(&b).into_owned();
            let quoted: Vec<String> = text.lines().filter_map(|l| {
                let a = l.find('"')?;
                let b = l[a + 1..].find('"')?;
                Some(l[a + 1..a + 1 + b].to_string())
            }).collect();
            quoted.get(1).cloned()
        });
        self.results.faces.insert(actor.to_string(), face.clone());
        face
    }

    /// His operative's files (flag, face, specialty, biography) by his actor file
    fn results_operative(&mut self, m: &Man) -> Option<crate::shell::roster_page::Operative> {
        let actor = m.actor.as_deref()?;
        if self.results.ops.is_empty() {
            self.results.ops = crate::shell::roster_page::load(&self.dp);
        }
        self.results.ops.iter().find(|o| o.actor.eq_ignore_ascii_case(actor)).cloned()
    }

    /// The action row: SELECTION MENU at the left; RETRY, VIEW REPLAY, SAVE REPLAY beside CONTINUE, the one primary.
    /// The replay buttons are off with their reason when the run was not recorded; each button's help line is its own
    /// word
    #[allow(clippy::too_many_arguments)]
    fn results_foot(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, r: &Results, row: Rect, acts: &[Action]) -> Option<Out> {
        let u = ink.cx.u;
        let words = [self.word("EGSW_SELECTION"), self.word("EGSW_RETRY"), self.word("EGSW_VIEW_REPLAY"), self.word("EGSW_SAVE_REPLAY"), self.word("EGSW_CONTINUE")];
        let label = |w: &str| title_case(w);
        let (sel, retry, view, save, cont) = (label(&words[0]), label(&words[1]), label(&words[2]), label(&words[3]), words[4].clone());
        let items = widgets::row_items(ink, g, set, row, Some((Action::Back, sel.as_str())), &[(Action::X, retry.as_str()), (Action::Y, view.as_str()), (Action::Auto, save.as_str())], Some((Action::Confirm, cont.as_str(), true)));
        let reason = replay_reason(r);
        let run = self.results.run.clone();
        let off = |k: usize| -> Option<&'static str> {
            match k {
                1 => (!retry_on(&run)).then(|| retry_off_reason(&run)),
                2 => reason,
                3 => Some(SAVE_REPLAY_OFF),
                4 => onward(&run).is_none().then(|| continue_off_reason(&run)),
                _ => None,
            }
        };
        let on = |k: usize| off(k).is_none();
        let outs = [Out::Selection, Out::Retry, Out::ViewReplay, Out::SaveReplay, Out::Continue];
        let mut out = None;
        // The pad and the arrows in the row
        for a in acts {
            let Some(f) = self.results.foot.as_mut() else { break };
            match a {
                Action::Move(Dir::Left) => *f = f.saturating_sub(1),
                Action::Move(Dir::Right) => *f = (*f + 1).min(items.len() - 1),
                Action::Confirm if on(*f) => out = Some(outs[*f]),
                Action::Move(Dir::Up) => {
                    self.results.zone = Zone::Table;
                    self.results.foot = None;
                }
                _ => {}
            }
        }
        let mut help = None;
        for (k, it) in items.iter().enumerate() {
            let resp = ui.interact(it.rect, widgets::row_item_id(egui::Id::new("results-foot"), k), Sense::click());
            let resp = if on(k) { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            if resp.clicked() && on(k) {
                out = Some(outs[k]);
            }
            let key = input::binding(it.act).label;
            if it.primary && on(k) {
                ink.round(it.rect, super::super::tokens::RADIUS, ACCENT);
                // As the row's items are measured: the key 24u in, the words 12u after it in the row's size
                let kw = prompts::draw(ink, g, set, Pos2::new(it.rect.left() + 24.0 * u, it.rect.center().y - prompts::KEYCAP_H * u / 2.0), it.act, key, true);
                ink.say_in(ROW_TEXT, it.rect, Align::Min, 24.0 * u + kw + 12.0 * u, &it.label, ON_ACCENT);
            } else {
                let colour = if on(k) { BODY } else { DIM.gamma_multiply(0.7) };
                let kw = prompts::draw(ink, g, set, Pos2::new(it.rect.left(), it.rect.center().y - prompts::KEYCAP_H * u / 2.0), it.act, key, false);
                let gl = ink.body_galley(BLOCK_TEXT, &it.label, colour, f32::INFINITY);
                let h = gl.size().y;
                ink.cx.p.galley(Pos2::new(it.rect.left() + kw + 8.0 * u, it.rect.center().y - h / 2.0), gl, colour);
            }
            if resp.hovered() && on(k) {
                ink.outline(it.rect, 1.0, HOVER);
            }
            let focused = self.results.foot == Some(k);
            if focused {
                ink.ring(it.rect);
            }
            if resp.hovered() || focused {
                help = Some((it.rect, off(k).map_or_else(|| it.label.clone(), str::to_string)));
            }
        }
        // The help line of the button under the mouse or the ring: its own word, or why it is off
        if let Some((at, line)) = help {
            widgets::tooltip(ink, Pos2::new(at.left(), at.top() - 40.0 * u), &[], &[line], None);
        }
        out
    }

    /// The RETRY or SELECT window over the action row: the game's SELECT title over its lines (`picks`), CANCEL last.
    /// The pad and the arrows move, A (Enter) or a click picks, B (Esc) or a press outside closes it
    #[allow(clippy::too_many_arguments)]
    fn results_window(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, l: &Layout, w: Window, acts: &[Action]) -> Option<Out> {
        let u = l.u;
        let lines = picks(w, &self.results.run);
        let items: Vec<MenuItem> = lines.iter().map(|(p, on)| MenuItem { label: self.strings.get(p.key()).cloned().unwrap_or_else(|| p.own_word().to_string()), act: None, enabled: *on }).collect();
        let width = WINDOW_W * u;
        let rows = widgets::menu_row(Pos2::ZERO, width, items.len().saturating_sub(1), u).bottom() + widgets::menu_row(Pos2::ZERO, width, 0, u).top();
        let foot = ink.cx.rect(&l.foot_rule);
        let at = Pos2::new(foot.center().x - width / 2.0, foot.top() - rows - WINDOW_GAP * u);
        // The game's words as it has them (its capitals; "EXIT BLACK OPS" keeps the game's name whole)
        let title = self.strings.get("SDW_TITLE").cloned().unwrap_or_else(|| "SELECT".to_string());
        ink.say(ROW_TEXT, Pos2::new(at.x, at.y - ink.face.height(&ink.cx.ctx, ROW_TEXT, u) - WINDOW_GAP * u), Align::Min, &title, TEXT);
        let id = egui::Id::new(match w {
            Window::Retry => "results-retry-window",
            Window::Selection => "results-select-window",
        });
        let mut open = true;
        let picked = widgets::menu(ink, g, set, ui, id, at, width, &items, acts, &mut open);
        if !open {
            self.results.window = None;
        }
        picked.map(|k| Out::Picked(lines[k].0))
    }

    /// The Columns menu, the row's menu and his biography, over the page
    #[allow(clippy::too_many_arguments)]
    fn results_menus(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, r: &Results, l: &Layout, acts: &[Action]) -> Option<Out> {
        let cx = ink.cx;
        let u = l.u;
        if let Some(w) = self.results.window {
            return self.results_window(ui, ink, g, set, l, w, acts);
        }
        if self.results.columns_open {
            let items: Vec<MenuItem> = Stat::ALL
                .iter()
                .map(|s| {
                    let chosen = self.results.cols.contains(s);
                    MenuItem { label: format!("{} {}", if chosen { "\u{2713}" } else { "  " }, s.word()), act: None, enabled: chosen || self.results.cols.len() < MOST_EXTRA_COLUMNS }
                })
                .collect();
            let at = cx.rect(&l.columns).left_bottom() + Vec2::new(0.0, 4.0 * u);
            let mut open = true;
            if let Some(k) = widgets::menu(ink, g, set, ui, egui::Id::new("results-columns-menu"), at, 240.0 * u, &items, acts, &mut open) {
                let s = Stat::ALL[k];
                if let Some(p) = self.results.cols.iter().position(|x| *x == s) {
                    self.results.cols.remove(p);
                    if self.results.sort == Some((Column::Extra(s), true)) || self.results.sort == Some((Column::Extra(s), false)) {
                        self.results.sort_by(None);
                    }
                } else {
                    self.results.cols.push(s);
                }
            }
            self.results.columns_open = open;
            return None;
        }
        if let Some(row) = self.results.row_menu {
            let man = self.results.order.get(row).copied()?;
            let replay = replay_reason(r).is_none();
            let items = [
                MenuItem { label: "Biography".to_string(), act: None, enabled: true },
                MenuItem { label: "Watch from his eyes".to_string(), act: None, enabled: replay },
            ];
            let first = (row >= l.first).then(|| l.rows.get(row - l.first)).flatten().copied().unwrap_or(l.rows_area);
            let at = cx.rect(&first).left_bottom() + Vec2::new(cx.rect(&l.name).left() - cx.rect(&first).left(), 4.0 * u);
            let mut open = true;
            let picked = widgets::menu(ink, g, set, ui, egui::Id::new("results-row-menu"), at, 240.0 * u, &items, acts, &mut open);
            if !open {
                self.results.row_menu = None;
            }
            return match picked {
                Some(0) => Some(Out::Biography(man)),
                Some(1) => {
                    // From his first event: rr's replays start from the beginning
                    let slot = r.men[man].slot;
                    let t = self.results.events().iter().find(|e| e.who == Some(slot)).map_or(0.0, |e| e.t);
                    Some(Out::Watch(t))
                }
                _ => None,
            };
        }
        if let Some(man) = self.results.bio {
            let m = r.men.get(man)?.clone();
            let bio = self.results_operative(&m).map(|o| o.bio).unwrap_or_default();
            let text = if bio.trim().is_empty() { "No biography for this man.".to_string() } else { bio };
            let panel = cx.rect(&l.flag).union(cx.rect(&l.card));
            let mut close = acts.iter().any(|a| matches!(a, Action::Back | Action::Confirm));
            widgets::overlay(ink, ui, egui::Id::new("results-bio"), panel, |ui2, ink2| {
                ink2.round(panel, super::super::tokens::RADIUS, RAISED);
                ink2.outline(panel, 1.0, super::super::tokens::MENU_EDGE);
                ink2.say(CARD_TEXT, panel.min + Vec2::new(16.0 * u, 16.0 * u), Align::Min, &m.name, TEXT);
                ink2.body(Rect::from_min_max(panel.min + Vec2::new(16.0 * u, 56.0 * u), panel.max - Vec2::new(16.0 * u, 16.0 * u)), BLOCK_TEXT, 18, &text, BODY);
                if ui2.interact(panel, egui::Id::new("results-bio-panel"), Sense::click()).clicked() {
                    close = true;
                }
            });
            if close {
                self.results.bio = None;
            }
        }
        None
    }
}

/// His big line: the room from a picture to its number, and the words' size (the body text's floor, spec 4.7)
const BIG_NUMBER_GAP: f32 = 12.0;
const BIG_WORD_TEXT: f32 = 12.0;

/// The header's mission block (spec 4.0): the name's and the word's size, the type's, the medal's scale (as CAMPAIGN's)
const BLOCK_NAME_TEXT: u32 = 16;
const SMALL_TEXT_OCRB: u32 = 12;
const BLOCK_MEDAL_SCALE: f32 = 2.0;

/// The word for a difficulty written in the results file ("hard" is the game's "Elite")
#[allow(non_snake_case)]
fn Difficulty_word(l: &super::Launcher, word: &str) -> String {
    crate::mission::Difficulty::parse(word).map(|d| title_case(&l.difficulty_name(d))).unwrap_or_default()
}

/// How the terrorists ended: killed, given up and still up; none for a mission without any
fn terrorists_line(r: &Results) -> Option<String> {
    let t = r.terrorists;
    let (killed, left) = (t.down.saturating_sub(t.surrendered), t.total.saturating_sub(t.down));
    (t.total > 0).then(|| format!("Terrorists : {killed} killed, {} surrendered, {left} left", t.surrendered))
}

/// A word in title case ("SELECTION MENU" is "Selection menu")
fn title_case(w: &str) -> String {
    let lower = w.to_lowercase();
    let mut c = lower.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A bitmap's name without its extension
fn strip_ext(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(a, _)| a)
}

/// A timeline mark at `at`: first contact a ring, a kill an accent tick, a wound a short yellow tick, a death a tall
/// red tick with a cap, an objective a green diamond; lit, a little larger
fn draw_mark(cx: &Cx, mark: Mark, at: Pos2, u: f32, lit: bool) {
    let k = if lit { 1.4 } else { 1.0 };
    let c = mark.colour();
    match mark {
        Mark::Contact => {
            cx.p.circle_stroke(at, 5.0 * u * k, Stroke::new(2.0 * u, c));
        }
        Mark::Kill => {
            cx.p.rect_filled(Rect::from_center_size(at, Vec2::new(3.0 * u * k, 16.0 * u * k)), 0.0, c);
        }
        Mark::Wound => {
            cx.p.rect_filled(Rect::from_center_size(at + Vec2::new(0.0, -4.0 * u), Vec2::new(3.0 * u * k, 8.0 * u * k)), 0.0, c);
        }
        Mark::Death => {
            cx.p.rect_filled(Rect::from_center_size(at, Vec2::new(3.0 * u * k, 20.0 * u * k)), 0.0, c);
            cx.p.rect_filled(Rect::from_center_size(at + Vec2::new(0.0, -10.0 * u * k), Vec2::new(7.0 * u * k, 4.0 * u * k)), 0.0, c);
        }
        Mark::Objective => {
            let s = 6.0 * u * k;
            cx.p.add(Shape::convex_polygon(vec![at + Vec2::new(0.0, -s), at + Vec2::new(s, 0.0), at + Vec2::new(0.0, s), at + Vec2::new(-s, 0.0)], c, Stroke::NONE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results_file::{Extra, ManExtra};

    fn man(slot: usize, name: &str, ai: AiEnd, kills: u32, shots: u32, hits: u32) -> Man {
        Man { slot, name: name.into(), ai_end: ai, was_player: ai == AiEnd::Player, kills, shots, hits, ..Man::default() }
    }

    fn results(watch: bool) -> Results {
        let lead = if watch { AiEnd::Squad } else { AiEnd::Player };
        Results {
            mission: "CL02.mis".into(),
            difficulty: "hard".into(),
            outcome: rf::Outcome::Complete,
            seconds: 872,
            men: vec![man(0, "Domingo Chavez", lead, 4, 61, 23), man(2, "Ayana Yacoby", AiEnd::Squad, 2, 48, 15), man(5, "Timothy Hanley", AiEnd::Squad, 1, 0, 0)],
            watch,
            ..Results::default()
        }
    }

    // The player's team leads the table (owner 2026-12-20), each team's men in the record's order; the total sums every man
    #[test]
    fn the_terrorists_line_tells_the_killed_from_those_who_gave_up() {
        let of = |total, down, surrendered| terrorists_line(&rf::Results { terrorists: rf::Terrorists { total, down, surrendered }, ..Default::default() });
        assert_eq!(of(120, 118, 3).as_deref(), Some("Terrorists : 115 killed, 3 surrendered, 2 left"));
        assert_eq!(of(0, 0, 0), None);
    }

    #[test]
    fn a_goal_failed_only_by_the_end_is_not_saved_as_failed_and_a_reason_is_words() {
        let goal = |key: &str, reason: Option<&str>, by_end| rf::Goal { key: key.into(), kind: rf::GoalKind::Primary, state: GoalState::Failed, reason: reason.map(str::to_string), by_end };
        let r = rf::Results { goals: vec![goal("VC_A", Some("VC_WHY"), false), goal("VC_B", None, true)], ..Default::default() };
        let d = debrief_of(&r, &|k: &str| format!("words of {k}"));
        let got: Vec<_> = d.objectives.iter().map(|o| (o.met, o.failed, o.reason.as_deref())).collect();
        assert_eq!(got, [(Some(false), true, Some("words of VC_WHY")), (Some(false), false, None)]);
    }

    #[test]
    fn the_players_team_comes_first_and_the_total_counts_every_man() {
        let mut r = results(false);
        let mut red = man(7, "Jung Sang-Yub", AiEnd::Player, 3, 20, 10);
        red.team = 1;
        r.men[0].was_player = false;
        r.men[0].ai_end = AiEnd::Squad;
        r.men.push(red);
        let mut green = man(9, "Seo Young-Lan", AiEnd::Squad, 1, 5, 2);
        green.team = 2;
        r.men.insert(1, green);
        // Record: blue p0, green p9, blue p2, blue p5, red p7 (the player)
        let st = State::load(r.clone(), Screen::Home);
        let slots: Vec<usize> = st.order.iter().map(|&k| st.results.as_ref().unwrap().men[k].slot).collect();
        assert_eq!(slots, [7, 0, 9, 2, 5], "red (his team) first, then the record's order");
        assert_eq!(sort_order(&r, None), st.order, "past the last sort column the same order comes back");
        assert_eq!(totals(&r)[0], r.men.iter().map(|m| m.kills).sum::<u32>(), "the total counts every man");
    }

    #[test]
    fn rows_follow_the_records_order_and_ai_rows_are_present() {
        let st = State::load(results(false), Screen::Home);
        let slots: Vec<usize> = st.order.iter().map(|&k| st.results.as_ref().unwrap().men[k].slot).collect();
        assert_eq!(slots, [0, 2, 5], "every man's row, AI-led ones too, in the record's order");
        assert_eq!(st.picked(), Some(0), "the first row is picked on show");
        // Sorting keeps the man picked; past the last column the record's order comes back
        let mut st = st;
        st.pick = 1;
        st.sort_by(Some((Column::Kills, false)));
        assert_eq!(st.order, [2, 1, 0]);
        assert_eq!(st.picked(), Some(1), "Yacoby stays picked");
        // From Kills, RT steps through the other three number columns
        for _ in 0..3 {
            act(&mut st, Action::RT);
        }
        assert_eq!(st.sort, Some((Column::Taken, true)));
        act(&mut st, Action::RT);
        assert_eq!((st.sort, st.order.clone()), (None, vec![0, 1, 2]), "past the last column: the record's order");
    }

    #[test]
    fn left_right_moves_the_card_and_up_from_the_foot_enters_the_table() {
        let mut st = State::load(results(false), Screen::Home);
        assert_eq!(act(&mut st, Action::Move(Dir::Right)), Out::Stay);
        assert_eq!(st.picked(), Some(1), "his banner follows the pick");
        act(&mut st, Action::Move(Dir::Left));
        assert_eq!(st.picked(), Some(0));
        act(&mut st, Action::Move(Dir::Left));
        assert_eq!(st.picked(), Some(0), "the first row stays picked");
        // Down past the last row: the action row, CONTINUE ringed; Up: back in the table on the same man
        for _ in 0..3 {
            act(&mut st, Action::Move(Dir::Down));
        }
        assert_eq!((st.zone, st.foot), (Zone::Foot, Some(FOOT_PRIMARY)));
        act(&mut st, Action::Move(Dir::Up));
        assert_eq!((st.zone, st.foot, st.picked()), (Zone::Table, None, Some(2)));
        // The buttons' own keys work from anywhere; the replay ones only when the run was recorded
        assert_eq!(act(&mut st, Action::Confirm), Out::Continue);
        assert_eq!(act(&mut st, Action::X), Out::Retry);
        assert_eq!(act(&mut st, Action::Back), Out::Selection);
        assert_eq!(act(&mut st, Action::Y), Out::Stay, "not recorded: VIEW REPLAY is off");
        let mut rec = State::load(Results { recording: Some("/r/a.rrd".into()), ..results(false) }, Screen::Home);
        assert_eq!(act(&mut rec, Action::Y), Out::ViewReplay);
        assert_eq!(act(&mut rec, Action::Auto), Out::Stay, "SAVE REPLAY waits for the squad recordings");
    }

    #[test]
    fn a_watch_mode_run_gets_the_same_page() {
        let (a, b) = (State::load(results(false), Screen::Home), State::load(results(true), Screen::Home));
        assert_eq!(a.order, b.order, "the same rows");
        let (ra, rb) = (a.results.unwrap(), b.results.unwrap());
        assert_eq!(totals(&ra), totals(&rb), "the same totals");
        assert!(rb.men.iter().all(|m| m.ai_end == AiEnd::Squad && !m.was_player), "watching, every man is the AI's");
        let la = lay::layout([1920.0, 1080.0], ra.men.len(), 0, ra.goals.len(), false, 0);
        let lb = lay::layout([1920.0, 1080.0], rb.men.len(), 0, rb.goals.len(), false, 0);
        assert_eq!(la, lb, "the same page");
    }

    #[test]
    fn total_hit_percent_is_the_truncated_mean_over_men_who_fired() {
        // 23 of 61 (37.7) and 15 of 48 (31.25): the mean 34.5 truncated; the man who never fired is left out
        assert_eq!(totals(&results(false)), [7, 34, 109, 0]);
        // One shot one hit, and one of ten: 55, where hits over shots would give 18
        let r = Results { men: vec![man(0, "A", AiEnd::Player, 0, 1, 1), man(1, "B", AiEnd::Squad, 0, 10, 1)], ..Results::default() };
        assert_eq!(totals(&r)[1], 55);
        // Nobody fired: 0, and nobody divides by zero
        let r = Results { men: vec![man(0, "A", AiEnd::Player, 0, 0, 0)], ..Results::default() };
        assert_eq!(totals(&r)[1], 0);
        assert_eq!(r.men[0].hit_percent(), 0);
    }

    #[test]
    fn a_dead_man_reads_kia_with_the_red_light() {
        let dead = Man { health: Health::Dead, ..Man::default() };
        assert_eq!((status_key(&dead), health_light(dead.health)), ("OPS_HEALTH_DEAD", "ss_health_r"));
        let tired = Man { health: Health::Whole, fatigued: true, ..Man::default() };
        assert_eq!((status_key(&tired), health_light(tired.health)), ("OPS_HEALTH_FATIGUED", "ss_health_g"));
        assert_eq!(health_light(Health::Wounded), "ss_health_y");
        assert_eq!(health_light(Health::Incapacitated), "ss_health_o");
    }

    #[test]
    fn a_hunts_mission_name_drops_its_first_word() {
        assert_eq!(mission_name("Generic Terrorist Hunt"), "Terrorist Hunt");
        assert_eq!(mission_name("M02 Cold Thunder"), "Cold Thunder");
        assert_eq!(mission_name("Alone"), "Alone");
        assert_eq!(clock(872), "0:14:32");
    }

    #[test]
    fn the_timeline_steps_with_the_shoulders_and_a_watches_from_the_event_when_recorded() {
        let extra = Extra {
            men: vec![ManExtra { first_contact: true, contact_s: Some(108.0), ..ManExtra::default() }, ManExtra::default(), ManExtra::default()],
            timeline: vec![rf::Event { t: 20.0, kind: EventKind::Kill, who: Some(0), what: "n4".into() }, rf::Event { t: 271.0, kind: EventKind::Wound, who: Some(2), what: "LeftLeg".into() }],
        };
        let r = Results { extra: Some(extra), recording: Some("/r/a.rrd".into()), ..results(false) };
        let mut st = State::load(r.clone(), Screen::Home);
        act(&mut st, Action::RB);
        act(&mut st, Action::RB);
        act(&mut st, Action::RB);
        assert_eq!(st.event, Some(1), "stops at the last event");
        assert_eq!(act(&mut st, Action::Confirm), Out::Watch(271.0));
        act(&mut st, Action::LB);
        assert_eq!(st.event, Some(0));
        let word = |k: &str| k.to_string();
        assert_eq!(event_line(&r, &r.extra.as_ref().unwrap().timeline[1], &word), "4:31  Yacoby wounded in the leg");
        assert_eq!(event_line(&r, &r.extra.as_ref().unwrap().timeline[0], &word), "0:20  Chavez killed a terrorist");
        // Not recorded: A is CONTINUE, the reason is said
        let mut off = State::load(Results { recording: None, ..r }, Screen::Home);
        act(&mut off, Action::RB);
        assert_eq!(act(&mut off, Action::Confirm), Out::Continue);
        assert_eq!(replay_reason(off.results.as_ref().unwrap()), Some(SQUAD_NOT_RECORDED));
    }

    #[test]
    fn the_flag_is_premultiplied_so_its_key_leaves_no_fringe() {
        let mut px = vec![255, 0, 132, 0, 200, 100, 50, 255, 200, 100, 50, 128];
        premultiplied(&mut px);
        assert_eq!(px, [0, 0, 0, 0, 200, 100, 50, 255, 100, 50, 25, 128]);
    }

    #[test]
    fn the_logo_turns_once_every_two_seconds_and_the_medal_line_is_for_a_first_win() {
        assert_eq!(logo_frame(0.0), 0);
        assert_eq!(logo_frame(1.0), 6);
        assert_eq!(logo_frame(2.0), 0);
        let mut r = results(false);
        assert_eq!(first_win_line(&r, "Elite"), None);
        r.medal = Some(rf::Medal { difficulty: "hard".into(), wins_before: 0, wins_after: 1 });
        assert_eq!(first_win_line(&r, "Elite").as_deref(), Some("First win at Elite on this level"));
        r.medal = Some(rf::Medal { difficulty: "hard".into(), wins_before: 1, wins_after: 2 });
        assert_eq!(first_win_line(&r, "Elite"), None);
    }

    fn campaign(won: bool, next: Option<&str>) -> Run {
        Run::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: "CL02.mis".into(), won, next: next.map(Into::into), last: won && next.is_none(), continued: false }
    }

    // CONTINUE goes where the game's goes for the way the run was started: a custom mission to MISSION, a course to
    // TRAINING, a won campaign mission to the next one's BRIEFING, the campaign's last mission won to the credits. A lost
    // campaign mission has none (the game's button is off), and A then does nothing
    #[test]
    fn continue_routes_by_where_the_run_came_from() {
        use super::super::ops_gear::Page;
        assert_eq!(onward(&Run::Custom), Some(Onward::To(Screen::Flow(Page::Mission))));
        assert_eq!(onward(&Run::Couch), Some(Onward::To(Screen::Flow(Page::Players))), "everyone is still in");
        assert_eq!(onward(&Run::Training { plan: false }), Some(Onward::To(Screen::Training)));
        assert_eq!(onward(&Run::Training { plan: true }), Some(Onward::To(Screen::Training)));
        assert_eq!(onward(&campaign(true, Some("CL03.mis"))), Some(Onward::NextMission { pack: "Alpha".into(), folder: "camp0000".into(), mission: "CL03.mis".into() }));
        assert_eq!(onward(&campaign(true, None)), Some(Onward::Credits), "the campaign's last mission won");
        assert_eq!(onward(&campaign(false, None)), None, "a lost campaign mission");
        let mut st = State::load(Results { outcome: rf::Outcome::Failed, ..results(false) }, Screen::Home);
        st.run = campaign(false, None);
        assert_eq!(act(&mut st, Action::Confirm), Out::Stay, "no CONTINUE: A does nothing");
        // The run: a course, a campaign mission (its campaign, mission and next mission all the results' own), a practice
        // (the results' campaign without a mission), a replay; anything else a custom mission
        let won = Results { outcome: rf::Outcome::Complete, campaign: Some(rf::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: Some("CL02.mis".into()), next_mission: Some("CL03.mis".into()), last: false, continued: false }), ..results(false) };
        assert_eq!(run_of(Some("campaign:play:Alpha:camp0000:CL02.mis"), false, None, &won), campaign(true, Some("CL03.mis")));
        assert_eq!(run_of(Some("campaign:watch:Alpha:camp0000:CL02.mis"), false, None, &won), campaign(true, Some("CL03.mis")));
        let practice = Results { campaign: won.campaign.clone().map(|c| rf::Campaign { mission: None, next_mission: None, ..c }), ..won.clone() };
        assert_eq!(run_of(Some("campaign:practice:Alpha:camp0000:CL02.mis"), false, None, &practice), Run::Practice);
        assert_eq!(run_of(None, true, None, &won), Run::Replay);
        assert_eq!(run_of(None, false, Some(true), &won), Run::Training { plan: true });
        assert_eq!(run_of(None, false, None, &Results { campaign: None, ..won.clone() }), Run::Custom);
        // A campaign start whose results name no campaign is no campaign mission to go on from
        assert_eq!(run_of(Some("campaign:play:Alpha:camp0000:CL02.mis"), false, None, &Results { campaign: None, ..won }), Run::Practice);
    }

    // A practice is no campaign mission, custom mission or course: CONTINUE is off after it, as the game's is. RETRY
    // offers RETRY PLAN (the practice planned anew); RETRY ACTION is off
    #[test]
    fn practice_runs_have_no_continue() {
        assert_eq!(onward(&Run::Practice), None);
        let mut st = State::load(results(false), Screen::Home);
        st.run = Run::Practice;
        assert_eq!(act(&mut st, Action::Confirm), Out::Stay, "A does nothing");
        assert_eq!(picks(Window::Retry, &Run::Practice), [(Pick::RetryAction, false), (Pick::RetryPlan, true), (Pick::Cancel, true)]);
        // A course played from its own plan has no RETRY at all, as the game's is off for a .pln mission
        assert!(!retry_on(&Run::Training { plan: true }));
        assert_eq!(act(&mut State { run: Run::Training { plan: true }, ..State::load(results(false), Screen::Home) }, Action::X), Out::Stay);
        assert!(retry_on(&Run::Custom) && retry_on(&Run::Practice));
    }

    // A won campaign mission whose next mission could not be looked up is not the campaign's end: CONTINUE is off with
    // its reason, never the credits
    #[test]
    fn a_failed_lookup_is_not_the_campaigns_end() {
        let lost_lookup = Run::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: "CL02.mis".into(), won: true, next: None, last: false, continued: false };
        assert_eq!(onward(&lost_lookup), None);
        assert_eq!(continue_off_reason(&lost_lookup), NEXT_NOT_FOUND);
        let won = Results { outcome: rf::Outcome::Complete, campaign: Some(rf::Campaign { pack: "Alpha".into(), folder: "camp0000".into(), mission: Some("CL02.mis".into()), next_mission: None, last: false, continued: false }), ..results(false) };
        assert_eq!(run_of(Some("campaign:play:Alpha:camp0000:CL02.mis"), false, None, &won), lost_lookup);
    }

    // The launcher's CONTINUE saves a campaign mission only from the results' own campaign (its pack, folder, mission
    // and next mission, never the launch's), only for a won mission whose next one rr's own CONTINUE did not save
    #[test]
    fn a_won_campaign_run_left_by_main_menu_is_continued_here() {
        let mut r = results(false);
        r.outcome = rf::Outcome::Complete;
        r.campaign = Some(rf::Campaign { pack: "Alpha".into(), folder: "camp0001".into(), mission: Some("CL05.mis".into()), next_mission: Some("CL06.mis".into()), last: false, continued: false });
        // Launched as CL02 of another campaign: the results' own campaign counts
        let run = run_of(Some("campaign:play:Alpha:camp0000:CL02.mis"), false, None, &r);
        assert_eq!(run, Run::Campaign { pack: "Alpha".into(), folder: "camp0001".into(), mission: "CL05.mis".into(), won: true, next: Some("CL06.mis".into()), last: false, continued: false });
        assert!(launcher_saves(&run));
        r.campaign.as_mut().unwrap().continued = true;
        assert!(!launcher_saves(&run_of(None, false, None, &r)), "rr's CONTINUE saved it");
        r.campaign.as_mut().unwrap().continued = false;
        r.outcome = rf::Outcome::Failed;
        assert!(!launcher_saves(&run_of(None, false, None, &r)), "not won");
        // A practice: the campaign without a mission
        r.campaign.as_mut().unwrap().mission = None;
        assert_eq!(run_of(Some("campaign:play:Alpha:camp0000:CL02.mis"), false, None, &r), Run::Practice);
        let mut w = results(false);
        w.men[0].face = Some("chavezf_el".into());
        w.men[0].wounds = 2;
        w.goals = vec![rf::Goal { key: "VC_A".into(), kind: rf::GoalKind::Primary, state: GoalState::Met, reason: None, by_end: false }];
        let d = debrief_of(&w, &|k: &str| format!("<{k}>"));
        assert_eq!(d.outcome, crate::shell::debrief::Outcome::Success);
        assert_eq!((d.team[0].name.as_str(), d.team[0].wounds, d.team[0].face.as_deref()), ("Domingo Chavez", 2, Some("chavezf_el")));
        assert_eq!(d.objectives, [crate::shell::debrief::Objective::new("<VC_A>", Some(true))]);
        assert_eq!(d.elapsed, "0:14:32");
    }

    // A click on another man's row lets go of a timeline event stepped to, as the pad's moves do
    #[test]
    fn a_click_on_another_man_disarms_the_event() {
        let mut r = results(false);
        r.extra = Some(Extra { men: vec![ManExtra::default(); 3], timeline: vec![rf::Event { t: 5.0, kind: EventKind::Kill, who: Some(0), what: "n1".into() }] });
        let mut st = State::load(r, Screen::Home);
        act(&mut st, Action::RB);
        assert_eq!(st.event, Some(0));
        st.click_row(2);
        assert_eq!((st.pick, st.event), (2, None));
        assert_eq!(act(&mut st, Action::Confirm), Out::Continue);
    }

    // The pad reaches Columns (Up from the first row) and opens it with A; moving the operative lets go of a timeline
    // event stepped to, so A on the table is CONTINUE again; coincident marks share one hit, which steps through them
    #[test]
    fn pad_reaches_columns_and_moving_disarms_the_event() {
        let mut r = results(false);
        r.extra = Some(Extra { men: vec![ManExtra::default(); 3], timeline: vec![rf::Event { t: 5.0, kind: EventKind::Kill, who: Some(0), what: "n1".into() }] });
        r.recording = Some("/r/a.rrd".into());
        let mut st = State::load(r, Screen::Home);
        act(&mut st, Action::Move(Dir::Up));
        assert_eq!(st.zone, Zone::Columns, "Up from the first row: Columns");
        assert_eq!(act(&mut st, Action::Confirm), Out::Stay);
        assert!(st.columns_open, "A opens it");
        st.columns_open = false;
        act(&mut st, Action::Move(Dir::Down));
        assert_eq!(st.zone, Zone::Table);
        act(&mut st, Action::RB);
        assert_eq!(st.event, Some(0));
        act(&mut st, Action::Move(Dir::Down));
        assert_eq!(st.event, None, "moving the pick lets the event go");
        assert_eq!(act(&mut st, Action::Confirm), Out::Continue);
        // Marks at one place: one group; a click steps through it
        assert_eq!(mark_groups(&[10.0, 10.0, 30.0, 10.4], 12.0), vec![vec![0, 1, 3], vec![2]]);
        assert_eq!(next_in_group(&[0, 1, 3], None), 0);
        assert_eq!(next_in_group(&[0, 1, 3], Some(1)), 3);
        assert_eq!(next_in_group(&[0, 1, 3], Some(3)), 0);
    }

    // What the page says and offers while things are not in this build: Columns names the OPTIONS row that turns the
    // extra stats on (never rr's console), and SAVE REPLAY is off with its reason
    #[test]
    fn unavailable_actions_say_why() {
        assert!(COLUMNS_OFF.contains("OPTIONS") && COLUMNS_OFF.contains("Extra results stats"), "{COLUMNS_OFF}");
        assert!(!COLUMNS_OFF.contains("console") && !COLUMNS_OFF.contains("results_stats"), "{COLUMNS_OFF}");
        let mut rec = State::load(Results { recording: Some("/r/a.rrd".into()), ..results(false) }, Screen::Home);
        assert_eq!(act(&mut rec, Action::Auto), Out::Stay, "SAVE REPLAY is off");
        assert!(!SAVE_REPLAY_OFF.is_empty());
    }
}
