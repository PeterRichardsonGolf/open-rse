//! The launcher's CAMPAIGN page, which HOME's CAMPAIGN MODE opens: every campaign pack's campaigns on the left (the
//! install's own and the player's, with NEW and DELETE under them), the chosen campaign's missions in its list's order in
//! the middle (the reached ones lit, NEXT on the newest, the rest LOCKED), and on the right the chosen mission's card
//! (its pictures, its title and facts) over the one list of the game's campaign choices, each with its tooltip line and
//! on or off by the game's rule for that mission. The header has the HOME crumb, the page's word and the mission block
//! (the campaign's next mission, its difficulty's medal); the roster strip is at the foot.
//!
//! Focus runs CAMPAIGNS -> MISSIONS -> choices: the pad's d-pad, the arrows or a click move it; A (Enter) goes on, or uses
//! the focused choice; B (Esc) goes back from the choices to the missions, else HOME; X (R) is NEW CAMPAIGN; Y (T)
//! resumes the newest mission on rr's planning screen. RESUME (A on it, or NEXT: BRIEFING) goes into the launcher's
//! flow for the campaign's mission.
//!
//! The pure parts first (the layout, the choices and their rule, the focus and its moves), then the page on the
//! launcher.

use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::super::bitmap_text::Typeface;
use super::super::briefing::{self, Briefing};
use super::super::campaign::{Campaign, MissionRow};
use super::super::draw::{Cx, Ink};
use super::super::flow::{self, Screen};
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::mission_layout as ml;
use super::super::names;
use super::super::ops_gear::Page;
use super::super::ops_layout::{self as lay, shared, wide_box, R, MARGIN};
use super::super::prompts::{self, Glyphs};
use super::super::run::LaunchSpec;
use crate::shell::roster_page as rp;
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, LINE, ON_ACCENT, PANEL, RADIUS, SELECTED, TAG_RADIUS, TEXT};
use super::super::widgets::{self, WellPicture};
use super::campaign_dialogs::{EntryLayout, NameEntry, Outcome, Press};
use super::mission_page::{follow, Preview, NO_PICTURE, REPAINT_MS};
use super::super::catalog::Mode;
use super::super::flow::Ask;
use crate::campaign_save::{self as save, rights, Rights, SaveRoots};
use crate::datapath::DataPath;
use crate::gamedata::Play;

// ---------------------------------------------------------------------------- the layout

/// The CAMPAIGN page's rectangles, from the window's size (no drawing types): the tests check that no two blocks
/// overlap at 720, 1080 and ultrawide sizes
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub u: f32,
    pub header: R,
    /// The left list's window: the packs' headings and their campaigns' rows are seen inside it
    pub left_list: R,
    /// Its scroll bar (zero wide when the rows fit)
    pub left_bar: R,
    /// One heading a pack, its campaigns' rows (all packs' in one run, scrolled), and the "No campaign yet" line of a pack
    /// with none
    pub heads: Vec<R>,
    pub rows: Vec<R>,
    pub empties: Vec<Option<R>>,
    /// NEW CAMPAIGN and DELETE CAMPAIGN, prompt and label, under the list
    pub new: R,
    pub delete: R,
    /// The missions' heading line, the rows' window, one row a mission (scrolled) and the scroll bar
    pub mid_head: R,
    pub list: R,
    pub missions: Vec<R>,
    pub bar: R,
    /// The right column: the picture (shorter than the mission page's, to fit), the title line, the facts line, the
    /// choices' rows and the action row at the column's foot
    pub picture: R,
    pub title: R,
    pub facts: R,
    pub choices: [R; CHOICES],
    pub action: R,
}

/// The most choice rows the list has: RESUME and the five
pub const CHOICES: usize = 6;

// The values below are at u = 1 (`ops_layout::unit`).

/// The three columns: the left's width, the middle's place and width, the right's place; the body's top
const LEFT_W: f32 = 480.0;
const MID_X: f32 = 544.0;
const MID_W: f32 = 640.0;
const RIGHT_X: f32 = 1216.0;
const TOP: f32 = 96.0;
/// A pack's heading line, the room under it, the room between one pack's rows and the next heading, the line said
/// under a pack with no campaign
const HEAD_H: f32 = 32.0;
const UNDER_HEAD: f32 = 4.0;
const PACK_GAP: f32 = 16.0;
const EMPTY_H: f32 = 32.0;
/// A campaign's row, a mission's row, and the room between rows
const ROW: f32 = 64.0;
const ROW_GAP: f32 = 4.0;
/// NEW and DELETE: the room over NEW, a prompt row's height and the room between the two
const PROMPTS_GAP: f32 = 16.0;
const PROMPT_ROW: f32 = 40.0;
const PROMPT_GAP: f32 = 8.0;
/// A scroll bar's width and its room from the rows
const BAR_W: f32 = 6.0;
const BAR_GAP: f32 = 6.0;
/// The missions' heading line and the room under it
const MID_HEAD_H: f32 = 24.0;
const MID_GAP: f32 = 8.0;
/// The right column: the picture's height, the room under it, the title line, the room between lines, the facts line,
/// the room over the choices, a choice row and the room between them, the action row
const PICTURE_H: f32 = 240.0;
const PICTURE_GAP: f32 = 16.0;
const TITLE_H: f32 = 26.0;
const LINE_GAP: f32 = 8.0;
const FACTS_H: f32 = 24.0;
const CHOICES_GAP: f32 = 24.0;
const CHOICE_H: f32 = 48.0;
const CHOICE_GAP: f32 = 4.0;
const ACTION_H: f32 = 48.0;

/// The page at a window size: `packs` the campaigns of each pack in order, `missions` rows in the middle, the left list
/// scrolled `scroll[0]` points down and the missions `scroll[1]` (each held to its list's length)
pub fn layout(size: [f32; 2], packs: &[usize], missions: usize, scroll: [f32; 2]) -> Layout {
    let u = lay::unit(size);
    let b = wide_box(size);
    let m = MARGIN * u;
    let top = TOP * u;
    let foot = shared(size).body.bottom();

    // Left: the packs' headings and rows down the column, scrolled in a window that ends where NEW and DELETE need it to
    let lx = b.x + m;
    let lw = LEFT_W * u;
    let mut y = 0.0;
    let mut spans = Vec::new();
    for (k, n) in packs.iter().enumerate() {
        if k > 0 {
            y += PACK_GAP * u;
        }
        let head = y;
        y += (HEAD_H + UNDER_HEAD) * u;
        let rows: Vec<f32> = (0..*n).map(|i| y + i as f32 * (ROW + ROW_GAP) * u).collect();
        let empty = (*n == 0).then_some(y);
        y += if *n == 0 { EMPTY_H * u } else { *n as f32 * (ROW + ROW_GAP) * u - ROW_GAP * u };
        spans.push((head, rows, empty));
    }
    let content = y;
    let prompts_h = (PROMPTS_GAP + PROMPT_ROW + PROMPT_GAP + PROMPT_ROW) * u;
    let room = (foot - top - prompts_h).max(0.0);
    let window = content.min(room);
    let scrolls = content > room;
    let left_list = R::new(lx, top, lw, window);
    let rows_w = if scrolls { lw - (BAR_GAP + BAR_W) * u } else { lw };
    let left_bar = if scrolls { R::new(lx + lw - BAR_W * u, top, BAR_W * u, window) } else { R::new(lx + lw, top, 0.0, window) };
    let shift = top - scroll[0].clamp(0.0, (content - window).max(0.0));
    let mut heads = Vec::new();
    let mut rows = Vec::new();
    let mut empties = Vec::new();
    for (head, rs, empty) in spans {
        heads.push(R::new(lx, shift + head, rows_w, HEAD_H * u));
        rows.extend(rs.into_iter().map(|r| R::new(lx, shift + r, rows_w, ROW * u)));
        empties.push(empty.map(|e| R::new(lx, shift + e, rows_w, EMPTY_H * u)));
    }
    let new = R::new(lx, left_list.bottom() + PROMPTS_GAP * u, lw, PROMPT_ROW * u);
    let delete = R::new(lx, new.bottom() + PROMPT_GAP * u, lw, PROMPT_ROW * u);

    // Middle: the heading line, then the rows down to the body's foot with the scroll bar right of them
    let mx = b.x + MID_X * u;
    let mid_head = R::new(mx, top, MID_W * u, MID_HEAD_H * u);
    let list_y = mid_head.bottom() + MID_GAP * u;
    let list_w = (MID_W - BAR_GAP - BAR_W) * u;
    let list = R::new(mx, list_y, list_w, (foot - list_y).max(0.0));
    let pitch = (ROW + ROW_GAP) * u;
    let total = (missions as f32 * pitch - ROW_GAP * u).max(0.0);
    let scrolled = scroll[1].clamp(0.0, (total - list.h).max(0.0));
    let mission_rows = (0..missions).map(|k| R::new(mx, list.y + k as f32 * pitch - scrolled, list_w, ROW * u)).collect();
    let bar = R::new(list.right() + BAR_GAP * u, list.y, BAR_W * u, list.h);

    // Right: the picture, the title and facts lines, the choices, the action row on the body's foot
    let rx = b.x + RIGHT_X * u;
    let rw = (b.right() - m - rx).max(0.0);
    let picture = R::new(rx, top, rw, PICTURE_H * u);
    let title = R::new(rx, picture.bottom() + PICTURE_GAP * u, rw, TITLE_H * u);
    let facts = R::new(rx, title.bottom() + LINE_GAP * u, rw, FACTS_H * u);
    let first = facts.bottom() + CHOICES_GAP * u;
    let choices = std::array::from_fn(|k| R::new(rx, first + k as f32 * (CHOICE_H + CHOICE_GAP) * u, rw, CHOICE_H * u));
    let action = R::new(rx, foot - ACTION_H * u, rw, ACTION_H * u);

    Layout {
        u,
        header: R::new(0.0, 0.0, size[0], lay::page_grid(size).header.h),
        left_list,
        left_bar,
        heads,
        rows,
        empties,
        new,
        delete,
        mid_head,
        list,
        missions: mission_rows,
        bar,
        picture,
        title,
        facts,
        choices,
        action,
    }
}

// ---------------------------------------------------------------------------- the choices and their rule

/// The game's campaign choices for a reached mission, in the list's order
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Choice {
    #[default]
    Resume,
    Practice,
    LoneWolf,
    Hunt,
    ViewResults,
    Branch,
}

impl Choice {
    /// The string table's key of its words, and of its tooltip line
    pub fn key(self) -> &'static str {
        match self {
            Choice::Resume => "SPM_RESUME_CAMPAIGN",
            Choice::Practice => "SPM_PRACTICE_MISSION",
            Choice::LoneWolf => "SPM_LONE_WOLF",
            Choice::Hunt => "SPM_TERRORIST_HUNT",
            Choice::ViewResults => "SPM_VIEW_RESULTS",
            Choice::Branch => "SPM_BRANCH_CAMPAIGN",
        }
    }

    pub fn tip_key(self) -> String {
        format!("{}_TT", self.key())
    }
}

/// The choices the list shows: RESUME, PRACTICE MISSION, LONE WOLF, TERRORIST HUNT, VIEW MISSION RESULTS, BRANCH
/// CAMPAIGN; LONE WOLF and TERRORIST HUNT only when the game shows them (`lone_wolf_hunt`)
pub fn shown(lone_wolf_hunt: bool) -> Vec<Choice> {
    let all = [Choice::Resume, Choice::Practice, Choice::LoneWolf, Choice::Hunt, Choice::ViewResults, Choice::Branch];
    all.into_iter().filter(|c| lone_wolf_hunt || !matches!(c, Choice::LoneWolf | Choice::Hunt)).collect()
}

/// Whether the game's rule for the mission (`r`) has the choice on (VIEW MISSION RESULTS also waits for the launcher's
/// RESULTS page)
pub fn enabled(c: Choice, r: Rights) -> bool {
    match c {
        Choice::Resume => r.resume,
        Choice::Practice => r.practice,
        Choice::LoneWolf | Choice::Hunt => r.lone_wolf_hunt,
        Choice::ViewResults => r.older && RESULTS_PAGE_BUILT,
        Choice::Branch => r.older,
    }
}

/// The launcher's RESULTS page, which VIEW MISSION RESULTS opens on a mission's saved results, is not built yet
const RESULTS_PAGE_BUILT: bool = false;
pub const RESULTS_NOTE: &str = "Results page comes with the RESULTS step";

/// Why a choice is off for the mission (`r`): VIEW MISSION RESULTS the game allows waits for the RESULTS page; the rest
/// are for a mission already played
pub fn off_note(c: Choice, r: Rights) -> &'static str {
    if c == Choice::ViewResults && r.older && !RESULTS_PAGE_BUILT {
        RESULTS_NOTE
    } else {
        OFF_NOTE
    }
}

/// The choice the focus starts on for a mission: the first one on, else RESUME
pub fn first_on(shown: &[Choice], r: Rights) -> Choice {
    shown.iter().copied().find(|c| enabled(*c, r)).unwrap_or_default()
}

/// The game's rule for the mission row `at` of the campaign `c`: none for a mission it has not reached; else by the row's
/// place among the reached ones (`campaign_save::rights`)
pub fn row_rights(c: &Campaign, at: usize) -> Rights {
    let Some(m) = c.missions.get(at) else { return Rights::default() };
    if !m.reached {
        return Rights::default();
    }
    let row = c.missions[..at].iter().filter(|m| m.reached).count();
    rights(row, c.reached, c.total, PRACTICE_OFF)
}

/// The mission RESUME plays: the newest one reached, else the list's first
pub fn newest_or_first(c: &Campaign) -> usize {
    c.missions.iter().position(|m| m.newest).unwrap_or(0)
}

/// The Black Ops program never turns PRACTICE off, and its campaign screen never shows LONE WOLF and TERRORIST HUNT
const PRACTICE_OFF: bool = false;
pub const LONE_WOLF_HUNT_SHOWN: bool = false;

// ---------------------------------------------------------------------------- the focus and its moves

/// Where the focus is: the left column (a campaign, NEW or DELETE), the missions, the choices
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Campaigns,
    Missions,
    Choices,
}

/// The left list's row the list follows in `zone`, with the focus on `left` and the campaign `campaign` chosen of `n`
pub fn follow_row(zone: Zone, left: usize, campaign: usize, n: usize) -> Option<usize> {
    match zone {
        // On DELETE the row it removes is kept in view
        Zone::Campaigns if left == n + 1 => Some(campaign),
        Zone::Campaigns => Some(left),
        _ => None,
    }
}

/// The page's own state, kept while the launcher runs
#[derive(Default)]
pub struct State {
    pub zone: Zone,
    /// The left column's item with the focus: a campaign (all packs' in one run), then NEW, then DELETE
    pub left: usize,
    /// The pack NEW makes its campaign in, when chosen on NEW itself (else the chosen campaign's pack)
    pub new_pack: Option<String>,
    /// The campaign chosen, its mission chosen (its row in the list), the choice with the focus
    pub campaign: usize,
    pub mission: usize,
    pub choice: Choice,
    /// How far the left list and the missions are scrolled, and whether they follow the focus in the next draw
    pub scroll: [f32; 2],
    pub follow: bool,
    /// The chosen mission's pictures in turn
    pub preview: Preview,
    /// The last choice used (RESUME goes into the flow; the others' steps come with the name entry and RESULTS)
    pub used: Option<Choice>,
    /// The name entry NEW or BRANCH opened, over the page, and where the last frame drew its parts
    pub entry: Option<NameEntry>,
    pub entry_rects: Option<EntryLayout>,
    /// Where the last frame drew NEW, DELETE, the primary action, each choice, each mission row and each campaign row
    pub new_rect: Option<Rect>,
    pub delete_rect: Option<Rect>,
    pub primary_rect: Option<Rect>,
    pub choice_rects: Vec<(Choice, Rect)>,
    pub mission_rects: Vec<Rect>,
    pub campaign_rects: Vec<Rect>,
    /// The packs' data paths, the missions' briefings and the pictures read (by pack)
    dps: HashMap<String, DataPath>,
    briefs: HashMap<(String, String), Option<Briefing>>,
    wells: HashMap<(String, String), Option<Rc<WellPicture>>>,
}

/// What an action on the page asks of the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Home,
    New,
    Delete,
    Use(Choice),
    /// Y: the newest mission on rr's planning screen
    Plan,
    Options,
    /// Left (false) or right (true) on NEW: the pack it makes the campaign in
    NewPack(bool),
}

impl State {
    /// The campaign `k` of `all` chosen: its newest mission, the first choice on for it
    pub fn choose_campaign(&mut self, k: usize, all: &[&Campaign], shown: &[Choice]) {
        self.campaign = k;
        self.left = k;
        self.new_pack = None;
        let Some(c) = all.get(k) else { return };
        self.choose_mission(newest_or_first(c), c, shown);
    }

    /// The mission row `at` of `c` chosen, the first choice on for it with the focus
    pub fn choose_mission(&mut self, at: usize, c: &Campaign, shown: &[Choice]) {
        self.mission = at.min(c.missions.len().saturating_sub(1));
        self.choice = first_on(shown, row_rights(c, self.mission));
        self.follow = true;
    }

    /// The page opened on `all`: the last campaign listed (over every pack) that reached a mission, its newest mission
    /// and RESUME; with none, NEW. A launcher rule: the page lists every pack at once
    pub fn open(&mut self, all: &[&Campaign], shown: &[Choice]) {
        self.zone = Zone::Campaigns;
        self.used = None;
        self.scroll = [0.0; 2];
        let Some(k) = all.iter().rposition(|c| c.missions.iter().any(|m| m.newest)).or(if all.is_empty() { None } else { Some(0) }) else {
            self.left = 0;
            self.campaign = 0;
            return;
        };
        self.choose_campaign(k, all, shown);
        if shown.iter().any(|c| enabled(*c, row_rights(all[k], self.mission))) {
            self.zone = Zone::Choices;
        }
    }

    /// The campaign chosen and the game's rule for its mission chosen
    fn rights_now(&self, all: &[&Campaign]) -> Rights {
        all.get(self.campaign).map_or(Rights::default(), |c| row_rights(c, self.mission))
    }

    /// One action of the pad or the keys on `all` (the campaigns of every pack in one run) with `shown` choices
    pub fn act(&mut self, a: Action, all: &[&Campaign], shown: &[Choice]) -> Out {
        let n = all.len();
        let r = self.rights_now(all);
        let on: Vec<Choice> = shown.iter().copied().filter(|c| enabled(*c, r)).collect();
        match (self.zone, a) {
            (Zone::Choices, Action::Back) => self.zone = Zone::Missions,
            (_, Action::Back) => return Out::Home,
            (_, Action::X) => return Out::New,
            (_, Action::Y) => return if r.resume { Out::Plan } else { Out::Stay },
            (_, Action::Options) => return Out::Options,
            (Zone::Campaigns, Action::Move(Dir::Up)) => {
                self.left = self.left.saturating_sub(1);
                if self.left < n {
                    self.choose_campaign(self.left, all, shown);
                }
                self.follow = true;
            }
            (Zone::Campaigns, Action::Move(Dir::Down)) => {
                self.left = (self.left + 1).min(n + 1);
                if self.left < n {
                    self.choose_campaign(self.left, all, shown);
                }
                self.follow = true;
            }
            // On DELETE, left and right choose the campaign it deletes (round the list), the focus staying on DELETE
            (Zone::Campaigns, Action::Move(d @ (Dir::Left | Dir::Right))) if self.left == n + 1 && n > 0 => {
                let k = if d == Dir::Left { (self.campaign + n - 1) % n } else { (self.campaign + 1) % n };
                self.choose_campaign(k, all, shown);
                self.left = n + 1;
            }
            // On NEW, left and right choose the pack it makes the campaign in, the focus staying on NEW
            (Zone::Campaigns, Action::Move(d @ (Dir::Left | Dir::Right))) if self.left == n => return Out::NewPack(d == Dir::Right),
            (Zone::Campaigns, Action::Move(Dir::Right)) if n > 0 => self.zone = Zone::Missions,
            (Zone::Campaigns, Action::Confirm) => {
                if self.left < n {
                    self.zone = Zone::Missions;
                } else if self.left == n {
                    return Out::New;
                } else {
                    return Out::Delete;
                }
            }
            (Zone::Missions, Action::Move(d @ (Dir::Up | Dir::Down))) => {
                if let Some(c) = all.get(self.campaign) {
                    let at = if d == Dir::Up { self.mission.saturating_sub(1) } else { self.mission + 1 };
                    self.choose_mission(at, c, shown);
                }
            }
            (Zone::Missions, Action::Move(Dir::Left)) => {
                self.zone = Zone::Campaigns;
                self.left = self.campaign;
            }
            (Zone::Missions, Action::Move(Dir::Right) | Action::Confirm) => {
                if let Some(c) = on.first() {
                    self.zone = Zone::Choices;
                    if !on.contains(&self.choice) {
                        self.choice = *c;
                    }
                }
            }
            (Zone::Choices, Action::Move(d @ (Dir::Up | Dir::Down))) => {
                if let Some(at) = on.iter().position(|c| *c == self.choice) {
                    let next = if d == Dir::Up { at.saturating_sub(1) } else { (at + 1).min(on.len() - 1) };
                    self.choice = on[next];
                } else if let Some(c) = on.first() {
                    self.choice = *c;
                }
            }
            (Zone::Choices, Action::Move(Dir::Left)) => self.zone = Zone::Missions,
            (Zone::Choices, Action::Confirm) if enabled(self.choice, r) => return Out::Use(self.choice),
            _ => {}
        }
        Out::Stay
    }
}

// ---------------------------------------------------------------------------- the page on the launcher

/// Every pack's campaigns in one run, in the packs' order
pub fn flat(packs: &[(String, Vec<Campaign>)]) -> Vec<&Campaign> {
    packs.iter().flat_map(|(_, cs)| cs.iter()).collect()
}

/// How far a list scrolled `scroll` moves to show the item `top` (from the list's top) `h` high in a `window`
fn keep_in(scroll: f32, top: f32, h: f32, window: f32) -> f32 {
    if top < scroll {
        top
    } else if top + h > scroll + window {
        top + h - window
    } else {
        scroll
    }
}

/// "PRACTICE SELECTED MISSION" -> "Practice selected mission"
fn sentence(text: &str) -> String {
    let lower = text.to_lowercase();
    let mut c = lower.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The name a mission row goes by: its map's name, else its file's
fn map_of(m: &MissionRow) -> String {
    if m.name.map.is_empty() {
        std::path::Path::new(&m.file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        m.name.map.clone()
    }
}

/// The `--proof` word that opens the page on the campaign's older reached mission (for the headless picture)
pub const OLDER_PROOF: &str = "older";
/// The `--proof` word that opens NEW's name entry, and the name typed in it
pub const ENTRY_PROOF: &str = "new";
const PROOF_NAME: &str = "BRAVO TEAM";

/// The game's words sizes: the tabs' word, a row's name, a small word, the title
const TAB_TEXT: u32 = 18;
pub(super) const NAME_TEXT: u32 = 16;
pub(super) const SMALL_TEXT: u32 = 12;
const BIG_TEXT: u32 = 22;
/// Body sizes: a row's count, a choice's tooltip line, the facts and notes
const COUNT_BODY: f32 = 14.0;
const TIP_BODY: f32 = 13.0;
pub(super) const NOTE_BODY: f32 = 15.0;
/// Inside a row: the words' room from its left, the second line's top, a choice's tooltip line's top, the chosen row's
/// accent foot, a small gap; the header's title foot
pub(super) const ROW_PAD: f32 = 16.0;
const SECOND_Y: f32 = 38.0;
const TIP_Y: f32 = 26.0;
const FOOT: f32 = 4.0;
pub(super) const GAP: f32 = 8.0;
/// The medals at twice their size, as the mission page draws them
const MEDAL_SCALE: f32 = 2.0;
/// A mission not reached: its picture greyed in the list and on the card
const ROW_GREY: f32 = 0.5;
const PICTURE_GREY: f32 = 0.6;
/// The shade under the LOCKED tag and the picture's caption
const TAG_SHADE: u8 = 200;
const CAPTION_SHADE: u8 = 170;

const HOME_WORD: &str = "HOME";
/// Why nothing is made or deleted with no user data folder to keep campaigns in
const NO_USER_FOLDER: &str = "No user data folder to keep campaigns in";
const NONE_YET: &str = "No campaign yet";
/// Why DELETE is off for the install's own campaign
pub const SHIPPED_NOTE: &str = "Stock campaign";
const OFF_NOTE: &str = "For a mission already played";
const NEXT_WORD: &str = "NEXT: BRIEFING";
/// A player's own campaign as a headless picture names it: never his own words
const PROOF_OWN_NAME: &str = "OWN CAMPAIGN";
const PLANNING_WORD: &str = "Resume in the game's planning";
const MISSIONS_WORD: &str = "Missions";
const NEXT_TAG: &str = "NEXT";
const LOCKED_TAG: &str = "LOCKED";
pub(super) const DIFFICULTY_KEYS: [&str; 3] = ["SPM_RECRUIT", "SPM_VETERAN", "SPM_ELITE"];

impl super::Launcher {
    /// The campaign chosen and its mission chosen
    pub(super) fn campaign_chosen(&self) -> Option<(&Campaign, &MissionRow)> {
        let c = *flat(&self.campaign_packs).get(self.campaign.campaign)?;
        Some((c, c.missions.get(self.campaign.mission)?))
    }

    /// The choices the list shows for the mission chosen, each with whether it is on
    pub(super) fn campaign_choices(&self) -> Vec<(Choice, bool)> {
        let all = flat(&self.campaign_packs);
        let r = all.get(self.campaign.campaign).map_or(Rights::default(), |c| row_rights(c, self.campaign.mission));
        shown(LONE_WOLF_HUNT_SHOWN).into_iter().map(|c| (c, enabled(c, r))).collect()
    }

    /// Reads the install's campaign packs and their campaigns again, and puts the focus where the page opens
    pub(super) fn campaign_read(&mut self) {
        let user = self.user.clone().unwrap_or_default();
        self.campaign_packs = super::campaign::load(&self.root, &user, &self.strings);
        let all = flat(&self.campaign_packs);
        self.campaign.open(&all, &shown(LONE_WOLF_HUNT_SHOWN));
    }

    /// The line the page shows under its choices: why the last thing asked of it did not happen
    pub(super) fn campaign_note(&self) -> Option<String> {
        self.last.clone().filter(|_| self.last_alert)
    }

    /// A campaign's name as the page shows it
    pub(super) fn campaign_shown_name(&self, c: &Campaign) -> String {
        // A headless picture shows the shipped campaigns' names only
        if self.screenshot.is_some() && !c.shipped { PROOF_OWN_NAME.to_string() } else { c.name.clone() }
    }

    /// The campaign of `pack` in `folder` chosen again after its mission `mission` was played: its newest mission when it
    /// reached one past `mission`, else `mission`; nothing when it is gone
    pub(super) fn campaign_reselect(&mut self, pack: &str, folder: &str, mission: &str) {
        let shown = shown(LONE_WOLF_HUNT_SHOWN);
        let all = flat(&self.campaign_packs);
        let Some(k) = all.iter().position(|c| c.pack == pack && c.folder.eq_ignore_ascii_case(folder)) else { return };
        self.campaign.choose_campaign(k, &all, &shown);
        let c = all[k];
        let played = c.missions.iter().position(|m| m.file.eq_ignore_ascii_case(mission));
        if let Some(at) = played.filter(|at| newest_or_first(c) <= *at) {
            self.campaign.choose_mission(at, c, &shown);
        }
    }

    /// A difficulty's word (0, 1, 2: RECRUIT, VETERAN, ELITE) as the string table has it
    pub(super) fn campaign_difficulty(&self, d: u32) -> String {
        DIFFICULTY_KEYS.get(d as usize).map(|k| self.word(k)).unwrap_or_default()
    }

    /// A pack's data path (its own mods on), read once
    pub(super) fn campaign_dp(&mut self, pack: &str) -> DataPath {
        let root = self.root.clone();
        let disable_default = self.dp.disable_default;
        self.campaign.dps.entry(pack.to_string()).or_insert_with(|| {
            let mut dp = DataPath::made_for(&root, Play::Campaign(pack));
            dp.disable_default = disable_default;
            dp
        }).clone()
    }

    /// The mods changed: the packs' files are looked for again
    pub(super) fn campaign_forget_files(&mut self) {
        self.campaign.dps.clear();
        self.campaign.briefs.clear();
        self.campaign.wells.clear();
    }

    /// A campaign mission's briefing (`brf` its briefing file), read once
    fn campaign_brief(&mut self, pack: &str, brf: &str) -> Option<Briefing> {
        let key = (pack.to_string(), brf.to_string());
        if !self.campaign.briefs.contains_key(&key) {
            let dp = self.campaign_dp(pack);
            let stem = std::path::Path::new(brf).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            // The list shows the briefing's place, date, time and pictures, which no difficulty changes
            let b = briefing::load(&dp, &self.strings, &stem, crate::mission::Difficulty::default(), &[]);
            self.campaign.briefs.insert(key.clone(), b);
        }
        self.campaign.briefs.get(&key).cloned().flatten()
    }

    /// A picture of a pack as a well, read once
    fn campaign_well(&mut self, pack: &str, name: &str) -> Option<Rc<WellPicture>> {
        let key = (pack.to_string(), name.to_string());
        if !self.campaign.wells.contains_key(&key) {
            let dp = self.campaign_dp(pack);
            let w = briefing::picture_rgba(&dp, name).map(|(w, h, px)| Rc::new(WellPicture::new(name, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px))));
            self.campaign.wells.insert(key.clone(), w);
        }
        self.campaign.wells.get(&key).cloned().flatten()
    }

    /// Starts rr on a `--shell-return` state of its campaign screen (one start at a time)
    fn campaign_start(&mut self, ctx: &egui::Context, state: String) {
        if self.running.is_some() {
            return;
        }
        let spec = LaunchSpec { shell_return: Some(state), game_dir: self.game_dir.clone(), fullscreen: self.options.fullscreen, exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats, ..Default::default() };
        self.launch(ctx, spec, None, None);
    }

    /// The CAMPAIGN page: its pad, keys and mouse, then its draw, then what they ask
    pub(super) fn campaign_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let mut acts = pad;
        let typing = super::ops_gear::typing(ctx);
        if !typing && !self.typed_before {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        // The name entry over the page has the frame's actions; in its box the arrows still move its focus
        let entry_up = self.campaign.entry.is_some();
        if entry_up && typing {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)).into_iter().filter(|a| matches!(a, Action::Move(Dir::Up | Dir::Down))));
        }
        let shown = shown(LONE_WOLF_HUNT_SHOWN);
        // The headless picture of an older mission: the one reached before the newest, its choices focused
        if self.state_proof.as_deref() == Some(OLDER_PROOF) {
            self.state_proof = None;
            let all = flat(&self.campaign_packs);
            if let Some(c) = all.get(self.campaign.campaign) {
                if let Some(at) = c.missions[..newest_or_first(c)].iter().rposition(|m| m.reached) {
                    self.campaign.choose_mission(at, c, &shown);
                    self.campaign.zone = Zone::Choices;
                }
            }
        }
        // The headless picture of the name entry: NEW's, a name typed
        if self.state_proof.as_deref() == Some(ENTRY_PROOF) {
            self.state_proof = None;
            self.campaign_new();
            if let Some(e) = self.campaign.entry.as_mut() {
                e.set_name(PROOF_NAME);
            }
        }
        let mut out = Out::Stay;
        let mut scroll_acts = Vec::new();
        if !entry_up {
            let all = flat(&self.campaign_packs);
            for a in acts.iter().copied() {
                if let Action::Scroll(_) = a {
                    scroll_acts.push(a);
                    continue;
                }
                let o = self.campaign.act(a, &all, &shown);
                if out == Out::Stay {
                    out = o;
                }
            }
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let size = ctx.content_rect().size();
        let size = [size.x, size.y];
        let now = ctx.input(|i| i.time);
        let (drawn, pressed) = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: ui.max_rect().min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                let drawn = self.campaign_draw(ui, &ink, &mut glyphs, set, size, &shown, &scroll_acts, now);
                let pressed = if entry_up { self.campaign_entry_frame(ui, &ink, &mut glyphs, set, &acts) } else { Press::Stay };
                (drawn, pressed)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        if out == Out::Stay && !entry_up {
            out = drawn;
        }
        self.campaign_ask_proof();
        // The pictures change on time: wake for the next one and while one fades
        ctx.request_repaint_after(std::time::Duration::from_millis(REPAINT_MS));
        match pressed {
            Press::Stay => {}
            Press::Cancel => {
                self.campaign.entry = None;
                super::ops_gear::release_focus(ctx);
            }
            Press::Enter => self.campaign_entry_enter(ctx),
        }
        match out {
            Out::Stay => {}
            Out::Home => self.go_back(),
            Out::Options => self.open_options(flow::FIRST_GROUP),
            Out::New => self.campaign_new(),
            Out::NewPack(right) => self.campaign_new_pack(right),
            Out::Delete => self.campaign_ask_delete(),
            Out::Plan => {
                if let Some((c, m)) = self.campaign_chosen() {
                    let state = format!("campaign:plan:{}:{}:{}", c.pack, c.folder, m.file);
                    self.campaign_start(ctx, state);
                }
            }
            Out::Use(choice) => {
                self.campaign.used = Some(choice);
                let Some((c, m)) = self.campaign_chosen().map(|(c, m)| (c.clone(), m.clone())) else { return };
                match choice {
                    Choice::Resume => self.campaign_resume(&c, &m),
                    // PRACTICE: rr practises the mission on its campaign screen's own path (which deletes the milestone
                    // plan first)
                    Choice::Practice => self.campaign_start(ctx, format!("campaign:practice:{}:{}:{}", c.pack, c.folder, m.file)),
                    Choice::Branch => self.campaign.entry = Some(NameEntry::branch(&c.pack, &c.folder, &m.file, c.difficulty)),
                    Choice::LoneWolf => self.campaign_custom(&c, &m, Mode::LoneWolf),
                    Choice::Hunt => self.campaign_custom(&c, &m, Mode::TerroristHunt),
                    // VIEW MISSION RESULTS comes with the RESULTS page (off until then)
                    Choice::ViewResults => {}
                }
            }
        }
    }

    /// RESUME: the launcher's flow for the campaign's mission `m` (BRIEFING when it is live, else OPERATORS), its roster
    /// the mission's save's as rr's planning offers it; a save that cannot be read enters nothing and says why
    pub(super) fn campaign_resume(&mut self, c: &Campaign, m: &MissionRow) {
        let user = self.user.clone().unwrap_or_default();
        let s = match super::super::campaign::session(&self.root, &user, c, m) {
            Ok(s) => s,
            Err(why) => {
                self.last = Some(why);
                self.last_alert = true;
                return;
            }
        };
        // Who is offered and how well, as rr's planning has it on entry: the save by roster place, the weeks since the
        // last mission over it, then the mission file's own roster modifiers
        let dp = self.campaign_dp(&s.pack);
        let (slots, _) = rp::slots(&dp);
        let saved = rp::by_position(&slots, &s.roster);
        let mods = dp.find(&format!("mission/{}", s.mission)).and_then(|p| std::fs::read(p).ok()).map(|b| {
            let text = String::from_utf8_lossy(&b);
            rp::Modifiers { weeks: rp::parse_weeks(&text), ..rp::parse_modifiers(&text).unwrap_or_default() }
        });
        // The roster and kit screens read the campaign pack's own set: its actors and kits, not the menus'
        self.campaign_gear(dp.clone());
        let og = self.gear();
        rp::start_state(&mut og.ops, Some(&saved), mods.as_ref());
        // The campaign's squad is made here: no man of another flow is carried in
        og.load_roster(Vec::new());
        let mark = og.revision;
        self.campaign_ask = Default::default();
        self.campaign_ask.mark = mark;
        self.campaign_session = Some(s);
        self.campaign_base = self.campaign_base_plan();
        self.go(Screen::Flow(Page::Briefing));
    }

    /// Leaving the campaign mission's flow: its roster states go, and the roster and kit screens have the custom missions'
    /// squad and kits again, as they were when the flow was entered
    pub(super) fn campaign_leave_flow(&mut self) {
        if self.campaign_session.take().is_some() {
            self.campaign_base = None;
            self.campaign_ask = Default::default();
            self.custom_gear_back();
            self.gear();
        }
    }

    /// The plan the flow's campaign mission starts from: the campaign's copy of the last one played, or the mission's own
    pub(super) fn campaign_base_plan(&mut self) -> Option<crate::plan::Plan> {
        let s = self.campaign_session.clone()?;
        let dp = self.campaign_dp(&s.pack);
        let user = self.user.clone().unwrap_or_default();
        let milestone = crate::campaign_save::SaveRoots::for_pack(&self.root, &s.pack, &user).user.join(&s.folder).join("mileston.pln");
        super::super::campaign::base_plan(&dp, &s.stem(), s.level(), &milestone)
    }

    /// The squad PLAY starts a campaign mission with: rr's state for the mission and the plan it plays (the mission's
    /// own, or the campaign's copy of the last one played, with the roster built on OPERATORS and GEAR)
    pub(super) fn campaign_squad(&mut self) -> Result<(LaunchSpec, super::Planned), String> {
        let s = self.campaign_session.clone().ok_or_else(|| "No campaign mission is chosen".to_string())?;
        let members = self.opsgear.as_ref().map(|og| og.plan.members.clone()).unwrap_or_default();
        let size = self.opsgear.as_ref().map_or(crate::plan::TEAM_SIZE, |og| og.team_size);
        let free = self.options.free_start.then(|| super::super::launch_plan::zones_for(&s.stem(), s.level()));
        let plan = super::super::campaign::squad_free(self.campaign_ask.chosen.clone().or_else(|| self.campaign_base_plan()), &members, size, free.as_deref())?;
        let data = self.data_dir().ok_or_else(|| "No folder to keep the squad's plan in".to_string())?;
        let spec = LaunchSpec {
            mission: s.stem(),
            difficulty: s.level(),
            // WATCH on the flow's pages starts the campaign mission in watch mode
            shell_return: Some(s.play_state(self.observe)),
            game_dir: self.game_dir.clone(),
            fullscreen: self.options.fullscreen,
            exit_after: self.options.return_to_launcher, results_stats: self.options.results_stats,
            ..Default::default()
        };
        Ok((spec, super::Planned { plan, data, doc: None, edit: None }))
    }

    /// PLAY in a campaign mission's flow: rr plays the mission from the squad's plan on its own campaign path (one start
    /// at a time)
    pub(super) fn play_campaign(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        match self.campaign_squad() {
            Ok((spec, planned)) => self.launch(ctx, spec, Some(planned), None),
            Err(why) => self.not_started(why),
        }
    }

    /// The header of a campaign mission's flow: the mission's name, the campaign and its place in it, the campaign's
    /// difficulty and medal, and the mission's default kits for a man added
    pub(super) fn campaign_header(&mut self, base: super::super::ops_gear::Header) -> super::super::ops_gear::Header {
        let Some(s) = self.campaign_session.clone() else { return base };
        let found = flat(&self.campaign_packs).into_iter().find(|c| c.pack == s.pack && c.folder.eq_ignore_ascii_case(&s.folder)).and_then(|c| {
            let at = c.missions.iter().position(|m| m.file.eq_ignore_ascii_case(&s.mission))?;
            Some((map_of(&c.missions[at]), format!("{}, mission {}", self.campaign_shown_name(c), at + 1)))
        });
        let (mission, mode) = found.unwrap_or_else(|| (s.stem(), String::new()));
        super::super::ops_gear::Header {
            mission,
            mode,
            difficulty: self.campaign_difficulty(s.difficulty),
            medal_row: Some(crate::shell::rewards::difficulty_row(s.difficulty.min(2) as usize)),
            kit_type: None,
            campaign_kits: Some(s.kits.clone()),
            ..base
        }
    }

    /// The pack NEW makes its campaign in: the one chosen on NEW, else the chosen campaign's, else the first pack
    pub(super) fn campaign_new_target(&self) -> Option<String> {
        self.campaign.new_pack.clone().filter(|p| self.campaign_packs.iter().any(|(q, _)| q == p))
            .or_else(|| flat(&self.campaign_packs).get(self.campaign.campaign).map(|c| c.pack.clone()))
            .or_else(|| self.campaign_packs.first().map(|(p, _)| p.clone()))
    }

    /// Left or right on NEW: the next pack (round the list) is the one NEW makes its campaign in
    fn campaign_new_pack(&mut self, right: bool) {
        let n = self.campaign_packs.len();
        if n == 0 {
            return;
        }
        let at = self.campaign_new_target().and_then(|p| self.campaign_packs.iter().position(|(q, _)| *q == p)).unwrap_or(0);
        let next = if right { (at + 1) % n } else { (at + n - 1) % n };
        self.campaign.new_pack = Some(self.campaign_packs[next].0.clone());
    }

    /// NEW: the name entry, for the pack `campaign_new_target` names; nothing without a campaign pack
    fn campaign_new(&mut self) {
        if let Some(p) = self.campaign_new_target() {
            self.campaign.entry = Some(NameEntry::new(&p));
        }
    }

    /// Whether DELETE is off for the campaign chosen because it is the install's own: why
    pub(super) fn campaign_delete_note(&self) -> Option<&'static str> {
        flat(&self.campaign_packs).get(self.campaign.campaign).filter(|c| c.shipped).map(|_| SHIPPED_NOTE)
    }

    /// Whether DELETE is on: a campaign is chosen and it is the player's own
    fn campaign_can_delete(&self) -> bool {
        flat(&self.campaign_packs).get(self.campaign.campaign).is_some_and(|c| !c.shipped)
    }

    /// DELETE: the game's question, for the player's own campaign chosen
    fn campaign_ask_delete(&mut self) {
        if !self.campaign_can_delete() {
            return;
        }
        if let Some(c) = flat(&self.campaign_packs).get(self.campaign.campaign).copied().cloned() {
            let named = format!("{} ({}, {})", self.campaign_shown_name(&c), self.campaign_difficulty(c.difficulty), c.pack);
            self.prompt = Some(Ask::DeleteCampaign { pack: c.pack.clone(), folder: c.folder.clone(), stem: c.stem.clone(), name: c.name.clone(), named });
            self.prompt_at = self.frames;
        }
    }

    /// The pack's save area in the user data folder and the install; None when there is no user data folder to write in
    fn campaign_roots(&self, pack: &str) -> Option<SaveRoots> {
        Some(SaveRoots::for_pack(&self.root, pack, self.user.as_deref()?))
    }

    /// The delete question answered YES: the campaign asked about (its record's file, folder and name all as they were)
    /// goes, its file and folder; the campaigns are read again; with none left in its pack, NEW has the focus, on that pack
    pub(super) fn campaign_delete(&mut self, pack: &str, folder: &str, stem: &str, name: &str) {
        let Some(roots) = self.campaign_roots(pack) else {
            self.last = Some(NO_USER_FOLDER.to_string());
            return;
        };
        let same = |k: &save::Campaign| k.stem == stem && k.record.folder.eq_ignore_ascii_case(folder) && k.record.name == name;
        match save::list_campaigns(&roots).into_iter().find(same) {
            Some(k) => {
                if let Err(e) = save::delete_campaign(&roots, &k) {
                    self.last = Some(format!("Could not delete the campaign: {e}"));
                }
            }
            None => self.last = Some("The campaign changed since DELETE was asked: nothing was deleted".to_string()),
        }
        self.campaign_read();
        if self.campaign_packs.iter().any(|(p, cs)| p == pack && cs.is_empty()) {
            self.campaign.zone = Zone::Campaigns;
            self.campaign.left = flat(&self.campaign_packs).len();
            self.campaign.new_pack = Some(pack.to_string());
            self.campaign.follow = true;
        }
    }

    /// ENTER in the name entry: nothing for a refused name, the notice for a taken one; a campaign made is chosen, on
    /// its mission; a new one turns the game's three questions on again and goes into the flow on its first mission,
    /// as the game goes into its planning; a branch stays on the page for RESUME
    fn campaign_entry_enter(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.campaign.entry.take() else { return };
        let Some(roots) = self.campaign_roots(&e.pack) else {
            e.failed = Some(NO_USER_FOLDER.to_string());
            self.campaign.entry = Some(e);
            return;
        };
        let dp = self.campaign_dp(&e.pack);
        let list = super::campaign::mission_files(&self.root, &e.pack);
        match e.enter(&roots, &list, &dp) {
            Outcome::Made { folder, mission } => {
                super::ops_gear::release_focus(ctx);
                let branch = e.branch_of.is_some();
                if !branch {
                    self.campaign_questions_on();
                }
                self.campaign_read();
                let shown = shown(LONE_WOLF_HUNT_SHOWN);
                let all = flat(&self.campaign_packs);
                let Some(k) = all.iter().position(|c| c.pack == e.pack && c.folder == folder) else { return };
                self.campaign.choose_campaign(k, &all, &shown);
                self.campaign.choose_mission(mission, all[k], &shown);
                self.campaign.zone = Zone::Choices;
                if !branch {
                    let (c, m) = (all[k].clone(), all[k].missions.get(mission).cloned());
                    if let Some(m) = m {
                        self.campaign_resume(&c, &m);
                    }
                }
            }
            Outcome::Refused | Outcome::Taken | Outcome::Failed(_) => self.campaign.entry = Some(e),
        }
    }

    /// NEW turns the game's three questions on again (rr reads them at its next start)
    fn campaign_questions_on(&mut self) {
        let Ok(path) = self.config.clone() else { return };
        let pairs: Vec<(&str, &str)> = crate::shell::campaign_ui::NEW_TURNS_ON.iter().map(|c| (*c, "1")).collect();
        if let Err(e) = crate::config::set_values(&path, &pairs) {
            self.last = Some(e);
        }
    }

    /// LONE WOLF or TERRORIST HUNT (shown only by a game that shows them): the flow's MISSION page on the custom mission
    /// of that type on the campaign mission's map
    fn campaign_custom(&mut self, c: &Campaign, m: &MissionRow, mode: Mode) {
        let exe = crate::exe_tables::for_root(&self.root);
        let Some(ext) = Mode::CUSTOM.iter().position(|x| *x == mode).and_then(|i| exe.mission_types().get(i).map(|t| t.ext.to_ascii_lowercase())) else { return };
        let ids: Vec<String> = self.catalog.of(mode).iter().map(|r| r.id.clone()).collect();
        let dp = self.campaign_dp(&c.pack);
        if let Some(id) = super::campaign::on_same_map(&dp, &m.file, &ext, &ids) {
            // A man added there takes the campaign mission's own default kits (its mission.lst record), as the
            // campaign's planning gives them, not the custom mission's
            let kits = crate::gamedata::campaign_list(&self.root, &c.pack).and_then(|p| std::fs::read(p).ok()).and_then(|b| super::campaign::mission_kits(&String::from_utf8_lossy(&b), &m.file)).unwrap_or_default();
            self.hunt_kits = (!kits.is_empty()).then(|| super::HuntKits { id: id.clone(), mode, kits });
            self.mode = mode;
            self.go_to(&id);
            self.go(Screen::Flow(Page::Mission));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn campaign_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, size: [f32; 2], shown: &[Choice], scroll_acts: &[Action], now: f64) -> Out {
        let cx = ink.cx;
        let ctx = cx.ctx.clone();
        let u = cx.u;
        let mut out = Out::Stay;
        let packs = self.campaign_packs.clone();
        let all = flat(&packs);
        let counts: Vec<usize> = packs.iter().map(|(_, cs)| cs.len()).collect();
        let n = all.len();
        let chosen = all.get(self.campaign.campaign).copied();
        let missions = chosen.map_or(0, |c| c.missions.len());

        // The lists follow the focus after a move, and scroll with the wheel, the right stick and their bars
        let probe = layout(size, &counts, missions, [0.0, 0.0]);
        let left_content = probe.heads.iter().chain(probe.rows.iter()).chain(probe.empties.iter().flatten()).map(|r| r.bottom()).fold(probe.left_list.y, f32::max) - probe.left_list.y;
        let pitch = (ROW + ROW_GAP) * u;
        if std::mem::take(&mut self.campaign.follow) {
            if let Some(at) = follow_row(self.campaign.zone, self.campaign.left, self.campaign.campaign, n) {
                if let Some(r) = probe.rows.get(at) {
                    self.campaign.scroll[0] = keep_in(self.campaign.scroll[0], r.y - probe.left_list.y, r.h, probe.left_list.h);
                }
            }
            self.campaign.scroll[1] = follow(self.campaign.scroll[1], self.campaign.mission, pitch, ROW * u, probe.list.h);
        }
        let mut top = self.campaign.scroll[0];
        widgets::scrollbar(ink, ui, egui::Id::new("campaign-left-bar"), cx.rect(&probe.left_list), cx.rect(&probe.left_bar), probe.left_list.h, left_content, &mut top, &[]);
        self.campaign.scroll[0] = top;
        let mut top = self.campaign.scroll[1];
        let total = (missions as f32 * pitch - ROW_GAP * u).max(0.0);
        widgets::scrollbar(ink, ui, egui::Id::new("campaign-missions-bar"), cx.rect(&probe.list), cx.rect(&probe.bar), probe.list.h, total, &mut top, scroll_acts);
        self.campaign.scroll[1] = top;
        let l = layout(size, &counts, missions, self.campaign.scroll);

        // ---- the header: HOME, the page's word, the mission block at the right margin
        let band = cx.rect(&l.header);
        ink.fill(band, PANEL);
        cx.p.hline(band.x_range(), band.bottom(), Stroke::new(1.0, LINE));
        let word = self.word("MMW_SINGLE_PLAYER");
        let hl = lay::header(size, &[ink.text_w(TAB_TEXT, &word)], ink.text_w(TAB_TEXT, HOME_WORD), [0.0, 0.0]);
        let word_y = |r: Rect, listed: u32| r.center().y - ink.face.height(&ctx, listed, u) / 2.0;
        let crumb = cx.rect(&hl.crumb);
        let resp = ui.interact(crumb, egui::Id::new("campaign-crumb"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ink.say(TAB_TEXT, Pos2::new(crumb.left(), word_y(crumb, TAB_TEXT)), Align::Min, HOME_WORD, if resp.hovered() { TEXT } else { DIM });
        if resp.clicked() {
            out = Out::Home;
        }
        ink.fill(cx.rect(&hl.divider), LINE);
        if let Some(t) = hl.tabs.first().map(|r| cx.rect(r)) {
            ink.say(TAB_TEXT, Pos2::new(t.left(), word_y(t, TAB_TEXT)), Align::Min, &word, TEXT);
            ink.fill(Rect::from_min_max(Pos2::new(t.left(), t.bottom() - FOOT * u), t.right_bottom()), ACCENT);
        }
        if let Some(c) = chosen {
            let at = newest_or_first(c);
            let one = lay::block_one_line(u);
            let name_size = if one { SMALL_TEXT } else { NAME_TEXT };
            let most = lay::BLOCK_TEXT_MOST * u;
            let name = c.missions.get(at).map(|m| lay::fit(&map_of(m).to_uppercase(), most, |t| ink.text_w(name_size, t))).unwrap_or_default();
            let kind = lay::fit(&format!("{}, mission {}", self.campaign_shown_name(c), at + 1).to_uppercase(), most, |t| ink.text_w(SMALL_TEXT, t));
            let word = self.campaign_difficulty(c.difficulty).to_uppercase();
            let medal = self.gear().medal(&ctx, crate::shell::rewards::difficulty_row(c.difficulty as usize));
            let msz = medal.as_ref().map_or([0.0; 2], |t| (t.size_vec2() * MEDAL_SCALE * u).into());
            let b = lay::mission_block(size, size[0] - MARGIN * u, lay::BlockWidths { name: ink.text_w(name_size, &name), kind: ink.text_w(SMALL_TEXT, &kind), word: ink.text_w(NAME_TEXT, &word), medal: msz });
            let well = cx.rect(&b.well);
            ink.round(well, RADIUS, BG);
            cx.p.rect_stroke(well, RADIUS * u, Stroke::new(u.max(1.0), LINE), StrokeKind::Inside);
            ink.say(name_size, cx.rect(&b.name).left_top(), Align::Min, &name, TEXT);
            ink.say(SMALL_TEXT, cx.rect(&b.kind).left_top(), Align::Min, &kind, DIM);
            ink.fill(cx.rect(&b.rule), LINE);
            if let Some(t) = medal {
                cx.p.image(t.id(), cx.rect(&b.medal), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            ink.say(NAME_TEXT, cx.rect(&b.word).left_top(), Align::Min, &word, TEXT);
        }

        // ---- the left column: each pack, its campaigns, then NEW and DELETE
        let clip = cx.rect(&l.left_list);
        let clip_cx = Cx { ctx: ctx.clone(), p: cx.p.with_clip_rect(clip), u, origin: cx.origin };
        let lk = Ink { cx: &clip_cx, face: ink.face };
        self.campaign.campaign_rects.clear();
        for (k, (pack, _)) in packs.iter().enumerate() {
            if let Some(h) = l.heads.get(k) {
                let h = cx.rect(h);
                lk.say(NAME_TEXT, Pos2::new(h.left(), word_y(h, NAME_TEXT)), Align::Min, &pack.to_uppercase(), BODY);
            }
            if let Some(Some(e)) = l.empties.get(k) {
                let e = cx.rect(e);
                lk.body(e, NOTE_BODY, 1, NONE_YET, DIM);
                // A click on a pack's "No campaign yet" is NEW in that pack
                let resp = ui.interact(e.intersect(clip), egui::Id::new(("campaign-empty", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    self.campaign.new_pack = Some(pack.clone());
                    out = Out::New;
                }
            }
        }
        let mut clicked_campaign = None;
        for (j, (c, r)) in all.iter().zip(&l.rows).enumerate() {
            let row = cx.rect(r);
            self.campaign.campaign_rects.push(row);
            if !row.intersects(clip) {
                continue;
            }
            let resp = ui.interact(row.intersect(clip), egui::Id::new(("campaign-row", j)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = j == self.campaign.campaign;
            pick_row(&lk, row, on, resp.hovered(), self.campaign.zone == Zone::Campaigns && self.campaign.left == j);
            lk.say(NAME_TEXT, Pos2::new(row.left() + ROW_PAD * u, row.top() + ROW_PAD * u), Align::Min, &self.campaign_shown_name(c), TEXT);
            lk.say(SMALL_TEXT, Pos2::new(row.left() + ROW_PAD * u, row.top() + SECOND_Y * u), Align::Min, &self.campaign_difficulty(c.difficulty).to_uppercase(), DIM);
            let count = format!("{} of {}", c.reached, c.total);
            let gl = lk.body_galley(COUNT_BODY, &count, BODY, f32::INFINITY);
            let sz = gl.size();
            lk.cx.p.galley(Pos2::new(row.right() - ROW_PAD * u - sz.x, row.center().y - sz.y / 2.0), gl, BODY);
            if resp.clicked() {
                clicked_campaign = Some(j);
            }
        }
        if let Some(j) = clicked_campaign {
            self.campaign.choose_campaign(j, &all, shown);
            self.campaign.zone = Zone::Campaigns;
        }
        let can_delete = self.campaign_can_delete();
        let delete_note = self.campaign_delete_note();
        for (k, (r, act, key)) in [(l.new, Some(Action::X), "SPM_NEW_CAMPAIGN"), (l.delete, None, "SPM_DELETE_CAMPAIGN")].into_iter().enumerate() {
            let r = cx.rect(&r);
            // NEW is always on; DELETE for the player's own campaign chosen
            let on = k == 0 || can_delete;
            let resp = ui.interact(r, egui::Id::new(("campaign-left-act", k)), Sense::click());
            let resp = if on { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            if k == 0 {
                self.campaign.new_rect = Some(r);
            } else {
                self.campaign.delete_rect = Some(r);
            }
            let mut x = r.left();
            if let Some(a) = act {
                let kw = prompts::draw(ink, g, set, Pos2::new(x, r.center().y - prompts::KEYCAP_H * u / 2.0), a, input::binding(a).label, false);
                x += kw + if kw > 0.0 { GAP * u } else { 0.0 };
            }
            let colour = if on { BODY } else { DIM };
            let gl = ink.body_galley(NOTE_BODY, &sentence(&self.word(key)), colour, f32::INFINITY);
            let h = gl.size().y;
            cx.p.galley(Pos2::new(x, r.center().y - h / 2.0), gl, colour);
            // DELETE's campaign at the row's right (left and right change it while DELETE has the focus), or why the
            // install's own cannot be deleted
            // NEW's pack at its right the same, while NEW has the focus
            let on_delete = self.campaign.zone == Zone::Campaigns && self.campaign.left == n + 1;
            let target = chosen.map(|c| if on_delete { format!("\u{2039} {} \u{203a}", self.campaign_shown_name(c)) } else { self.campaign_shown_name(c) });
            // On DELETE the campaign it would remove stays named, with why the install's own cannot be deleted
            let delete_line = match (delete_note, target) {
                (Some(why), Some(t)) if on_delete => Some(format!("{t}  {why}")),
                (Some(why), _) => Some(why.to_string()),
                (None, t) => t,
            };
            let new_line = (self.campaign.zone == Zone::Campaigns && self.campaign.left == n).then(|| self.campaign_new_target()).flatten().map(|p| format!("\u{2039} {} \u{203a}", p.to_uppercase()));
            if let Some(note) = if k == 0 { new_line } else { delete_line } {
                let gl = ink.body_galley(TIP_BODY, &note, DIM, f32::INFINITY);
                let sz = gl.size();
                cx.p.galley(Pos2::new(r.right() - ROW_PAD * u - sz.x, r.center().y - sz.y / 2.0), gl, DIM);
            }
            if resp.hovered() && on {
                cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
            }
            if on && crate::launcher::mouse::adopts(ui.ctx(), r) {
                self.campaign.zone = Zone::Campaigns;
                self.campaign.left = n + k;
            }
            if self.campaign.zone == Zone::Campaigns && self.campaign.left == n + k {
                ink.ring(r);
            }
            if resp.clicked() && on {
                out = if k == 0 { Out::New } else { Out::Delete };
            }
        }

        // ---- the middle: the heading and the chosen campaign's missions in its list's order
        let head = cx.rect(&l.mid_head);
        let missions_word = self.word("SPM_MISSIONS");
        ink.say(SMALL_TEXT, Pos2::new(head.left(), word_y(head, SMALL_TEXT)), Align::Min, &missions_word, DIM);
        if let Some(c) = chosen {
            let count = format!("{} / {}", c.reached, c.total);
            ink.say(SMALL_TEXT, Pos2::new(head.left() + ink.text_w(SMALL_TEXT, &missions_word) + GAP * u, word_y(head, SMALL_TEXT)), Align::Min, &count, TEXT);
        }
        let clip = cx.rect(&l.list);
        let clip_cx = Cx { ctx: ctx.clone(), p: cx.p.with_clip_rect(clip), u, origin: cx.origin };
        let mk = Ink { cx: &clip_cx, face: ink.face };
        self.campaign.mission_rects.clear();
        let mut clicked_mission = None;
        if let Some(c) = chosen {
            for (at, (m, r)) in c.missions.iter().zip(&l.missions).enumerate() {
                let row = cx.rect(r);
                self.campaign.mission_rects.push(row);
                if !row.intersects(clip) {
                    continue;
                }
                let resp = ui.interact(row.intersect(clip), egui::Id::new(("campaign-mission", at)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let on = at == self.campaign.mission;
                pick_row(&mk, row, on, resp.hovered(), on && self.campaign.zone == Zone::Missions);
                let parts = ml::row_parts(*r, u);
                let well = cx.rect(&parts.well);
                let first = self.campaign_brief(&c.pack, &m.brf).and_then(|b| b.pictures.first().cloned());
                match first.and_then(|p| self.campaign_well(&c.pack, &p)) {
                    Some(w) => widgets::well(&mk, &w, well, (!m.reached).then_some(ROW_GREY)),
                    None => mk.fill(well, Color32::BLACK),
                }
                let one = lay::block_one_line(u);
                let name_size = if one { SMALL_TEXT } else { NAME_TEXT };
                let name_r = cx.rect(&parts.name);
                let name = lay::fit(&format!("{} {}", at + 1, map_of(m)), name_r.width(), |t| ink.text_w(name_size, t));
                mk.say(name_size, name_r.left_top(), Align::Min, &name, if m.reached { TEXT } else { DIM });
                let sub_r = cx.rect(&parts.sub);
                let sub = lay::fit(&names::sub_line(&m.name), sub_r.width(), |t| ink.text_w(SMALL_TEXT, t));
                mk.say(SMALL_TEXT, sub_r.left_top(), Align::Min, &sub, DIM);
                let tag = cx.rect(&parts.locked);
                if m.newest {
                    mk.cx.p.rect_filled(tag, TAG_RADIUS * u, ACCENT);
                    mk.say_in(SMALL_TEXT, tag, Align::Center, 0.0, NEXT_TAG, ON_ACCENT);
                } else if !m.reached {
                    mk.cx.p.rect_filled(tag, TAG_RADIUS * u, Color32::from_black_alpha(TAG_SHADE));
                    mk.say_in(SMALL_TEXT, tag, Align::Center, 0.0, LOCKED_TAG, DIM);
                }
                if resp.clicked() {
                    clicked_mission = Some(at);
                }
            }
            if let Some(at) = clicked_mission {
                self.campaign.choose_mission(at, c, shown);
                self.campaign.zone = Zone::Missions;
            }
        }

        // ---- the right column: the chosen mission's card, the choices, the action row
        let r = chosen.map_or(Rights::default(), |c| row_rights(c, self.campaign.mission));
        let pic = cx.rect(&l.picture);
        match chosen.and_then(|c| c.missions.get(self.campaign.mission).map(|m| (c, m))) {
            None => ink.fill(pic, PANEL),
            Some((c, m)) => {
                let brief = self.campaign_brief(&c.pack, &m.brf);
                let pics: Vec<String> = brief.as_ref().map(|b| b.pictures.clone()).unwrap_or_default();
                self.campaign.preview.pick(&format!("{}/{}", c.pack, m.file), &pics, now);
                self.campaign.preview.tick(&pics, now);
                let grey = (!m.reached).then_some(PICTURE_GREY);
                if pics.is_empty() {
                    ink.fill(pic, Color32::BLACK);
                    let gl = ink.body_galley(NOTE_BODY, NO_PICTURE, DIM, f32::INFINITY);
                    let sz = gl.size();
                    cx.p.galley(pic.center() - sz / 2.0, gl, DIM);
                } else {
                    let index = self.campaign.preview.index.min(pics.len() - 1);
                    let alpha = self.campaign.preview.alpha(now);
                    let under = self.campaign.preview.fading.clone().filter(|_| alpha < 1.0).and_then(|(name, _)| self.campaign_well(&c.pack, &name));
                    match under {
                        Some(w) => widgets::well(ink, &w, pic, grey),
                        None => ink.fill(pic, Color32::BLACK),
                    }
                    if let Some(w) = self.campaign_well(&c.pack, &pics[index]) {
                        widgets::well_faded(ink, &w, pic, grey, alpha);
                    }
                    let caption = format!("Picture {} of {}", index + 1, pics.len());
                    let gl = ink.body_galley(COUNT_BODY, &caption, BODY, f32::INFINITY);
                    let strip = Rect::from_min_max(Pos2::new(pic.right() - gl.size().x - 2.0 * GAP * u, pic.bottom() - gl.size().y - GAP * u), pic.max);
                    cx.p.rect_filled(strip, 0.0, Color32::from_black_alpha(CAPTION_SHADE));
                    cx.p.galley(Pos2::new(strip.left() + GAP * u, strip.top() + GAP * u / 2.0), gl, BODY);
                }
                let tr = cx.rect(&l.title);
                let sub = names::sub_line(&m.name);
                let gl = ink.body_galley(NOTE_BODY, &sub, DIM, f32::INFINITY);
                let sub_w = gl.size().x;
                cx.p.galley(Pos2::new(tr.right() - sub_w, tr.center().y - gl.size().y / 2.0), gl, DIM);
                let title = lay::fit(&map_of(m).to_uppercase(), (tr.width() - sub_w - ROW_PAD * u).max(0.0), |t| ink.text_w(BIG_TEXT, t));
                ink.say_in(BIG_TEXT, tr, Align::Min, 0.0, &title, if m.reached { TEXT } else { DIM });
                let facts: Vec<String> = brief.map(|b| b.keys_text[1..].iter().filter(|t| !t.is_empty()).cloned().collect()).unwrap_or_default();
                ink.body(cx.rect(&l.facts), NOTE_BODY, 1, &facts.join(", "), BODY);
            }
        }
        self.campaign.choice_rects.clear();
        for (c, slot) in shown.iter().zip(&l.choices) {
            let row = cx.rect(slot);
            self.campaign.choice_rects.push((*c, row));
            let on = enabled(*c, r);
            let focused = self.campaign.zone == Zone::Choices && self.campaign.choice == *c;
            let resp = ui.interact(row, egui::Id::new(("campaign-choice", c.key())), Sense::click());
            let resp = if on { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            if focused {
                ink.round(row, RADIUS, SELECTED);
                ink.fill(Rect::from_min_max(Pos2::new(row.left(), row.bottom() - FOOT * u), row.max), ACCENT);
                ink.ring(row);
            } else {
                ink.round(row, RADIUS, PANEL);
                if on && resp.hovered() {
                    cx.p.rect_stroke(row, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
                }
            }
            ink.say(NAME_TEXT, Pos2::new(row.left() + ROW_PAD * u, row.top() + GAP * u), Align::Min, &self.word(c.key()), if on { TEXT } else { DIM });
            let tip = sentence(&self.word(&c.tip_key()));
            if on || *c == Choice::Resume {
                ink.body(Rect::from_min_size(Pos2::new(row.left() + ROW_PAD * u, row.top() + TIP_Y * u), egui::vec2(row.width() - 2.0 * ROW_PAD * u, row.height() - TIP_Y * u)), TIP_BODY, 1, &tip, if on { BODY } else { DIM });
            } else {
                let gl = ink.body_galley(TIP_BODY, off_note(*c, r), DIM, f32::INFINITY);
                let sz = gl.size();
                cx.p.galley(Pos2::new(row.right() - ROW_PAD * u - sz.x, row.center().y - sz.y / 2.0), gl, DIM);
            }
            if resp.clicked() && on {
                self.campaign.zone = Zone::Choices;
                self.campaign.choice = *c;
                out = Out::Use(*c);
            }
        }
        // The action row: B back to the missions from an older mission's choices, Y and OPTIONS beside the primary,
        // which does the focused choice (NEXT: BRIEFING for RESUME)
        let choice = self.campaign.choice;
        let primary_word = if choice == Choice::Resume { NEXT_WORD.to_string() } else { self.word(choice.key()) };
        let options_word = self.word("SPM_OPTIONS");
        let mut secondaries: Vec<(Action, &str)> = Vec::new();
        if r.resume {
            secondaries.push((Action::Y, PLANNING_WORD));
        }
        secondaries.push((Action::Options, options_word.as_str()));
        let tertiary = (self.campaign.zone == Zone::Choices && choice != Choice::Resume).then_some((Action::Back, MISSIONS_WORD));
        let primary = Some((Action::Confirm, primary_word.as_str(), enabled(choice, r)));
        let row = cx.rect(&l.action);
        // Why the last thing asked did not happen (a save RESUME could not read), just above the action row
        if let Some(note) = self.campaign_note() {
            let gl = ink.body_galley(NOTE_BODY, &note, ACCENT, row.width());
            let h = gl.size().y;
            cx.p.galley(Pos2::new(row.left(), row.top() - h - GAP * u), gl, ACCENT);
        }
        self.campaign.primary_rect = widgets::row_items(ink, g, set, row, tertiary, &secondaries, primary).into_iter().find(|i| i.primary).map(|i| i.rect);
        match widgets::action_row(ink, g, set, ui, egui::Id::new("campaign-actions"), row, tertiary, &secondaries, primary, &[], &mut None) {
            Some(Action::Confirm) => out = Out::Use(choice),
            Some(Action::Y) => out = Out::Plan,
            Some(Action::Back) => self.campaign.zone = Zone::Missions,
            Some(Action::Options) => out = Out::Options,
            _ => {}
        }

        // ---- the roster strip
        self.gear();
        let addons = crate::portable::addons_of(&self.rr);
        let device = self.device;
        let og = self.opsgear.as_mut().expect("made above");
        og.mission_cell = None;
        // The strip's prompts are the page's own set (its AUTO drew the keyboard's key under a pad's pictures)
        og.set_device(device);
        og.set_prompts(&addons, set);
        let _ = og.draw_strip(ui, cx, size, Page::Mission);
        out
    }
}

/// A row the player picks from (a campaign, a mission): SELECTED with an ACCENT foot when chosen, PANEL else, an outline
/// under the mouse, the ring when it has the focus
fn pick_row(ink: &Ink, r: Rect, on: bool, hovered: bool, ring: bool) {
    let u = ink.cx.u;
    if on {
        ink.round(r, RADIUS, SELECTED);
        ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
    } else {
        ink.round(r, RADIUS, PANEL);
        if hovered {
            ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
        }
    }
    if ring {
        ink.ring(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::ops_layout::{shared, R};

    const SIZES: [[f32; 2]; 6] = [[1280.0, 720.0], [1920.0, 1080.0], [1920.0, 1200.0], [2560.0, 1080.0], [3440.0, 1440.0], [5120.0, 1440.0]];

    fn no_overlaps(what: &str, size: [f32; 2], parts: &[(String, R)]) {
        for (i, (a, ra)) in parts.iter().enumerate() {
            for (b, rb) in &parts[i + 1..] {
                assert!(!ra.overlaps(rb), "{what} at {size:?}: {a} {ra:?} overlaps {b} {rb:?}");
            }
        }
    }

    /// The page's blocks: every rectangle but the scrolled rows (they sit under their lists' windows)
    fn blocks(l: &Layout) -> Vec<(String, R)> {
        let mut out: Vec<(String, R)> = [
            ("left list", l.left_list),
            ("new", l.new),
            ("delete", l.delete),
            ("missions head", l.mid_head),
            ("missions list", l.list),
            ("missions bar", l.bar),
            ("picture", l.picture),
            ("title", l.title),
            ("facts", l.facts),
            ("action", l.action),
        ]
        .iter()
        .map(|(n, r)| (n.to_string(), *r))
        .collect();
        out.extend(l.choices.iter().enumerate().map(|(k, r)| (format!("choice {k}"), *r)));
        out
    }

    #[test]
    fn campaign_layout_has_no_overlaps_at_720_1080_and_ultrawide() {
        for size in SIZES {
            for packs in [vec![3, 3], vec![0], vec![12, 0, 4], vec![]] {
                let l = layout(size, &packs, 56, [0.0, 0.0]);
                let u = l.u;
                let parts = blocks(&l);
                no_overlaps("campaign", size, &parts);
                // Every block inside the body: under the header, over the roster strip's rule
                let body = shared(size).body;
                for (n, r) in &parts {
                    assert!(body.contains(r), "{n} {r:?} is outside the body {body:?} at {size:?}");
                }
                // The left rows and headings stay in the left column, each seen one inside the list's window
                let campaigns: usize = packs.iter().sum();
                assert_eq!(l.rows.len(), campaigns, "one row a campaign");
                assert_eq!(l.heads.len(), packs.len(), "one heading a pack");
                assert_eq!(l.empties.iter().filter(|e| e.is_some()).count(), packs.iter().filter(|n| **n == 0).count(), "a line for each pack with none");
                let mut left: Vec<(String, R)> = l.rows.iter().enumerate().map(|(k, r)| (format!("campaign {k}"), *r)).collect();
                left.extend(l.heads.iter().enumerate().map(|(k, r)| (format!("pack {k}"), *r)));
                left.extend(l.empties.iter().flatten().enumerate().map(|(k, r)| (format!("none {k}"), *r)));
                no_overlaps("left rows", size, &left);
                for (n, r) in &left {
                    assert!(r.x >= l.left_list.x - 0.01 && r.right() <= l.left_list.right() + 0.01, "{n} in the left column at {size:?}");
                }
                assert!(l.new.y >= l.left_list.bottom() && l.delete.y >= l.new.bottom(), "NEW, then DELETE, under the list at {size:?}");
                // The missions: 64u rows 4u apart, the seen ones apart from each other and from the bar
                assert_eq!(l.missions.len(), 56);
                assert!((l.missions[0].h - 64.0 * u).abs() < 0.01 && (l.missions[1].y - l.missions[0].bottom() - 4.0 * u).abs() < 0.01);
                let seen: Vec<(String, R)> = l.missions.iter().enumerate().filter(|(_, r)| r.overlaps(&l.list)).map(|(k, r)| (format!("mission {k}"), *r)).collect();
                assert!(seen.len() >= 5, "missions are seen at {size:?}");
                let mut with_bar = seen.clone();
                with_bar.push(("bar".to_string(), l.bar));
                no_overlaps("missions", size, &with_bar);
                // The columns in order, 32u apart; the choices over the action row, which ends on the body's foot
                assert!(l.left_list.right() + 32.0 * u - 0.01 <= l.list.x && l.bar.right() + 32.0 * u - 0.01 <= l.picture.x, "columns at {size:?}");
                assert!((l.action.bottom() - body.bottom()).abs() < 0.01, "the action row at the foot at {size:?}");
                assert!(l.choices.iter().all(|c| c.bottom() <= l.action.y), "the choices over the action row");
                assert!(l.picture.w > 0.0 && l.picture.h > 0.0);
            }
        }
        // At 1080 the columns are the spec's: left x 32 w 480, middle x 544 w 640, right from 1216; rows 64u
        let l = layout([1920.0, 1080.0], &[3, 3], 56, [0.0, 0.0]);
        assert_eq!((l.left_list.x, l.left_list.w), (32.0, 480.0));
        assert_eq!((l.mid_head.x, l.list.x + l.list.w + 12.0), (544.0, 1184.0), "the rows, the bar's gap and the bar fill the 640u");
        assert_eq!((l.picture.x, l.picture.y, l.picture.right()), (1216.0, 96.0, 1888.0));
        assert_eq!(l.rows[0].h, 64.0);
        assert_eq!((l.action.y, l.action.h), (784.0, 48.0));
    }

    #[test]
    fn the_left_list_scrolls_once_its_rows_pass_its_room() {
        let size = [1920.0, 1080.0];
        let few = layout(size, &[3], 56, [0.0, 0.0]);
        assert!(few.left_list.bottom() <= few.new.y, "NEW right under a short list");
        assert!(few.new.y - few.rows[2].bottom() <= 24.0, "NEW close under the last campaign");
        let many = layout(size, &[40], 56, [0.0, 0.0]);
        assert!(many.rows[39].bottom() > many.left_list.bottom(), "the list runs past its window");
        assert!((many.delete.bottom() - shared(size).body.bottom()).abs() < 0.01, "DELETE ends on the body's foot");
        let scrolled = layout(size, &[40], 56, [1.0e6, 0.0]);
        assert!((scrolled.rows[39].bottom() - scrolled.left_list.bottom()).abs() < 0.01, "scrolled to the end, the last row ends on the window's foot");
        let missions = layout(size, &[3], 56, [0.0, 1.0e6]);
        assert!((missions.missions[55].bottom() - missions.list.bottom()).abs() < 0.01);
    }

    #[test]
    fn choices_follow_the_rights_and_lone_wolf_and_hunt_can_be_hidden() {
        use crate::campaign_save::rights;
        let all = shown(true);
        assert_eq!(all, [Choice::Resume, Choice::Practice, Choice::LoneWolf, Choice::Hunt, Choice::ViewResults, Choice::Branch]);
        assert_eq!(shown(false), [Choice::Resume, Choice::Practice, Choice::ViewResults, Choice::Branch]);
        // The newest of an unfinished campaign: RESUME alone
        let newest = rights(1, 2, 3, false);
        assert_eq!(all.iter().map(|c| enabled(*c, newest)).collect::<Vec<_>>(), [true, false, false, false, false, false]);
        // An older one: the five, no RESUME
        let older = rights(0, 2, 3, false);
        assert_eq!(all.iter().map(|c| enabled(*c, older)).collect::<Vec<_>>(), [false, true, true, true, false, true], "VIEW MISSION RESULTS waits for the RESULTS page");
        assert_eq!((off_note(Choice::ViewResults, older), off_note(Choice::ViewResults, newest), off_note(Choice::Branch, newest)), (RESULTS_NOTE, OFF_NOTE, OFF_NOTE));
        assert_eq!(first_on(&all, newest), Choice::Resume);
        assert_eq!(first_on(&all, older), Choice::Practice);
    }
}
