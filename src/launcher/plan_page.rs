//! The PLAN tab's page as state: the level read for it, the plan and its edits (`plan_state`), the
//! map's view, the side column's and board's controls, and what a command does. No drawing
//! (`plan_draw`) and no devices (`plan_input`).

use super::launch_plan::Current;
use std::sync::mpsc::{channel, Receiver};

use super::ops_layout::R;
use super::plan_layout::Layout;
use super::plan_state::{Change, Editor, SetFor, Step, HOLD_SECONDS, QUIET_SECONDS, TEAMS};
use crate::plan::holds::{MOST_MEET, MOST_SECONDS};
use super::plan_view::{self, View};
use super::plan_worker::{PlanWorker, Request, State};
use crate::plan::holds::Way;
use crate::plan::orders::{PlanDoc, PlanPoint, Trigger};
use crate::plan::steps::{RoeMode, RoeSpeed};
use crate::plan::write::Action;
use crate::shell::plan_map::{PlanMap, ReconMarker};
use crate::shell::plan_map_ui::PlanParts;
use crate::shell::plan_orders;

pub type V3 = [f32; 3];
pub type P = [f32; 2];

pub const TEAM_NAMES: [&str; TEAMS] = ["Blue", "Red", "Green", "Gold"];
/// The order of the mode and speed buttons, as the game's planning screen has them
pub const MODES: [RoeMode; 4] = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort];
pub const SPEEDS: [RoeSpeed; 3] = [RoeSpeed::Blitz, RoeSpeed::Normal, RoeSpeed::Cautious];
/// How near a doorway's middle a grenade's aim is the door's order
pub(super) const DOOR_AIM: f32 = 100.0;
/// The legend's signs
pub const LEGEND_COUNT: usize = 29;
/// The route played: seconds a point
pub const PLAY_STEP: f32 = 1.0;

/// The page's words that the game's string table gives
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub modes: [String; 4],
    pub speeds: [String; 3],
    pub codes: [String; 4],
    /// The actions by their number: 1 flashbang .. 6 defend, then the mission's
    pub actions: Vec<String>,
    /// The legend's titles and texts
    pub legend: Vec<(String, String)>,
}

impl Words {
    pub fn from(strings: &std::collections::HashMap<String, String>) -> Words {
        let word = |key: String, own: &str| strings.get(&key).cloned().filter(|w| !w.is_empty()).unwrap_or_else(|| own.to_string());
        let modes = ["ASSAULT", "INFILTRATE", "RECON", "ESCORT"];
        let speeds = ["BLITZ", "NORMAL", "CAUTIOUS"];
        let codes = ["ALPHA", "BRAVO", "CHARLIE", "DELTA"];
        let actions = ["", "FLASHBANG", "FRAG", "BREACH DOOR", "SNIPE", "COVER", "DEFEND", "SECURITY", "FILES", "CAMERA", "EXPLOSIVES", "PLANT BUG", "DISARM BOMB", "DISARM GUN"];
        Words {
            modes: std::array::from_fn(|i| word(format!("PMPW_MODE_{}", i + 1), modes[i])),
            speeds: std::array::from_fn(|i| word(format!("PMPW_SPEED_{}", i + 1), speeds[i])),
            codes: std::array::from_fn(|i| word(format!("PMPW_GOCODE_{}", i + 1), codes[i])),
            actions: actions.iter().enumerate().map(|(i, own)| word(format!("PMPW_ACTION_{i}"), own)).collect(),
            legend: (1..=LEGEND_COUNT).map(|n| (word(format!("PMPW_LEGEND_TITLE_{n}"), ""), word(format!("PMPW_LEGEND_DESC_{n}"), ""))).collect(),
        }
    }
}

/// A man of a team as the board and the TEAM page show him
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Man {
    pub team: usize,
    pub surname: String,
    pub specialty: String,
    pub headshot: String,
    /// The first gun's picture
    pub picture: String,
    /// The guns' names and how many magazines of each
    pub guns: Vec<(String, u32)>,
    /// The items' names and counts
    pub items: Vec<(String, u32)>,
    pub uniform: String,
    /// Flashbangs, frags, breaching charges, sniper rifles
    pub carried: [u32; 4],
}

/// The side column's pages
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Point,
    Team,
    Recon,
    Checks,
    Plan,
}

impl Side {
    pub const ALL: [Side; 5] = [Side::Point, Side::Team, Side::Recon, Side::Checks, Side::Plan];

    pub fn word(self) -> &'static str {
        match self {
            Side::Point => "POINT",
            Side::Team => "TEAM",
            Side::Recon => "RECON",
            Side::Checks => "CHECKS",
            Side::Plan => "PLAN",
        }
    }
}

/// What a control, a key or a button does on the page
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// The flat map and the 3D view
    ViewFlat,
    ViewSolid,
    /// Look from the chosen point
    Look,
    /// The view menu's rows
    AllRoutes,
    Fit,
    Straighten,
    Side(Side),
    Team(usize),
    Eye(usize),
    /// The man's place on the TEAM page: GEAR opens on him
    Man(usize),
    First,
    Back,
    Play,
    Next,
    Last,
    Mode(usize),
    Speed(usize),
    SetFor(i32),
    Act(u8),
    Code(u8),
    /// WAIT FOR: a meeting point (0), a time (1) or quiet (2)
    Hold(u8),
    /// The number or the seconds of what is waited for, one down or up
    HoldBy(i32),
    Floor(usize),
    /// A group of RECON (hostages, terrorists, landmarks, vehicles) shown or hidden
    Group(usize),
    Sign(usize, usize),
    Legend,
    LegendSign(usize),
    OpenGamePlanning,
    SaveAs,
    /// The plan being worked on, written to its own file
    Update,
    /// The name field's Save
    Save,
    ReplaceSaved,
    OpenList,
    /// A row of the saved plans' list
    OpenRow(usize),
    /// The saved plan of that row, to be deleted
    DeleteSaved(usize),
    /// The plan of another difficulty, by its place among those offered
    UseHere(usize),
    CloseDialog,
    /// A row of the checks
    Item(usize),
    /// A row of the orders that lost their point
    LostAt(usize),
    /// A row that is only told
    Nothing,
    /// The point menu
    Orders,
    Aim,
    /// MORE: the orders with no button of their own
    More,
    Way(Way),
    Search,
    Delete,
    DeleteFrom,
    Centre,
    Agree,
    Cancel,
}

/// How a control is drawn
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// A tab of the side column
    Tab,
    Button,
    /// A board key: first, back, play, next, last
    Key,
    Eye,
    /// A row of a list
    Row,
    Arrow,
    /// The name being typed
    Field,
    /// A problem of the checks, two lines
    Check,
    /// Two lines that are only told
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub r: R,
    pub cmd: Cmd,
    pub look: Look,
    pub words: String,
    /// What stands at its right end: a count, a floor
    pub right: String,
    pub lit: bool,
    pub enabled: bool,
}

/// The level's read, taken when it comes
pub struct Loading {
    parts: Receiver<PlanParts>,
}

impl Loading {
    /// Read on a thread of its own
    pub fn start(read: impl FnOnce() -> PlanParts + Send + 'static) -> Loading {
        let (tell, parts) = channel();
        let _ = std::thread::Builder::new().name("plan-level".to_string()).spawn(move || {
            let _ = tell.send(read());
        });
        Loading { parts }
    }
}

/// Where the level is: being read, read, or not readable
pub enum Level {
    Loading(Loading),
    Ready(Box<PlanMap>),
    Unreadable,
}

/// What waits for the player's word
#[derive(Clone, Debug)]
pub(super) enum Asked {
    Cmd(Cmd),
    Change(Change),
    /// A plan, and the page's plan file it is of
    Plan(Box<PlanDoc>, usize),
}

/// The side column's scrolled list: the place of its first control among the side's, the rows it shows and the
/// rows there are
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    pub first: usize,
    pub room: usize,
    pub total: usize,
}

/// A saved plan as the list shows it
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub name: String,
    pub when: String,
    pub path: std::path::PathBuf,
}

/// What the PLAN side page asks in place of its rows
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// The name being typed, the caret's place in it in letters, and whether all of it is selected
    SaveAs { name: String, caret: usize, all: bool },
    Replace { name: String },
    Open { rows: Vec<Saved> },
}

/// A point or an aim being moved
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    pub k: usize,
    pub aim: bool,
    /// The grenade's action number, where the aim taken up is a throw's: it goes with the carry
    pub kind: Option<u8>,
}

/// The least and greatest (x, z) of a level's floors; none without a floor
fn level_box(scene: &crate::shell::plan_map::Scene) -> Option<(P, P)> {
    let mut corners = scene.rooms.iter().flat_map(|r| &r.floors).flat_map(|f| &f.tris).flatten().map(|p| [p[0], p[2]]).peekable();
    corners.peek()?;
    Some(plan_view::bounds(corners))
}

pub struct PlanPage {
    /// The mission, difficulty and plan file the page is of
    pub key: String,
    /// The mission and difficulty the plan is of
    pub of: (String, crate::mission::Difficulty),
    /// The plan as it was last put in the draft
    pub kept: PlanDoc,
    /// The saved plans worked on here, `Editor::of` the one now; none: the plan is no saved plan of the player's
    pub(super) files: Vec<Option<Current>>,
    /// The one last put in the draft
    pub(super) kept_file: Option<Current>,
    /// The floor to show once the level is read, when the player was on the page before
    pub keep_floor: Option<usize>,
    pub ed: Editor,
    pub level: Level,
    pub worker: Option<PlanWorker>,
    pub view: Option<View>,
    pub side: Side,
    /// The side column's control the pad or keys are on; none: they are on the map
    pub focus: Option<usize>,
    /// The pad's and the keys' cursor, and the mouse
    pub cursor: P,
    pub mouse: Option<P>,
    pub carry: Option<Carry>,
    /// A stroke being drawn, in the level's plane
    pub stroke: Option<Vec<V3>>,
    /// The point menu: where, and its chosen row
    pub menu: Option<(P, usize)>,
    pub dialog: Option<Dialog>,
    pub facts: super::plan_side::Facts,
    pub answers: super::plan_checks::Answers,
    /// The menu shown is MORE's list
    pub more: bool,
    /// The menu shown is the 3D view's, opened on empty floor
    pub view_menu: bool,
    /// Whether the lost orders are listed
    pub lost_shown: bool,
    /// Whether the checks have every answer
    pub(super) quiet: bool,
    /// Whether the check that needs the level's ways cannot run
    pub(super) check_failed: bool,
    /// The plan list's count of changes the plan was last read at
    pub(super) read_at: u64,
    /// The other difficulties this mission has a draft for, with the game's names for them
    pub others: Vec<(crate::mission::Difficulty, String)>,
    /// The first row shown of the side column's list, and where that list stands among its controls
    pub scroll: usize,
    pub(super) span: std::cell::Cell<Span>,
    /// Where the caret can stand in the name field, in page pixels across, as it was last drawn
    pub(super) name_edges: std::cell::RefCell<Vec<f32>>,
    pub help: bool,
    /// The question before the first edit of a plan with lines the page cannot hold is up
    pub asking: bool,
    pub message: Option<String>,
    /// What the orders file said was wrong
    pub problem: Option<String>,
    pub shown_team: [bool; TEAMS],
    pub shown_group: [bool; 4],
    pub sign: Option<(usize, usize)>,
    pub legend: Option<usize>,
    /// The route playing: the time to the next point
    pub playing: Option<f32>,
    pub men: Vec<Man>,
    pub team_size: usize,
    pub words: Words,
    /// Drags and held buttons (`plan_input`)
    pub(super) held: super::plan_input::Held,
    /// The change waiting for a team's word
    pub(super) asked_change: Option<Asked>,
    /// The 3D view (`plan_3d`)
    pub solid: super::plan_3d::Solid,
}

impl PlanPage {
    pub fn new(key: String, doc: PlanDoc, level: Level, words: Words) -> PlanPage {
        PlanPage {
            key, of: (String::new(), crate::mission::Difficulty::Medium), kept: doc.clone(), files: vec![None], kept_file: None, keep_floor: None, ed: Editor::new(doc), level, worker: None, view: None, side: Side::Point, focus: None, cursor: [0.0; 2], mouse: None,
            carry: None, stroke: None, menu: None, dialog: None, facts: Default::default(), answers: Default::default(), more: false, view_menu: false, lost_shown: false, quiet: false, check_failed: false, read_at: 0, others: Vec::new(), scroll: 0, span: Default::default(), name_edges: Default::default(), help: false, asking: false, message: None, problem: None, shown_team: [true; TEAMS],
            shown_group: [true; 4], sign: None, legend: None, playing: None, men: Vec::new(), team_size: crate::plan::TEAM_SIZE, words,
            held: Default::default(), asked_change: None, solid: Default::default(),
        }
    }

    pub fn map(&self) -> Option<&PlanMap> {
        match &self.level {
            Level::Ready(m) => Some(m),
            _ => None,
        }
    }

    /// The floors' heights, as the level lists them
    pub fn heights(&self) -> Vec<f32> {
        self.map().map_or_else(Vec::new, |m| m.scene.levels.iter().map(|l| l.height).collect())
    }

    /// The floor a spot is on
    pub fn floor_of(&self, at: V3) -> Option<usize> {
        self.map().and_then(|m| m.level_of(at))
    }

    /// A floor's number: 1 is the lowest
    pub fn floor_number(&self, floor: usize) -> usize {
        let heights = self.heights();
        heights.get(floor).map_or(floor + 1, |h| 1 + heights.iter().filter(|o| *o < h).count())
    }

    /// Whether a spot is in one of the mission's start zones (every spot when it has none)
    pub fn in_start_zone(map: Option<&PlanMap>, at: V3) -> bool {
        map.is_none_or(|m| {
            m.scene.insertions.is_empty() || m.scene.insertions.iter().any(|z| at[0] >= z.min[0] && at[0] <= z.max[0] && at[2] >= z.min[1] && at[2] <= z.max[1])
        })
    }

    /// The ground at a spot of the plane on one floor
    pub(super) fn floor_on(&self, floor: usize, at: P) -> Option<V3> {
        self.map()?.scene.floor_hit(floor, [at[0], 1.0e6, at[1]], [0.0, -1.0, 0.0], |p| p)
    }

    /// The ground at a spot of the plane: the floor shown's, else that of the listed floor nearest
    /// to it in height that has ground there
    pub fn floor_at(&self, at: P) -> Option<V3> {
        self.floor_on(self.ed.floor, at).or_else(|| {
            let levels = &self.map()?.scene.levels;
            let shown = levels.get(self.ed.floor)?.height;
            let off = |k: usize| (levels[k].height - shown).abs();
            let mut near: Vec<usize> = (0..levels.len()).collect();
            near.sort_by(|&a, &b| off(a).total_cmp(&off(b)));
            near.into_iter().find_map(|k| self.floor_on(k, at))
        })
    }

    /// Make a change to the plan, asking the worker for what it needs
    pub fn change(&mut self, change: Change) {
        if !matches!(self.level, Level::Ready(_)) || self.worker.as_ref().is_none_or(|w| w.state() == State::Failed) {
            return;
        }
        // A point put on ground the floor shown lacks: the list follows it
        self.ed.follow = match change {
            Change::Add { at } | Change::Insert { at, .. } | Change::Move { at, .. } if self.floor_on(self.ed.floor, [at[0], at[2]]).is_none() => self.floor_of(at),
            _ => None,
        };
        let map = match &self.level {
            Level::Ready(m) => Some(&**m),
            _ => None,
        };
        let zone = |p: V3| PlanPage::in_start_zone(map, p);
        let step = self.ed.change(change.clone(), &zone, TEAM_NAMES[self.ed.team]);
        if step == Step::Confirm {
            self.asked_change = Some(Asked::Change(change));
        }
        self.take(step);
    }

    pub(super) fn take(&mut self, step: Step) {
        match step {
            Step::Done => self.message = None,
            Step::Ask(r) => self.ask(r),
            Step::Said(words) => self.message = Some(words),
            Step::Confirm => self.asking = true,
            Step::Nothing => {}
        }
    }

    pub(super) fn ask(&mut self, r: Request) {
        if let Some(w) = &mut self.worker {
            w.ask(r);
        }
    }

    /// Take the level when it has been read, and the worker's answers
    pub fn poll(&mut self) {
        if let Level::Loading(l) = &self.level {
            use std::sync::mpsc::TryRecvError;
            match l.parts.try_recv() {
                Ok(parts) => self.level_read(parts),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.level = Level::Unreadable,
            }
        }
        let answers = self.worker.as_mut().map(PlanWorker::poll).unwrap_or_default();
        for a in answers {
            self.answers.take(&a);
            if self.previewed(&a) {
                continue;
            }
            let map = match &self.level {
                Level::Ready(m) => Some(&**m),
                _ => None,
            };
            let zone = |p: V3| PlanPage::in_start_zone(map, p);
            let step = self.ed.answer(&a, &zone, TEAM_NAMES[self.ed.team]);
            self.take(step);
        }
        self.ask_checks();
    }

    fn level_read(&mut self, parts: PlanParts) {
        if parts.level.is_none() {
            self.level = Level::Unreadable;
            // What still works without a map is on this side page
            self.side = Side::Plan;
            return;
        }
        // The doors only the mission locks, for the worker's level
        let locked = super::plan_worker::mission_locks(&parts.layout);
        self.facts.mission(&parts.layout, &parts.conditions);
        let map = parts.into_map();
        self.facts.signs = super::plan_checks::goal_signs(&map.recon_groups, &|p| map.room_of(p));
        if let Some(path) = &map.map_path {
            let starts = crate::shell::plan_route::router_starts(&self.ed.doc.base, Some(&map.scene));
            self.worker = Some(PlanWorker::open_locked(path.clone(), starts, locked));
        }
        self.level = Level::Ready(Box::new(map));
        self.show_chosen_floor();
        if let Some(floor) = self.keep_floor.take() {
            self.ed.floor = floor;
        }
    }

    /// The floor of the chosen point, else of the first start zone
    pub fn show_chosen_floor(&mut self) {
        let floor = self.ed.chosen_point().and_then(|p| self.floor_of(p.at))
            .or_else(|| self.map().and_then(|m| m.scene.first_insertion.as_ref().and_then(|z| z.level)));
        if let Some(f) = floor {
            self.ed.floor = f;
        }
    }

    /// The view over the map box: made on the first call (the chosen point and its neighbours), and
    /// kept to the box as the window changes
    pub fn view_over(&mut self, l: &Layout) -> Option<View> {
        let Level::Ready(map) = &self.level else { return None };
        match &mut self.view {
            Some(v) => {
                (v.rect, v.u) = (l.map, l.u);
                if v.level.is_none() {
                    v.level = level_box(&map.scene);
                }
            }
            None => {
                let mut v = View::new(l.map, l.u, [0.0; 2], map.camera.yaw);
                v.level = level_box(&map.scene);
                let placed = self.ed.placed(self.ed.team);
                let plane = |p: &PlanPoint| [p.at[0], p.at[2]];
                match self.ed.chosen() {
                    Some(k) => {
                        let near: Vec<P> = [k.checked_sub(1), Some(k + 1)].into_iter().flatten().filter_map(|i| placed.get(i)).map(|p| plane(p)).collect();
                        v.first(plane(placed[k]), &near);
                    }
                    None => {
                        let zone = map.scene.first_insertion.as_ref().map_or([0.0; 2], |z| z.centre());
                        v.first(zone, &[]);
                    }
                }
                self.cursor = self.ed.chosen_point().map_or_else(|| [l.map.x + l.map.w / 2.0, l.map.y + l.map.h / 2.0], |p| v.to_screen([p.at[0], p.at[2]]));
                self.view = Some(v);
            }
        }
        self.view
    }

    /// Show a team on the map: its chosen point, or with none the start zone
    pub(super) fn show_team(&mut self, t: usize) {
        self.ed.choose_team(t);
        self.show_chosen_floor();
        if let Some(k) = self.ed.chosen() {
            self.choose(k);
        } else if let Some(zone) = self.map().and_then(|m| m.scene.first_insertion.as_ref().map(|z| z.centre())) {
            // An empty route starts in the start zone: the map shows it
            if let Some(v) = &mut self.view {
                v.centre = zone;
            }
        }
    }

    /// Centre the map on a spot and show its floor
    pub fn go_to(&mut self, at: V3) {
        if let Some(f) = self.floor_of(at) {
            self.ed.floor = f;
        }
        if let Some(v) = &mut self.view {
            v.centre = [at[0], at[2]];
            self.cursor = v.to_screen([at[0], at[2]]);
        }
    }

    /// Fit the chosen team's route on the map
    pub fn fit(&mut self) {
        self.zoom_is_his();
        let route: Vec<P> = self.ed.chain(self.ed.team).iter().map(|p| [p.at[0], p.at[2]]).collect();
        if let Some(v) = &mut self.view {
            v.fit(&route, super::plan_view::KEEP * v.u);
        }
    }

    /// Choose a point and bring it into view
    pub fn choose(&mut self, k: usize) {
        self.ed.choose(k);
        let Some(at) = self.ed.chosen_point().map(|p| p.at) else { return };
        if let Some(f) = self.floor_of(at) {
            self.ed.floor = f;
        }
        if let Some(v) = &mut self.view {
            let s = v.to_screen([at[0], at[2]]);
            let inside = v.rect.grown(-super::plan_view::KEEP * v.u);
            if !inside.contains(&R::new(s[0], s[1], 0.0, 0.0)) {
                v.centre = [at[0], at[2]];
            }
            self.cursor = v.to_screen([at[0], at[2]]);
        }
    }

    /// One frame of the route playing
    pub fn play_step(&mut self, dt: f32) {
        let Some(left) = self.playing else { return };
        // The 3D view and LOOK walk the route; the flat map goes a point at a time
        if self.solid.want {
            return self.walk_step(dt);
        }
        let left = left - dt;
        if left > 0.0 {
            self.playing = Some(left);
            return;
        }
        let at = self.ed.chosen().unwrap_or(0);
        let count = self.ed.placed(self.ed.team).len();
        if at + 1 < count {
            self.choose(at + 1);
        }
        self.playing = (at + 2 < count).then_some(PLAY_STEP);
    }

    /// Which action numbers the chosen point offers, the mission's own first: as the game's planning
    /// offers them, but Snipe, Cover and Defend at every point (a post with no wait ends after a time)
    pub fn actions(&self) -> Vec<(u8, bool)> {
        let Some(p) = self.ed.plain() else { return (1..=6).map(|k| (k, false)).collect() };
        // A grenade can be thrown at a spot from any point
        let Some(map) = self.map() else { return (1..=6).map(|k| (k, k != 3)).collect() };
        let room = map.room_of(p.at);
        let mine = plan_orders::mission_actions(&map.objects, p.at).into_iter().filter(|a| a.1);
        let fixed = (1..=6).map(|k| (k, k <= 2 || k >= 4 || plan_orders::offered(k, &p, room, &map.doorways) || plan_orders::action_type(&p.action) == k));
        mine.chain(fixed).collect()
    }

    /// Whether a door order of grenade action `kind` can be given at the chosen point
    fn door_near(&self, kind: u8) -> bool {
        let (Some(map), Some(p)) = (self.map(), self.ed.plain()) else { return false };
        plan_orders::offered(kind, &p, map.room_of(p.at), &map.doorways)
    }

    /// The action number the chosen point has
    pub fn action_of_chosen(&self) -> u8 {
        if let Some((kind, _)) = self.ed.spot_throw() {
            return kind;
        }
        // A way to take a door is MORE's, not an action button's
        if self.ed.way().is_some() || self.ed.searches() {
            return 0;
        }
        let Some(p) = self.ed.plain() else { return 0 };
        match &p.action {
            Action::Object(name, 0) => self.map().and_then(|m| m.objects.iter().find(|o| o.1 == *name)).map_or(0, |o| if o.0 >= 1 { o.0 + 6 } else { 0 }),
            Action::Object(_, pressed) => *pressed,
            a => plan_orders::action_type(a),
        }
    }

    /// One sentence of what the chosen team does at the chosen point
    pub fn sentence(&self) -> String {
        let Some(p) = self.ed.plain() else { return String::new() };
        let team = TEAM_NAMES[self.ed.team];
        let title = |w: &str| {
            let mut c = w.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
        };
        let speed = title(&self.words.speeds[SPEEDS.iter().position(|s| *s == p.speed).unwrap_or(1)]);
        let post = matches!(p.action, Action::Snipe | Action::Cover | Action::Defend);
        let waits = match self.ed.held() {
            Some(Trigger::Meet(n)) => Some(format!("for meeting point {n}")),
            Some(Trigger::Seconds(s)) => Some(format!("for {s} s")),
            Some(Trigger::Clear { seconds }) => Some(format!("until it is quiet for {seconds} s")),
            _ => u8::try_from(p.code).ok().and_then(|c| self.words.codes.get(c as usize)).map(|w| format!("for {}", title(w))),
        };
        if self.ed.searches() {
            let until = match self.ed.held() {
                Some(Trigger::Meet(n)) => format!(" until meeting point {n}"),
                Some(Trigger::Seconds(s)) => format!(" for {s} s"),
                Some(Trigger::Clear { seconds }) => format!(" until it is quiet for {seconds} s"),
                _ => u8::try_from(p.code).ok().and_then(|c| self.words.codes.get(c as usize)).map_or_else(String::new, |w| format!(" until {}", title(w))),
            };
            return format!("{team} searches from here{until}, then goes on at {speed}.");
        }
        if let Some((way, _)) = self.ed.way() {
            let goes = match way {
                Way::Open => "opens the door and goes in",
                Way::Breach => "breaches the door and goes in",
                Way::Flash => "goes in behind a flashbang thrown through the door",
            };
            return match waits {
                Some(w) => format!("{team} waits here {w}, then {goes}."),
                None => format!("{team} {goes}."),
            };
        }
        if let Some((kind, _)) = self.ed.spot_throw() {
            let grenade = if kind == 1 { "flashbang" } else { "frag grenade" };
            return match waits {
                Some(w) => format!("{team} waits here {w}, then one man throws a {grenade} at the spot."),
                None => format!("One man of {team} throws a {grenade} at the spot, then {team} goes on at {speed}."),
            };
        }
        if let Some(t) = self.ed.held() {
            let what = match t {
                Trigger::Meet(n) if post => format!("until meeting point {n}"),
                Trigger::Meet(n) => format!("for meeting point {n}"),
                Trigger::Seconds(s) => format!("for {s} s"),
                Trigger::Clear { seconds } => format!("until it is quiet for {seconds} s"),
                _ => String::new(),
            };
            return if post { format!("{team} holds here {what}.") } else { format!("{team} waits here {what}, then goes in at {speed}.") };
        }
        let Some(code) = u8::try_from(p.code).ok().and_then(|c| self.words.codes.get(c as usize)).map(|w| title(w)) else {
            return format!("{team} goes on at {speed}.");
        };
        match p.action {
            Action::Snipe | Action::Cover | Action::Defend => format!("{team} holds here until {code}."),
            _ => format!("{team} waits here for {code}, then goes in at {speed}."),
        }
    }

    /// The signs of a RECON group: 0 hostages, 1 terrorists, 2 landmarks, 3 vehicles
    pub fn signs(&self, group: usize) -> Vec<&ReconMarker> {
        let Some(map) = self.map() else { return Vec::new() };
        map.recon_groups[group.min(2)].iter().filter(|m| group < 2 || m.vehicle == (group == 3)).collect()
    }

    /// The men of a team, in their places
    pub fn team_men(&self, team: usize) -> Vec<&Man> {
        self.men.iter().filter(|m| m.team == team).collect()
    }

    /// Do what a control or key asks. `Man` and `OpenGamePlanning` are the launcher's (`plan_input`)
    pub fn command(&mut self, cmd: Cmd) {
        self.run(cmd);
        if matches!(cmd, Cmd::Act(_)) && self.solid.look.is_some() {
            self.aim();
        }
    }

    fn run(&mut self, cmd: Cmd) {
        if self.asking && !matches!(cmd, Cmd::Agree | Cmd::Cancel) {
            return;
        }
        if !matches!(cmd, Cmd::Play) {
            self.playing = None;
        }
        let k = self.ed.chosen();
        match cmd {
            Cmd::ViewFlat => self.set_solid(false),
            Cmd::ViewSolid => self.set_solid(true),
            Cmd::Look => self.look_from(),
            Cmd::AllRoutes => (self.solid.all_routes, self.solid.routes_changed) = (!self.solid.all_routes, true),
            Cmd::Fit => self.fit(),
            Cmd::Straighten => self.straighten(),
            Cmd::Side(s) => {
                self.side = s;
                self.legend = None;
                self.dialog = None;
                self.scroll = 0;
            }
            Cmd::Team(t) => {
                // Another team opens at the last point of its route, so the next goes on from there
                if t != self.ed.team {
                    self.ed.choose_team(t);
                    if let Some(last) = self.ed.placed(self.ed.team).len().checked_sub(1) {
                        self.ed.choose(last);
                    }
                }
                self.show_team(t);
            }
            Cmd::Eye(t) => self.shown_team[t] = !self.shown_team[t],
            Cmd::Man(_) | Cmd::OpenGamePlanning | Cmd::SaveAs | Cmd::Update | Cmd::Save | Cmd::ReplaceSaved | Cmd::OpenList | Cmd::OpenRow(_) | Cmd::DeleteSaved(_) | Cmd::UseHere(_) => {}
            Cmd::CloseDialog => self.dialog = None,
            Cmd::Item(i) => self.press_check(i),
            Cmd::LostAt(i) => self.press_lost(i),
            Cmd::Nothing => {}
            Cmd::First => self.choose(0),
            Cmd::Back => self.choose(k.unwrap_or(0).saturating_sub(1)),
            Cmd::Next => self.choose(k.map_or(0, |k| k + 1)),
            Cmd::Last => self.choose(usize::MAX),
            Cmd::Play => {
                self.walk_keep();
                self.playing = match self.playing {
                    Some(_) => None,
                    None => {
                        // At the last point it starts again from the first, which is shown a while
                        let count = self.ed.placed(self.ed.team).len();
                        if count > 1 && self.solid.walk.is_none() && self.ed.chosen() == Some(count - 1) {
                            self.choose(0);
                            if self.solid.look.is_some() {
                                self.follow_look();
                            }
                            Some(PLAY_STEP)
                        } else {
                            // The first step comes at once
                            Some(0.0)
                        }
                    }
                };
            }
            Cmd::Mode(i) => {
                let step = self.ed.set_roe(Some(MODES[i]), None);
                self.after(cmd, step);
            }
            Cmd::Speed(i) => {
                let step = self.ed.set_roe(None, Some(SPEEDS[i]));
                self.after(cmd, step);
            }
            Cmd::SetFor(by) => self.ed.turn_set_for(by),
            Cmd::Code(c) => {
                let step = self.ed.toggle_code(c);
                self.after(cmd, step);
            }
            Cmd::Hold(kind) => {
                let new = match kind {
                    0 => Trigger::Meet(1),
                    1 => Trigger::Seconds(HOLD_SECONDS),
                    _ => Trigger::Clear { seconds: QUIET_SECONDS },
                };
                // The lit one again is off
                let lit = self.ed.held().is_some_and(|t| hold_kind(t) == kind);
                let step = self.ed.set_held((!lit).then_some(new));
                self.after(cmd, step);
            }
            Cmd::HoldBy(by) => {
                // Under ten by one, then by five
                let turn = |s: u16| {
                    let step = if s < 10 || (by < 0 && s == 10) { 1 } else { 5 };
                    (i32::from(s) + by * step).clamp(1, i32::from(MOST_SECONDS)) as u16
                };
                let to = self.ed.held().map(|t| match t {
                    Trigger::Meet(n) => Trigger::Meet((i32::from(n) - 1 + by).rem_euclid(i32::from(MOST_MEET)) as u8 + 1),
                    Trigger::Seconds(s) => Trigger::Seconds(turn(s)),
                    Trigger::Clear { seconds } => Trigger::Clear { seconds: turn(seconds) },
                    other => other,
                });
                if to.is_some() {
                    let step = self.ed.set_held(to);
                    self.after(cmd, step);
                }
            }
            Cmd::Act(a @ (1 | 2)) if self.grenade_of_chosen() != Some(a) => {
                // Near a door it is the door's order until it is put down elsewhere
                let step = self.clear_for_aim(a, self.door_near(a));
                let go = step == Step::Done;
                self.after(cmd, step);
                if go {
                    self.aim_throw(a);
                }
            }
            Cmd::Act(a) => {
                let step = if a <= 6 {
                    self.ed.toggle_action(a)
                } else {
                    let at = self.ed.chosen_point().map(|p| p.at);
                    let name = at.zip(self.map()).and_then(|(at, m)| plan_orders::planned_object(&m.objects, at));
                    name.map_or(Step::Nothing, |n| self.ed.toggle_object(&n))
                };
                let aim = step == Step::Done && matches!(a, 4 | 5) && self.action_of_chosen() == a;
                self.after(cmd, step);
                // A Snipe or Cover goes straight on to where it looks
                if aim {
                    self.aim();
                }
            }
            Cmd::Floor(f) => self.ed.floor = f,
            Cmd::Group(g) => self.shown_group[g] = !self.shown_group[g],
            Cmd::Sign(g, i) => {
                self.sign = Some((g, i));
                self.legend = None;
                if let Some(at) = self.signs(g).get(i).and_then(|m| m.points.first().copied()) {
                    self.go_to(at);
                }
            }
            Cmd::Legend => {
                self.legend = if self.legend.is_some() { None } else { Some(0) };
                self.scroll = 0;
            }
            Cmd::LegendSign(n) => self.legend = Some(n),
            Cmd::Orders => {
                self.side = Side::Point;
                self.focus = Some(Side::ALL.len());
            }
            Cmd::Aim => self.aim(),
            Cmd::More => {
                self.more = true;
                self.menu = Some(([0.0; 2], 0));
            }
            Cmd::Search => self.take_search(),
            Cmd::Way(way) => {
                if let Some(door) = self.door_for(way == Way::Breach) {
                    self.take_way(way, door);
                }
            }
            Cmd::Delete => {
                if let Some(k) = k {
                    self.change(Change::Delete { k });
                }
            }
            Cmd::DeleteFrom => {
                if let Some(k) = k {
                    self.change(Change::DeleteFrom { k });
                }
            }
            Cmd::Centre => {
                if let Some(at) = self.ed.chosen_point().map(|p| p.at) {
                    self.go_to(at);
                }
            }
            Cmd::Agree => {
                self.ed.agree();
                self.asking = false;
                match self.asked_change.take() {
                    Some(Asked::Cmd(c)) => self.command(c),
                    Some(Asked::Change(c)) => self.change(c),
                    Some(Asked::Plan(doc, of)) => self.take_plan_of(*doc, of),
                    None => {}
                }
            }
            Cmd::Cancel => {
                self.asking = false;
                self.asked_change = None;
            }
        }
    }

    fn after(&mut self, cmd: Cmd, step: Step) {
        if step == Step::Confirm {
            self.asked_change = Some(Asked::Cmd(cmd));
        }
        self.take(step);
    }

    /// Another plan in this one's place (`Editor::take_plan`), asked first when it would replace the draft
    pub fn take_plan(&mut self, doc: PlanDoc) {
        self.take_plan_of(doc, self.ed.of);
    }

    fn take_plan_of(&mut self, doc: PlanDoc, of: usize) {
        let step = self.ed.take_plan_of(doc.clone(), of);
        if step == Step::Confirm {
            self.asked_change = Some(Asked::Plan(Box::new(doc), of));
        }
        self.take(step);
    }

    /// A search from the chosen point in place of its action; the lit one again takes it away
    pub fn take_search(&mut self) {
        self.carry = None;
        let step = self.ed.toggle_search();
        self.take(step);
    }

    /// The way through the door by `door` in place of the point's action; the lit one again takes it away
    pub fn take_way(&mut self, way: Way, door: V3) {
        self.carry = None;
        let step = self.ed.toggle_way(way, door);
        self.take(step);
    }

    /// The door by the chosen point that a grenade or, with `breach`, a charge could be used on
    fn door_for(&self, breach: bool) -> Option<V3> {
        let (map, p) = (self.map()?, self.ed.plain()?);
        plan_orders::door_at(breach, &p, map.room_of(p.at), &map.doorways)
    }

    /// The rows MORE lists
    pub fn more_rows(&self) -> Vec<(Cmd, &'static str)> {
        let mut rows = Vec::new();
        if self.door_for(false).is_some() {
            rows.extend([(Cmd::Way(Way::Open), "Open the door, go in"), (Cmd::Way(Way::Flash), "Flash, go in")]);
        }
        if self.door_for(true).is_some() {
            rows.push((Cmd::Way(Way::Breach), "Breach, go in"));
        }
        rows.push((Cmd::Search, "Search from here"));
        rows
    }

    /// A spot the thrown grenade's aim is put down on
    pub fn spot_down(&mut self, spot: V3, on_doorway: bool) {
        let Some(kind) = self.carry.take().and_then(|c| c.kind).or_else(|| self.ed.spot_throw().map(|t| t.0)) else { return };
        let step = if on_doorway { self.ed.set_door_throw(kind) } else { self.ed.set_spot_throw(kind, spot) };
        self.take(step);
    }

    /// Whether a spot put down for a throw of `kind` is a doorway the point can throw through
    fn on_doorway(&self, kind: u8, spot: V3) -> bool {
        let (Some(map), Some(p)) = (self.map(), self.ed.plain()) else { return false };
        plan_orders::offered(kind, &p, map.room_of(p.at), &map.doorways)
            && map.doorways.iter().any(|d| (d.centre[0] - spot[0]).hypot(d.centre[2] - spot[2]) <= DOOR_AIM)
    }

    /// Before the aim of grenade `a` is taken up: by a door (`near`) it is the door's order until it is put down
    /// elsewhere. A way in behind a flashbang has its flashbang, and stays
    fn clear_for_aim(&mut self, a: u8, near: bool) -> Step {
        let flashing = a == 1 && self.ed.way().is_some_and(|w| w.0 == Way::Flash);
        if !flashing && near && self.actions().contains(&(a, true)) { self.ed.toggle_action(a) } else { Step::Done }
    }

    /// Take up where the chosen point's grenade of action `kind` is thrown
    fn aim_throw(&mut self, kind: u8) {
        let Some(k) = self.ed.chosen() else { return };
        self.carry = Some(Carry { k, aim: true, kind: Some(kind) });
        self.focus = None;
        let at = self.ed.spot_throw().map_or_else(|| self.ed.plain().map(|p| p.at), |t| Some(t.1));
        if let (Some(v), Some(at)) = (self.view, at) {
            self.cursor = v.to_screen([at[0], at[2]]);
        }
    }

    /// The action number of the grenade the chosen point throws, at a spot or through a door
    pub fn grenade_of_chosen(&self) -> Option<u8> {
        self.ed.spot_throw().map(|t| t.0).or_else(|| Some(self.action_of_chosen()).filter(|k| matches!(k, 1 | 2)))
    }

    /// Take up the aim of the chosen point's Snipe or Cover
    pub fn aim(&mut self) {
        if let Some(kind) = self.grenade_of_chosen() {
            return self.aim_throw(kind);
        }
        let Some(k) = self.ed.chosen() else { return };
        if !matches!(self.ed.plain().map(|p| p.action), Some(Action::Snipe | Action::Cover)) {
            return;
        }
        self.carry = Some(Carry { k, aim: true, kind: None });
        self.focus = None;
        if let (Some(v), Some(p)) = (self.view, self.ed.plain()) {
            self.cursor = v.to_screen([p.aim[0], p.aim[2]]);
        }
    }

    /// Put down what is carried at a spot of the screen
    pub fn put_down(&mut self, at: P) {
        let Some(carry) = self.carry.take() else { return };
        // In LOOK the aim is where the middle of the view meets the level
        if self.solid.look.is_some() {
            if !carry.aim {
                return;
            }
            self.carry = Some(carry);
            match (self.look_hit(), self.look_words()) {
                (_, Some((words, false))) => self.message = Some(words),
                (Some(spot), _) => {
                    self.aim_down(spot);
                    self.carry = None;
                }
                (None, _) => {}
            }
            return;
        }
        let Some(spot) = self.spot_under(at) else {
            if !carry.aim {
                self.message = Some(super::plan_worker::Why::NoFloor.words(&format!("{} {}", TEAM_NAMES[self.ed.team], carry.k + 1), ""));
            }
            return;
        };
        if carry.aim {
            self.carry = Some(carry);
            self.aim_down(spot);
            self.carry = None;
        } else {
            self.change(Change::Move { k: carry.k, at: spot });
        }
    }

    /// An aim put down at a spot of the map
    pub fn aim_down(&mut self, spot: V3) {
        let post = matches!(self.ed.plain().map(|p| p.action), Some(Action::Snipe | Action::Cover));
        // A grenade taken up is that grenade's throw, on a post too; its aim alone is the post's
        let taken = self.carry.and_then(|c| c.kind);
        if let Some(kind) = taken.or_else(|| self.ed.spot_throw().map(|t| t.0).filter(|_| !post)) {
            let on_doorway = self.on_doorway(kind, spot);
            return self.spot_down(spot, on_doorway);
        }
        let step = self.ed.set_aim(spot);
        self.take(step);
    }

    /// The point menu's rows
    pub fn menu_rows(&self) -> Vec<(Cmd, &'static str)> {
        if self.view_menu {
            return vec![(Cmd::AllRoutes, "All teams' routes"), (Cmd::Fit, "Fit the route"), (Cmd::Straighten, "Straighten the view")];
        }
        if self.more {
            return self.more_rows();
        }
        let mut rows = vec![(Cmd::Orders, "Orders")];
        if matches!(self.ed.plain().map(|p| p.action), Some(Action::Snipe | Action::Cover)) || self.grenade_of_chosen().is_some() {
            rows.push((Cmd::Aim, "Aim here"));
        }
        rows.extend([(Cmd::Delete, "Delete"), (Cmd::DeleteFrom, "Delete from here to the end"), (Cmd::First, "First point"), (Cmd::Last, "Last point"), (Cmd::Centre, "Centre here"), (Cmd::Look, "Look from here")]);
        rows
    }

    /// The line shown over the map when the page has something to say of its state
    pub fn status(&self) -> Option<String> {
        if let Some(m) = &self.message {
            return Some(m.clone());
        }
        if self.solid.loading() {
            return Some(super::plan_3d::LOADING.to_string());
        }
        match &self.level {
            Level::Loading(_) => return Some(FINDING.to_string()),
            Level::Unreadable => return Some("This level's planning map could not be read. PLAY still works with the plan you chose.".to_string()),
            Level::Ready(_) => {}
        }
        match self.worker.as_ref().map(PlanWorker::state) {
            Some(State::Loading) => return Some(FINDING.to_string()),
            None | Some(State::Failed) => return Some("The ways through this level could not be found. You can change orders, but not move points.".to_string()),
            Some(State::Ready) => {}
        }
        if let Some(p) = &self.problem {
            return Some(p.clone());
        }
        self.ed.placed(self.ed.team).is_empty().then(|| format!("{} has no route yet. Its first point goes in the start zone.", TEAM_NAMES[self.ed.team]))
    }

    /// The floors' list over the map, top one first, and the row's floor
    pub fn floor_boxes(&self, l: &Layout) -> Vec<(R, usize)> {
        let heights = self.heights();
        let (order, _) = plan_view::floor_rows(&heights, self.ed.floor, 8, 0);
        let u = l.u.max(0.75);
        order.iter().enumerate().map(|(n, &f)| (R::new((l.map.x + 12.0 * u).round(), (l.map.y + 40.0 * u + n as f32 * 32.0 * u).round(), (144.0 * u).round(), (30.0 * u).round()), f)).collect()
    }

    /// The buttons over the map's top right: the flat map, the 3D view and LOOK
    pub fn view_boxes(&self, l: &Layout) -> [(R, Cmd); 3] {
        let u = l.u.max(0.75);
        let (w, h) = ((56.0 * u).round(), (30.0 * u).round());
        let (right, y) = (l.map.right() - 12.0 * u, (l.map.y + 12.0 * u).round());
        [(3.0, Cmd::ViewFlat), (2.0, Cmd::ViewSolid), (1.0, Cmd::Look)].map(|(from, cmd)| (R::new((right - from * w - (from - 1.0) * 2.0 * u).round(), y, w, h), cmd))
    }

    /// The saved plan being worked on
    pub fn current(&self) -> Option<&Current> {
        self.files.get(self.ed.of)?.as_ref()
    }

    /// The page starts on the saved plan `file`
    pub fn start_on(&mut self, file: Option<Current>) {
        self.kept_file = file.clone();
        self.files = vec![file];
        self.ed.of = 0;
    }

    /// The saved plan `name` is gone: what the page holds of it is no file's any more
    pub fn forget_file(&mut self, name: &str) {
        for f in self.files.iter_mut().chain(std::iter::once(&mut self.kept_file)) {
            if f.as_ref().is_some_and(|c| c.name == name) {
                *f = None;
            }
        }
    }

    /// The plan is saved as `file` now
    pub fn saved_as(&mut self, file: Current) {
        // What was opened from that file before is not what it holds now
        for f in self.files.iter_mut().flatten().filter(|f| f.name == file.name) {
            f.mark = file.mark;
        }
        self.files[self.ed.of] = Some(file);
    }

    /// The plan opened from `file` (none: not the player's own to write over) in this one's place, as one undo step
    pub fn open_plan(&mut self, doc: PlanDoc, file: Option<Current>) {
        self.files.push(file);
        self.take_plan_of(doc, self.files.len() - 1);
    }

    /// Whether the plan differs from the saved one it is worked on from
    pub fn unsaved(&self) -> bool {
        self.current().is_some_and(|c| c.mark != super::launch_plan::mark(&self.ed.doc))
    }

    /// Ask `dialog` in place of the PLAN page's rows, the pad's ring on its row `at`
    pub fn ask_on_side(&mut self, dialog: Dialog, at: usize) {
        self.dialog = Some(dialog);
        self.side = Side::Plan;
        self.scroll = 0;
        self.focus = Some(Side::ALL.len() + at);
    }

    /// The rows of a list too long for its place, from `scroll` on, put under each other
    pub(super) fn list_rows(&self, rows: Vec<Control>, top: f32, bottom: f32, h: f32, l: &Layout, out: &mut Vec<Control>) {
        let s = l.side;
        let room = (((bottom - top) / (h + 2.0)).floor() as usize).max(1);
        let total = rows.len();
        let from = self.scroll.min(total.saturating_sub(room));
        self.span.set(Span { first: out.len(), room: room.min(total), total });
        for (n, c) in rows.into_iter().skip(from).take(room).enumerate() {
            out.push(Control { r: R::new(s.x, (top + n as f32 * (h + 2.0)).round(), s.w, h), ..c });
        }
    }

    fn plan_controls(&self, l: &Layout, top: f32, gap: f32, out: &mut Vec<Control>) {
        let (u, s) = (l.u, l.side);
        let h = (40.0 * u).round().max(28.0);
        let head = (32.0 * u).round().max(22.0);
        let row = |words: &str, cmd: Cmd| Control { r: R::new(0.0, 0.0, 0.0, 0.0), cmd, look: Look::Row, words: words.to_string(), right: String::new(), lit: false, enabled: true };
        let at = |y: f32, c: Control| Control { r: R::new(s.x, y.round(), s.w, h), ..c };
        match &self.dialog {
            None => {
                // Under the name of the saved plan being worked on
                let top = if self.current().is_some() { top + 2.0 * head } else { top };
                let mut rows = match self.current() {
                    Some(_) => vec![row("Save", Cmd::Update), row("Save as new", Cmd::SaveAs)],
                    None => vec![row("Save as", Cmd::SaveAs)],
                };
                rows.push(row("Open a saved plan", Cmd::OpenList));
                rows.extend(self.others.iter().enumerate().map(|(i, (_, name))| row(&super::launch_plan::use_here_words(name), Cmd::UseHere(i))));
                rows.push(row("Open in the game's planning", Cmd::OpenGamePlanning));
                out.extend(rows.into_iter().enumerate().map(|(n, c)| at(top + n as f32 * (h + gap), c)));
            }
            Some(Dialog::SaveAs { name, .. }) => {
                let field = Control { look: Look::Field, ..row(name, Cmd::SaveAs) };
                for (n, c) in [field, row("Save", Cmd::Save), row("Cancel", Cmd::CloseDialog)].into_iter().enumerate() {
                    out.push(at(top + head + n as f32 * (h + gap), c));
                }
            }
            Some(Dialog::Replace { .. }) => {
                for (n, c) in [row("Replace", Cmd::ReplaceSaved), row("Cancel", Cmd::CloseDialog)].into_iter().enumerate() {
                    out.push(at(top + 2.0 * head + n as f32 * (h + gap), c));
                }
            }
            Some(Dialog::Open { rows }) => {
                let list = rows.iter().enumerate().map(|(i, p)| Control { right: p.when.clone(), ..row(&p.name, Cmd::OpenRow(i)) }).collect();
                self.list_rows(list, top + head, s.bottom() - h - gap, h, l, out);
                out.push(at(s.bottom() - h, row("Cancel", Cmd::CloseDialog)));
            }
        }
    }

    /// Every control on the page's boxes, as it stands
    pub fn controls(&self, l: &Layout) -> Vec<Control> {
        let mut out = self.side_controls(l);
        out.extend(self.board_controls(l));
        let now = match (self.solid.look, self.solid.want) {
            (Some(_), _) => Cmd::Look,
            (None, true) => Cmd::ViewSolid,
            (None, false) => Cmd::ViewFlat,
        };
        out.extend(self.view_boxes(l).into_iter().map(|(r, cmd)| {
            let words = match cmd {
                Cmd::ViewFlat => "FLAT",
                Cmd::ViewSolid => "3D",
                _ => "LOOK",
            };
            let enabled = cmd == Cmd::ViewFlat || !self.solid.cannot() && (cmd != Cmd::Look || self.ed.chosen().is_some());
            Control { r, cmd, look: Look::Button, words: words.to_string(), right: String::new(), lit: cmd == now, enabled }
        }));
        out.extend(self.floor_boxes(l).into_iter().map(|(r, f)| Control { r, cmd: Cmd::Floor(f), look: Look::Row, words: self.floor_number(f).to_string(), right: String::new(), lit: f == self.ed.floor, enabled: true }));
        out
    }

    fn board_controls(&self, l: &Layout) -> Vec<Control> {
        let mut out = Vec::new();
        for (r, cmd) in l.keys.iter().zip([Cmd::First, Cmd::Back, Cmd::Play, Cmd::Next, Cmd::Last]) {
            out.push(Control { r: *r, cmd, look: Look::Key, words: String::new(), right: String::new(), lit: cmd == Cmd::Play && self.playing.is_some(), enabled: true });
        }
        for (t, row) in l.rows.iter().enumerate() {
            if t == self.ed.team {
                let s = (20.0 * l.u).round().max(14.0);
                let r = R::new(row.name.right() - s - 2.0, row.name.bottom() - s - 6.0, s, s);
                out.push(Control { r, cmd: Cmd::Eye(t), look: Look::Eye, words: String::new(), right: String::new(), lit: self.shown_team[t], enabled: true });
            }
            out.push(Control { r: row.rect, cmd: Cmd::Team(t), look: Look::Row, words: String::new(), right: String::new(), lit: t == self.ed.team, enabled: true });
        }
        out
    }

    fn side_controls(&self, l: &Layout) -> Vec<Control> {
        let u = l.u;
        let s = l.side;
        let gap = (6.0 * u).round().max(4.0);
        let tab_h = (40.0 * u).round().max(28.0);
        let tab_w = ((s.w - 4.0 * gap) / 5.0).floor();
        let problems = self.problems().len();
        let mut out: Vec<Control> = Side::ALL.iter().enumerate().map(|(i, &side)| Control {
            r: R::new(s.x + i as f32 * (tab_w + gap), s.y, tab_w, tab_h),
            cmd: Cmd::Side(side), look: Look::Tab, words: side.word().to_string(), right: if side == Side::Checks && problems > 0 { problems.to_string() } else { String::new() }, lit: side == self.side, enabled: true,
        }).collect();
        let top = s.y + tab_h + (16.0 * u).round();
        self.span.set(Span::default());
        match self.side {
            Side::Point => self.point_controls(l, top, gap, &mut out),
            Side::Team => {
                let h = ((s.bottom() - top - 40.0 * u) / 8.0).min(130.0 * u).floor() - gap;
                for i in 0..self.team_men(self.ed.team).len() {
                    let r = R::new(s.x, (top + 36.0 * u + i as f32 * (h + gap)).round(), s.w, h.floor());
                    out.push(Control { r, cmd: Cmd::Man(i), look: Look::Row, words: String::new(), right: String::new(), lit: false, enabled: true });
                }
            }
            Side::Recon => self.recon_controls(l, top, gap, &mut out),
            // The list of checks has its place here
            Side::Checks => self.check_controls(l, top, &mut out),
            Side::Plan => self.plan_controls(l, top, gap, &mut out),
        }
        out
    }

    fn point_controls(&self, l: &Layout, top: f32, gap: f32, out: &mut Vec<Control>) {
        let (u, s) = (l.u, l.side);
        let Some(p) = self.ed.plain() else { return };
        let heading = (22.0 * u).round().max(16.0);
        let half = ((s.w - gap) / 2.0).floor();
        let h = (40.0 * u).round().max(26.0);
        let button = |r: R, cmd: Cmd, words: String, right: String, lit: bool, enabled: bool| Control { r, cmd, look: Look::Button, words, right, lit, enabled };
        // The title's two lines' room, then ROE
        let mut y = top + (32.0 * u).round().max(22.0) + heading;
        for (i, mode) in MODES.iter().enumerate() {
            let r = R::new(s.x + (i % 2) as f32 * (half + gap), y + (i / 2) as f32 * (h + gap), half, h);
            out.push(button(r, Cmd::Mode(i), self.words.modes[i].clone(), String::new(), p.mode == *mode, true));
        }
        y += 2.0 * (h + gap);
        let third = ((s.w - 2.0 * gap) / 3.0).floor();
        for (i, speed) in SPEEDS.iter().enumerate() {
            let r = R::new(s.x + i as f32 * (third + gap), y, third, h);
            out.push(button(r, Cmd::Speed(i), self.words.speeds[i].clone(), String::new(), p.speed == *speed, true));
        }
        y += h + gap;
        let arrow = (24.0 * u).round().max(18.0);
        out.push(Control { r: R::new(s.right() - (176.0 * u).round(), y, arrow, heading), cmd: Cmd::SetFor(-1), look: Look::Arrow, words: "<".to_string(), right: String::new(), lit: false, enabled: true });
        out.push(Control { r: R::new(s.right() - arrow, y, arrow, heading), cmd: Cmd::SetFor(1), look: Look::Arrow, words: ">".to_string(), right: String::new(), lit: false, enabled: true });
        y += heading + heading;
        // MORE stands at the end of the ACTIONS heading
        let more = (64.0 * u).round().max(48.0);
        out.push(button(R::new(s.right() - more, y - heading, more, heading), Cmd::More, "MORE".to_string(), String::new(), self.ed.way().is_some() || self.ed.searches(), true));
        let row_h = (44.0 * u).round().max(28.0);
        let carried: [u32; 4] = self.team_men(self.ed.team).iter().fold([0; 4], |a, m| std::array::from_fn(|i| a[i] + m.carried[i]));
        let chosen = self.action_of_chosen();
        let actions = self.actions();
        for (n, &(kind, offered)) in actions.iter().enumerate() {
            let r = R::new(s.x + (n % 2) as f32 * (half + gap), y + (n / 2) as f32 * (row_h + gap), half, row_h);
            let count = match kind {
                1..=4 => carried[kind as usize - 1].to_string(),
                _ => String::new(),
            };
            let word = self.words.actions.get(kind as usize).cloned().unwrap_or_default();
            out.push(button(r, Cmd::Act(kind), word, count, chosen == kind, offered));
        }
        y += actions.len().div_ceil(2) as f32 * (row_h + gap) + heading;
        let quarter = ((s.w - 3.0 * gap) / 4.0).floor();
        for c in 0..4u8 {
            let r = R::new(s.x + f32::from(c) * (quarter + gap), y, quarter, h);
            out.push(button(r, Cmd::Code(c), self.words.codes[c as usize].clone(), String::new(), p.code == i32::from(c), true));
        }
        // The waits without a go code stand under the codes, their number beside the heading
        let held = self.ed.held().map(hold_kind);
        if held.is_some() {
            let over = y - heading;
            out.push(Control { r: R::new(s.x + s.w - (128.0 * u).round().max(90.0), over, arrow, heading), cmd: Cmd::HoldBy(-1), look: Look::Arrow, words: "<".to_string(), right: String::new(), lit: false, enabled: true });
            out.push(Control { r: R::new(s.right() - arrow, over, arrow, heading), cmd: Cmd::HoldBy(1), look: Look::Arrow, words: ">".to_string(), right: String::new(), lit: false, enabled: true });
        }
        y += h + gap;
        for (kind, words, x, w) in [(0, "MEETING POINT", s.x, half), (1, "TIME", s.x + half + gap, quarter), (2, "QUIET", s.x + half + 2.0 * gap + quarter, s.w - half - quarter - 2.0 * gap)] {
            out.push(button(R::new(x, y, w, h), Cmd::Hold(kind), words.to_string(), String::new(), held == Some(kind), true));
        }
    }

    fn recon_controls(&self, l: &Layout, top: f32, gap: f32, out: &mut Vec<Control>) {
        let (u, s) = (l.u, l.side);
        let row = (32.0 * u).round().max(20.0);
        let card = (132.0 * u).round().max(84.0);
        let y = top + card + gap;
        let bottom = s.bottom() - row - gap;
        let line = |cmd: Cmd, look: Look, words: String, right: String, lit: bool| Control { r: R::new(0.0, 0.0, 0.0, 0.0), cmd, look, words, right, lit, enabled: true };
        let mut rows = Vec::new();
        if let Some(chosen) = self.legend {
            for n in 0..LEGEND_COUNT {
                let title = self.words.legend.get(n).map(|w| w.0.clone()).unwrap_or_default();
                rows.push(line(Cmd::LegendSign(n), Look::Row, title, String::new(), n == chosen));
            }
        } else {
            const GROUPS: [&str; 4] = ["HOSTAGES", "TERRORISTS", "LANDMARKS", "VEHICLES"];
            for (g, word) in GROUPS.iter().enumerate() {
                let signs = self.signs(g);
                let right = if signs.is_empty() { "None marked".to_string() } else { signs.len().to_string() };
                rows.push(line(Cmd::Group(g), Look::Eye, word.to_string(), right, self.shown_group[g]));
                for (i, m) in signs.iter().enumerate() {
                    let floor = m.points.first().and_then(|&p| self.floor_of(p)).map_or_else(String::new, |f| format!("Floor {}", self.floor_number(f)));
                    let words = if g == 1 && !m.desc.is_empty() { m.desc.clone() } else { m.title.clone() };
                    rows.push(line(Cmd::Sign(g, i), Look::Row, words, floor, self.sign == Some((g, i))));
                }
            }
        }
        // One list: what does not fit is reached by the wheel, the keys and the pad
        self.list_rows(rows, y, bottom, row, l, out);
        let words = "LEGEND".to_string();
        out.push(Control { r: R::new(s.x, s.bottom() - row, s.w, row), cmd: Cmd::Legend, look: Look::Row, words, right: format!("{LEGEND_COUNT} signs"), lit: self.legend.is_some(), enabled: true });
    }

    /// The number or the seconds of what the chosen point waits for, in words
    pub fn hold_words(&self) -> String {
        match self.ed.held() {
            Some(Trigger::Meet(n)) => format!("Point {n}"),
            Some(Trigger::Seconds(s) | Trigger::Clear { seconds: s }) => format!("{s} s"),
            _ => String::new(),
        }
    }

    /// "Set for", in words
    pub fn set_for_words(&self) -> String {
        let k = self.ed.chosen().unwrap_or(0);
        match self.ed.set_for {
            SetFor::This => format!("Point {} only", k + 1),
            SetFor::Through(n) => format!("Points {} to {}", k + 1, n + 1),
            SetFor::End => "To the end".to_string(),
        }
    }
}

/// What the map says of a throw at a spot
pub fn throw_words(kind: u8, away: f32, found: Option<&Result<super::plan_worker::Throw, super::plan_worker::Why>>) -> String {
    let name = if kind == 1 { "Flashbang" } else { "Frag" };
    let metres = (away / crate::grenade::UNITS_PER_METER).round();
    match found {
        Some(Ok(_)) => format!("1 {name}, {metres} m, in reach"),
        Some(Err(why)) => why.words("", ""),
        None => format!("1 {name}, {metres} m"),
    }
}

/// Which of WAIT FOR's buttons a trigger is (`Cmd::Hold`)
fn hold_kind(t: Trigger) -> u8 {
    match t {
        Trigger::Meet(_) => 0,
        Trigger::Seconds(_) => 1,
        _ => 2,
    }
}

/// While the level is read
pub const FINDING: &str = "Finding the ways through this level. You can look around; editing starts in a moment.";

impl Dialog {
    /// The name field with a ready name, the caret at its end
    pub fn save_as(name: String) -> Dialog {
        let caret = name.chars().count();
        Dialog::SaveAs { name, caret, all: false }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::launcher::plan_layout::layout;
    use crate::plan::orders::tests::plan;
    use crate::plan::orders::{Kept, What};
    use crate::plan::holds::Way;

    pub(crate) fn words() -> Words {
        Words::from(&Default::default())
    }

    pub(crate) fn page() -> PlanPage {
        let doc = PlanDoc::from_plan(plan(&[(0, "MoveTo 0 0 0 0\nMoveTo 100 0 0 0\nMoveTo 200 0 0 0"), (1, "MoveTo 0 0 100 0")]));
        let mut p = PlanPage::new("m".into(), doc, Level::Unreadable, words());
        p.men = (0..4).flat_map(|team| (0..4).map(move |_| Man { team, surname: "Featherstonehaugh".into(), carried: [3, 3, 1, 1], ..Man::default() })).collect();
        p
    }

    const SIZES: [[f32; 2]; 5] = [[1280.0, 720.0], [1280.0, 800.0], [1920.0, 1080.0], [2560.0, 1440.0], [3840.0, 2160.0]];

    #[test]
    fn no_two_controls_of_a_side_page_cover_each_other_and_all_stay_in_their_box() {
        for [w, h] in SIZES {
            let l = layout(w, h, 4, 0, 4);
            for side in Side::ALL {
                for legend in [None, Some(28)] {
                    let mut p = page();
                    (p.side, p.legend) = (side, legend);
                    let c = p.side_controls(&l);
                    for (i, a) in c.iter().enumerate() {
                        assert!(l.side.contains(&a.r), "{w}x{h} {side:?}: {:?} {:?} outside {:?}", a.cmd, a.r, l.side);
                        for b in &c[i + 1..] {
                            assert!(!a.r.overlaps(&b.r), "{w}x{h} {side:?}: {:?} covers {:?}", a.cmd, b.cmd);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_point_page_offers_only_orders_a_plan_file_says() {
        let mut p = page();
        let l = layout(1920.0, 1080.0, 4, 0, 4);
        let cmds: Vec<Cmd> = p.controls(&l).iter().map(|c| c.cmd).collect();
        for k in 1..=6 {
            assert!(cmds.contains(&Cmd::Act(k)), "{k}");
        }
        for c in 0..4 {
            assert!(cmds.contains(&Cmd::Code(c)));
        }
        assert_eq!(cmds.iter().filter(|c| matches!(c, Cmd::Act(_))).count(), 6, "no Clear room, no More: {cmds:?}");
        p.command(Cmd::Code(0));
        p.command(Cmd::Act(6));
        assert!(!p.ed.doc.needs_orders_file());
    }

    #[test]
    fn the_sentence_says_what_the_team_will_do() {
        let mut p = page();
        assert_eq!(p.sentence(), "Blue goes on at Normal.");
        p.command(Cmd::Code(0));
        p.command(Cmd::Speed(0));
        assert_eq!(p.sentence(), "Blue waits here for Alpha, then goes in at Blitz.");
        p.command(Cmd::Act(6));
        assert_eq!(p.sentence(), "Blue holds here until Alpha.");
    }

    #[test]
    fn board_and_keys_step_through_points_and_teams_and_play_the_route() {
        let mut p = page();
        p.command(Cmd::Last);
        assert_eq!(p.ed.chosen(), Some(2));
        p.command(Cmd::Back);
        assert_eq!(p.ed.chosen(), Some(1));
        p.command(Cmd::First);
        p.command(Cmd::Play);
        p.play_step(0.01);
        assert_eq!(p.ed.chosen(), Some(1), "the first step comes with the press");
        p.play_step(PLAY_STEP - 0.01);
        assert_eq!(p.ed.chosen(), Some(1));
        p.play_step(0.02);
        assert_eq!((p.ed.chosen(), p.playing), (Some(2), None), "it stops as it reaches the last point");
        p.command(Cmd::Play);
        p.play_step(0.01);
        assert_eq!(p.ed.chosen(), Some(0), "at the last point it starts again from the first");
        p.play_step(PLAY_STEP);
        assert_eq!(p.ed.chosen(), Some(1), "and goes on");
        p.command(Cmd::Team(1));
        assert_eq!((p.ed.team, p.ed.chosen()), (1, Some(0)));
        // Another team opens at the last point of its route; the team already shown keeps its point
        p.command(Cmd::Team(0));
        assert_eq!((p.ed.team, p.ed.chosen()), (0, Some(2)));
        p.command(Cmd::First);
        p.command(Cmd::Team(0));
        assert_eq!(p.ed.chosen(), Some(0));
        p.command(Cmd::Team(1));
        p.command(Cmd::Team(2));
        assert_eq!((p.ed.team, p.ed.chosen()), (2, None), "a team with no point");
        p.command(Cmd::Team(1));
        p.command(Cmd::Eye(1));
        assert!(!p.shown_team[1]);
    }

    #[test]
    fn nothing_is_done_while_the_question_is_up_and_agreeing_does_what_was_asked() {
        let mut p = page();
        p.ed.doc.odd = 2;
        p.command(Cmd::Mode(2));
        assert!(p.asking);
        p.command(Cmd::Mode(3));
        assert_eq!(p.ed.plain().unwrap().mode, RoeMode::Engage);
        p.command(Cmd::Agree);
        assert_eq!((p.asking, p.ed.plain().unwrap().mode), (false, RoeMode::Recon));
    }

    #[test]
    fn the_page_says_its_state() {
        let mut p = page();
        assert_eq!(p.status().unwrap(), "This level's planning map could not be read. PLAY still works with the plan you chose.");
        p.message = Some("x".into());
        assert_eq!(p.status().unwrap(), "x");
    }

    #[test]
    fn every_sign_of_the_legend_is_reached_with_the_pad_on_a_small_window() {
        let l = layout(1280.0, 720.0, 4, 0, 4);
        let mut p = page();
        p.command(Cmd::Side(Side::Recon));
        p.command(Cmd::Legend);
        let signs = |p: &PlanPage| p.controls(&l).into_iter().enumerate().filter(|(_, c)| matches!(c.cmd, Cmd::LegendSign(_))).collect::<Vec<_>>();
        let shown = signs(&p);
        assert!(shown.len() < LEGEND_COUNT);
        let first = p.side_controls(&l).iter().position(|c| c.cmd == Cmd::LegendSign(0)).unwrap();
        p.focus = Some(first);
        for _ in 0..LEGEND_COUNT {
            p.input(&l, &crate::launcher::plan_input::Frame { acts: vec![crate::launcher::focus::Action::Move(crate::launcher::focus::Dir::Down)], dt: 0.016, ..Default::default() });
        }
        assert!(signs(&p).iter().any(|c| c.1.cmd == Cmd::LegendSign(LEGEND_COUNT - 1)));
    }

    #[test]
    fn a_level_with_no_map_turns_to_the_plan_page() {
        let mut p = page();
        p.level = Level::Loading(Loading::start(|| crate::shell::plan_map_ui::read_plan_parts(&crate::datapath::DataPath::default(), "no such mission", crate::mission::Difficulty::Medium, "none", "none")));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while matches!(p.level, Level::Loading(_)) {
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
            p.poll();
        }
        assert_eq!(p.side, Side::Plan);
    }

    fn orders_of(p: &PlanPage) -> Vec<(What, Trigger, Option<Trigger>)> {
        p.ed.chosen_point().unwrap().orders.iter().filter_map(|k| match k {
            Kept::Known(o) => Some((o.what, o.start, o.end)),
            Kept::Unknown { .. } => None,
        }).collect()
    }

    #[test]
    fn wait_for_offers_a_meeting_point_a_time_and_quiet_with_their_numbers() {
        let mut p = page();
        for [w, h] in SIZES {
            let l = layout(w, h, 4, 0, 4);
            let cmds: Vec<Cmd> = p.controls(&l).iter().map(|c| c.cmd).collect();
            for k in 0..3 {
                assert!(cmds.contains(&Cmd::Hold(k)), "{w}x{h} {k}");
            }
            assert!(!cmds.iter().any(|c| matches!(c, Cmd::HoldBy(_))), "no number with nothing chosen");
        }
        p.command(Cmd::Hold(0));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::Meet(1), None)]);
        assert_eq!(p.hold_words(), "Point 1");
        p.command(Cmd::HoldBy(-1));
        assert_eq!(p.hold_words(), "Point 9", "the numbers go round");
        p.command(Cmd::HoldBy(1));
        p.command(Cmd::HoldBy(1));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::Meet(2), None)]);
        assert_eq!(p.sentence(), "Blue waits here for meeting point 2, then goes in at Normal.");
        let l = layout(1280.0, 720.0, 4, 0, 4);
        let lit: Vec<Cmd> = p.controls(&l).iter().filter(|c| c.lit && matches!(c.cmd, Cmd::Hold(_) | Cmd::Code(_))).map(|c| c.cmd).collect();
        assert_eq!(lit, [Cmd::Hold(0)]);
        // A go code takes its place, and it a go code's
        p.command(Cmd::Code(1));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::GoCode(1), None)]);
        p.command(Cmd::Hold(1));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::Seconds(20), None)]);
        assert_eq!(p.sentence(), "Blue waits here for 20 s, then goes in at Normal.");
        p.command(Cmd::Hold(2));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::Clear { seconds: 5 }, None)]);
        assert_eq!(p.sentence(), "Blue waits here until it is quiet for 5 s, then goes in at Normal.");
        p.command(Cmd::Hold(2));
        assert_eq!(orders_of(&p), [], "the lit one pressed again is off");
    }

    #[test]
    fn a_new_post_starts_on_twenty_seconds_and_takes_the_other_ends() {
        let mut p = page();
        p.command(Cmd::Act(6));
        assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::Seconds(20)))]);
        assert!(p.ed.doc.needs_orders_file());
        assert_eq!(p.sentence(), "Blue holds here for 20 s.");
        p.command(Cmd::Hold(1));
        assert_eq!(orders_of(&p)[0].2, Some(Trigger::Seconds(20)), "a post is never left with no end");
        // Under ten by one, then by five, within 1 to 120
        for _ in 0..30 {
            p.command(Cmd::HoldBy(1));
        }
        assert_eq!(p.hold_words(), "120 s");
        for _ in 0..40 {
            p.command(Cmd::HoldBy(-1));
        }
        assert_eq!(p.hold_words(), "1 s");
        p.command(Cmd::Hold(0));
        assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::Meet(1)))]);
        assert_eq!(p.sentence(), "Blue holds here until meeting point 1.");
        p.command(Cmd::Hold(2));
        assert_eq!(p.sentence(), "Blue holds here until it is quiet for 5 s.");
        p.command(Cmd::Code(0));
        assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::GoCode(0)))]);
        p.command(Cmd::Code(0));
        assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::Seconds(HOLD_SECONDS)))], "the code off again leaves the post its time");
        // Each is one step to undo
        p.ed.undo();
        assert_eq!(orders_of(&p)[0].2, Some(Trigger::GoCode(0)));
    }

    #[test]
    fn a_wait_chosen_before_its_action_stays_with_the_point() {
        let mut p = page();
        p.command(Cmd::Hold(0));
        p.command(Cmd::Act(6));
        assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::Meet(1)))], "the post's end");
        p.command(Cmd::Act(6));
        p.command(Cmd::Act(3));
        p.command(Cmd::Hold(0));
        assert_eq!(orders_of(&p), [(What::Wait, Trigger::Meet(1), None), (What::Breach, Trigger::Now, None)], "a throw or breach waits first");
    }

    #[test]
    fn a_way_to_take_the_door_is_its_order_with_the_clear_after_it_and_a_go_code_stays_beside_it() {
        let door = [0.0, 0.0, 50.0];
        for (way, what, words) in [(Way::Open, What::OpenDoor, "opens the door and goes in"), (Way::Breach, What::Breach, "breaches the door and goes in"), (Way::Flash, What::Flashbang, "goes in behind a flashbang thrown through the door")] {
            let mut p = page();
            p.take_way(way, door);
            assert_eq!(orders_of(&p), [(what, Trigger::Now, None), (What::ClearRoom, Trigger::Now, None)], "{way:?}");
            assert_eq!(p.ed.way().map(|w| w.0), Some(way));
            assert_eq!(p.sentence(), format!("Blue {words}."));
            assert_eq!(p.action_of_chosen(), 0, "no action button is lit: {way:?}");
            p.command(Cmd::Code(0));
            assert_eq!(p.ed.way(), Some((way, door)), "the go code leaves the way: {way:?}");
            assert_eq!(p.sentence(), format!("Blue waits here for Alpha, then {words}."));
            p.command(Cmd::Code(0));
            // The same way again takes it away
            p.take_way(way, door);
            assert_eq!(orders_of(&p), [], "{way:?}");
            p.ed.undo();
            assert_eq!(p.ed.way().map(|w| w.0), Some(way));
        }
    }

    #[test]
    fn search_from_here_is_a_row_of_more_and_wait_for_says_until_when() {
        let mut p = page();
        assert_eq!(p.more_rows().iter().map(|r| r.0).collect::<Vec<_>>(), [Cmd::Search], "no door near: the search alone");
        p.command(Cmd::More);
        assert!(p.menu.is_some() && p.menu_rows().iter().any(|r| r.0 == Cmd::Search));
        p.menu = None;
        p.command(Cmd::Search);
        assert_eq!(orders_of(&p), [(What::Search, Trigger::Now, None)]);
        assert!(p.ed.searches());
        assert_eq!(p.action_of_chosen(), 0);
        assert_eq!(p.sentence(), "Blue searches from here, then goes on at Normal.");
        p.command(Cmd::Code(0));
        assert_eq!(p.sentence(), "Blue searches from here until Alpha, then goes on at Normal.");
        p.command(Cmd::Code(0));
        p.command(Cmd::Hold(1));
        assert_eq!(p.sentence(), "Blue searches from here for 20 s, then goes on at Normal.");
        assert!(p.ed.searches(), "the wait leaves the search");
        p.command(Cmd::Act(3));
        assert!(!p.ed.searches(), "an action takes its place");
        p.ed.undo();
        p.command(Cmd::Search);
        assert!(!p.ed.searches(), "the lit row again takes it away");
    }

    #[test]
    fn a_button_pressed_over_a_way_or_a_search_is_that_action_as_on_a_bare_point() {
        let door = [0.0, 0.0, 50.0];
        for a in 1..=6 {
            let mut bare = page();
            bare.ed.toggle_action(a);
            for way in [Some(Way::Open), Some(Way::Breach), Some(Way::Flash), None] {
                let mut p = page();
                match way {
                    Some(way) => p.take_way(way, door),
                    None => p.take_search(),
                }
                assert_eq!(p.action_of_chosen(), 0, "{way:?}");
                p.ed.toggle_action(a);
                assert_eq!(orders_of(&p), orders_of(&bare), "action {a} over {way:?}");
                assert_eq!(p.action_of_chosen(), bare.action_of_chosen(), "action {a} over {way:?}");
            }
        }
    }

    #[test]
    fn a_way_and_an_action_take_each_others_place() {
        let door = [0.0, 0.0, 50.0];
        let mut p = page();
        p.command(Cmd::Act(6));
        p.take_way(Way::Breach, door);
        assert_eq!(orders_of(&p).iter().map(|o| o.0).collect::<Vec<_>>(), [What::Breach, What::ClearRoom]);
        p.take_way(Way::Flash, door);
        assert_eq!(orders_of(&p).iter().map(|o| o.0).collect::<Vec<_>>(), [What::Flashbang, What::ClearRoom]);
        p.command(Cmd::Act(3));
        assert_eq!(p.ed.way(), None);
        assert_eq!(orders_of(&p), [(What::Breach, Trigger::Now, None)], "the button's own breach");
    }

    #[test]
    fn a_grenade_chosen_takes_up_its_aim_and_a_spot_put_down_makes_it_a_throw_at_the_spot() {
        let mut p = page();
        p.command(Cmd::Act(1));
        assert!(p.carry.is_some_and(|c| c.aim), "goes on to where it is thrown");
        assert!(!p.ed.doc.needs_orders_file(), "nothing is ordered before a spot");
        p.spot_down([0.0, 0.0, 600.0], false);
        assert_eq!(p.ed.spot_throw(), Some((1, [0.0, 0.0, 600.0])));
        assert_eq!(p.action_of_chosen(), 1);
        assert!(p.menu_rows().iter().any(|r| r.0 == Cmd::Aim));
        assert_eq!(p.sentence(), "One man of Blue throws a flashbang at the spot, then Blue goes on at Normal.");
        assert!(p.ed.doc.needs_orders_file());
        // Its go code stands beside it
        p.command(Cmd::Code(1));
        assert_eq!(p.sentence(), "Blue waits here for Bravo, then one man throws a flashbang at the spot.");
        assert_eq!(p.ed.spot_throw().map(|t| t.0), Some(1));
        // The lit one again is off, and the go code stays
        p.command(Cmd::Act(1));
        assert_eq!((p.ed.spot_throw(), p.action_of_chosen(), p.ed.plain().unwrap().code), (None, 0, 1));
    }

    #[test]
    fn a_spot_on_a_doorway_is_the_door_order_and_another_action_takes_the_throws_place() {
        let mut p = page();
        p.command(Cmd::Act(2));
        p.spot_down([0.0, 0.0, 600.0], true);
        assert_eq!((p.ed.spot_throw(), p.action_of_chosen()), (None, 2));
        assert!(!p.ed.doc.needs_orders_file(), "the plan file says it");
        // Aimed again, off the doorway: a throw at a spot in its place
        p.aim();
        p.spot_down([0.0, 0.0, 700.0], false);
        assert_eq!(p.ed.spot_throw(), Some((2, [0.0, 0.0, 700.0])));
        assert_eq!(p.ed.plain().unwrap().action, Action::Go);
        p.command(Cmd::Act(3));
        assert_eq!((p.ed.spot_throw(), p.action_of_chosen()), (None, 3));
        assert_eq!(p.ed.chosen_point().unwrap().orders.len(), 1);
        p.ed.undo();
        assert_eq!(p.ed.spot_throw().map(|t| t.0), Some(2), "one press of undo");
    }

    #[test]
    fn a_frag_aimed_from_a_snipe_point_is_a_frag_and_not_the_snipes_aim() {
        let mut p = page();
        p.command(Cmd::Code(0));
        p.command(Cmd::Act(4));
        p.command(Cmd::Act(2));
        p.aim_down([0.0, 0.0, 600.0]);
        assert_eq!(p.ed.spot_throw(), Some((2, [0.0, 0.0, 600.0])));
    }

    #[test]
    fn a_cancelled_aim_says_nothing_of_the_next_spot_dragged() {
        let mut p = page();
        p.command(Cmd::Act(2));
        p.aim_down([0.0, 0.0, 600.0]);
        p.command(Cmd::Act(1));
        // As the back button does it
        p.carry = None;
        let k = p.ed.chosen().unwrap();
        p.carry = Some(Carry { k, aim: true, kind: None });
        p.aim_down([0.0, 0.0, 700.0]);
        assert_eq!(p.ed.spot_throw(), Some((2, [0.0, 0.0, 700.0])));
    }

    #[test]
    fn a_way_behind_a_flashbang_stays_while_the_flashbang_is_aimed() {
        let mut p = page();
        p.take_way(Way::Flash, [0.0, 0.0, 50.0]);
        assert_eq!(p.clear_for_aim(1, true), Step::Done);
        assert_eq!(p.ed.way().map(|w| w.0), Some(Way::Flash));
    }

    #[test]
    fn a_grenade_is_offered_away_from_every_door_and_the_flight_is_told() {
        let mut p = page();
        let l = layout(1920.0, 1080.0, 4, 0, 4);
        for k in [1, 2] {
            assert!(p.controls(&l).iter().any(|c| c.cmd == Cmd::Act(k) && c.enabled), "{k}");
        }
        use super::super::plan_worker::{Throw, Why};
        let found = Ok(Throw { path: Vec::new(), lands: [0.0, 0.0, 600.0], miss: 20.0, door: None, exposed: false });
        assert_eq!(throw_words(1, 600.0, Some(&found)), "1 Flashbang, 6 m, in reach");
        assert_eq!(throw_words(2, 900.0, Some(&Err(Why::TooFar))), "Too far. Move the point closer.");
        assert_eq!(throw_words(2, 900.0, Some(&Err(Why::Wall))), "A wall is in the way.");
        assert_eq!(throw_words(2, 900.0, None), "1 Frag, 9 m");
    }

    #[test]
    fn snipe_cover_and_defend_are_given_to_a_point_with_no_wait() {
        let l = layout(1920.0, 1080.0, 4, 0, 4);
        let ends = Some(Trigger::Seconds(HOLD_SECONDS));
        for (kind, what) in [(4, What::Snipe), (5, What::Cover), (6, What::Defend)] {
            let mut p = page();
            assert!(p.controls(&l).iter().any(|c| c.cmd == Cmd::Act(kind) && c.enabled), "{kind}");
            p.command(Cmd::Act(kind));
            assert_eq!(orders_of(&p), [(what, Trigger::Now, ends)]);
            assert_eq!(p.action_of_chosen(), kind);
            assert_eq!(p.carry.is_some_and(|c| c.aim), kind != 6, "Snipe and Cover go on to the aim");
            // Kept in the file and read back
            let file = std::env::temp_dir().join(format!("rr-post-{}-{kind}.pln", std::process::id()));
            crate::plan::orders_file::save(&p.ed.doc, &file).unwrap();
            let back = crate::plan::orders_file::load(&file).unwrap().doc;
            p.ed.reload(back);
            assert_eq!(orders_of(&p), [(what, Trigger::Now, ends)], "read back");
            // One press of undo
            p.ed.undo();
            assert_eq!(orders_of(&p), []);
        }
    }

    #[test]
    fn a_posts_end_is_the_points_wait_and_a_go_code_off_leaves_the_post() {
        for (hold, end) in [(0, Trigger::Meet(1)), (1, Trigger::Seconds(HOLD_SECONDS)), (2, Trigger::Clear { seconds: QUIET_SECONDS })] {
            let mut p = page();
            p.command(Cmd::Hold(hold));
            p.command(Cmd::Act(5));
            assert_eq!(orders_of(&p), [(What::Cover, Trigger::Now, Some(end))]);
        }
        for kind in 4..=6 {
            let mut p = page();
            p.command(Cmd::Code(1));
            p.command(Cmd::Act(kind));
            assert_eq!(orders_of(&p)[0].2, Some(Trigger::GoCode(1)), "{kind}");
            p.command(Cmd::Code(1));
            assert_eq!((p.action_of_chosen(), orders_of(&p)[0].2), (kind, Some(Trigger::Seconds(HOLD_SECONDS))), "{kind}");
            p.ed.undo();
            assert_eq!(orders_of(&p)[0].2, Some(Trigger::GoCode(1)), "{kind}");
        }
    }

    #[test]
    fn a_post_takes_the_place_of_a_way_a_search_and_a_throw() {
        for prior in 0..3 {
            let mut p = page();
            match prior {
                0 => p.take_way(Way::Breach, [0.0, 0.0, 50.0]),
                1 => p.take_search(),
                _ => {
                    p.command(Cmd::Act(2));
                    p.spot_down([0.0, 0.0, 600.0], false);
                }
            }
            p.command(Cmd::Act(6));
            assert_eq!(orders_of(&p), [(What::Defend, Trigger::Now, Some(Trigger::Seconds(HOLD_SECONDS)))], "{prior}");
        }
    }

    #[test]
    fn the_pad_and_keys_reach_snipe_cover_and_defend() {
        use crate::launcher::focus::{Action, Dir};
        use crate::launcher::plan_input::Frame;
        let l = layout(1920.0, 1080.0, 4, 0, 4);
        let mut p = page();
        let press = |p: &mut PlanPage, a: Action| {
            p.input(&l, &Frame { acts: vec![a], dt: 0.016, ..Frame::default() });
        };
        press(&mut p, Action::Y);
        let mut seen = vec![p.focus.expect("into the column")];
        let mut k = 0;
        while k < seen.len() {
            for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
                p.focus = Some(seen[k]);
                press(&mut p, Action::Move(d));
                if let Some(to) = p.focus.filter(|to| !seen.contains(to)) {
                    seen.push(to);
                }
            }
            k += 1;
        }
        let controls = p.controls(&l);
        for kind in 4..=6 {
            let at = controls.iter().position(|c| c.cmd == Cmd::Act(kind) && c.enabled).unwrap();
            assert!(seen.contains(&at), "{kind}");
        }
    }
}

