//! The launcher's OPERATORS and GEAR screens: the state both share (the roster being built, the
//! art, the focus), the header, and the mission roster bar. The two screens themselves are in
//! `ops_page` and `gear_page`; the rectangles are `ops_layout`'s, the rules `roster_model`'s and
//! `gear_model`'s. The game's art and text are read from the player's install as they are first
//! shown; a missing file leaves its picture out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::bitmap_text::Typeface;
use super::dnd;
use super::favourites::{self, Favourites};
use super::focus::{self, Action, GearFocus, OpsFocus};
use super::gear_model::{self, GearEntry, GearSort};
use super::input::{self, key_actions, key_label};
use super::pad::Device;
use super::prompts::{self, Glyphs};
use super::facefit;
use super::ops_layout::{self as lay, R, TEAMS};
use super::widgets;
use super::roster_model::{self, OpsSort};
use crate::datapath::DataPath;
use crate::plan::Plan;
use crate::shell::kit_page::{self, Catalogue};
use crate::shell::roster_page::{self as rp, Operative, SPECIALTIES};
use crate::shell::tables::Tables;

/// The launcher's colours
pub use super::tokens::{ACCENT, BG, BODY, DIM, FOCUS, LINE, ON_ACCENT, PANEL, RAISED, SELECTED, TEXT};
pub use super::draw::Cx;
use super::draw::Ink;

/// The tabs of the launcher's header
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Mission,
    Briefing,
    Operators,
    Gear,
    Plan,
    /// The players of a split screen (par+: splitscreen), last and only while the mission is set up for them
    Players,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::Mission, Page::Briefing, Page::Operators, Page::Gear, Page::Plan];

    pub fn word(self) -> &'static str {
        match self {
            Page::Mission => "MISSION",
            Page::Briefing => "BRIEFING",
            Page::Operators => "OPERATORS",
            Page::Gear => "GEAR",
            Page::Plan => "PLAN",
            Page::Players => "PLAYERS",
        }
    }

    /// Whether the tab has its page yet (every tab has one now; a tab without one is drawn off and passed over)
    pub fn live(self) -> bool {
        true
    }

    /// The tab next to this one (`delta` -1 or 1), staying at the ends
    pub fn step(self, delta: i32) -> Page {
        let at = Page::ALL.iter().position(|p| *p == self).unwrap_or(0) as i32;
        Page::ALL[(at + delta).clamp(0, Page::ALL.len() as i32 - 1) as usize]
    }

    /// The tab a shoulder button goes to: the next one with its page, staying here at the ends
    pub fn step_live(self, delta: i32) -> Page {
        let mut at = self;
        loop {
            let next = at.step(delta);
            if next == at {
                return self;
            }
            if next.live() {
                return next;
            }
            at = next;
        }
    }
}

/// What the header says of the mission picked
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// Whether the PLAN tab is there (a mission with planning)
    pub plan_tab: bool,
    /// Whether the PLAYERS tab is there (par+: splitscreen)
    pub players_tab: bool,
    pub mission: String,
    pub mode: String,
    pub difficulty: String,
    /// The difficulty's medal: its row of the level list's medal strip (None: no medal)
    pub medal_row: Option<u32>,
    /// Whether PLAY is the page's one ACCENT action (filled); a page with a primary of its own has PLAY outlined
    pub play_primary: bool,
    /// Whether PLAY can start: None leaves it to the roster (someone on it, a mission picked); MISSION says it itself
    /// (a level picked and open)
    pub play_ready: Option<bool>,
    /// Whether PLAY starts the mission in watch mode
    pub watch: bool,
    /// What the last mission ended with, or why a launch did not start
    pub last: Option<String>,
    /// The game type whose kit files a new man's kit is read from (`asl`, `hrc`, `def`, `rcn`)
    pub kit_type: Option<String>,
    /// A campaign mission's five default kits (its mission.lst record's): a new man's kit is the one for his specialty,
    /// in place of the game type's
    pub campaign_kits: Option<Vec<String>>,
}

/// The tab a shoulder button or key asks for from `page`, when it asks for another
pub fn tab_for(page: Page, actions: &[Action]) -> Option<Page> {
    let delta = actions.iter().find_map(|a| match a {
        Action::LB => Some(-1),
        Action::RB => Some(1),
        _ => None,
    })?;
    Some(page.step_live(delta)).filter(|p| *p != page)
}

/// What the screens ask of the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Tab(Page),
    Play,
    /// The HOME crumb
    Home,
    /// Back (B, Esc) with nothing of the page's own left to close: the launcher's site map says where (`flow::back`)
    Back,
    /// The OPTIONS prompt (O, or its item in the action row): the launcher opens OPTIONS and comes back here
    Options,
    /// The watch-mode toggle flipped
    Watch,
}

/// Where the header's parts are: the layout, the mission block (none with no mission), the watch toggle, and the
/// width PLAY's key takes inside it
#[derive(Clone, Debug)]
pub(super) struct HeaderParts {
    pub lay: lay::HeaderLayout,
    pub block: Option<lay::Block>,
    pub watch: R,
    pub play_key: f32,
    /// The block's texts as cut to their room: the name, the game type, the difficulty's word, the name's size
    pub texts: Option<(String, String, String, u32)>,
}

/// What the roster strip was asked by the mouse: a place (team, place), AUTO, or a team's own AUTO
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripOut {
    Cell(usize, usize),
    Auto,
    AutoTeam(usize),
}

/// The item menu over a man on the strip (held A, M, a right-click): the member and the cell he was on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ItemMenu {
    pub member: usize,
    pub cell: usize,
}

/// What a row of the item menu does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ItemPick {
    Remove,
    Move(usize),
}

/// Who has the pad's input on the flow pages: which menu, dialog or pending swap is over the page. A press of A or X
/// under way when it changes is dropped
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    give: bool,
    /// The kit picker, saving or loading
    kits: Option<bool>,
    bio: bool,
    item_menu: Option<ItemMenu>,
    sort: bool,
    /// The card menu, the COUNTRY list, the help
    card_menu: Option<usize>,
    /// GEAR's tile menu, by its tile; a face's kit popover, by its man
    tile_menu: Option<usize>,
    kit_pop: Option<usize>,
    country: bool,
    help: bool,
    /// The pad's pick-up in the bar, and a mouse drag
    carry: Option<usize>,
    drag: bool,
    swap: Option<usize>,
    /// The action row holds the ring
    row: bool,
    /// The header's Watch toggle does
    watch: bool,
}

/// The give menu (X on GEAR) and the kit picker (R3 and L3)
#[derive(Clone, Copy, Debug)]
pub(super) struct GiveMenu {
    pub sel: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct KitMenu {
    pub save: bool,
    pub sel: usize,
    /// A save onto a used slot waits for a second A to replace what is there
    pub confirm: Option<usize>,
}

/// The menu over a card of the OPERATORS grid (a right-click, held A or M): the operative and where it opens
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CardMenu {
    pub op: usize,
    pub at: Pos2,
}

/// What a row of a card's menu does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CardPick {
    AddTo(usize),
    Lead,
    Favourite,
    Biography,
    Gear,
}

pub struct OpsGear {
    pub(super) dp: DataPath,
    pub(super) tables: Tables,
    pub(super) cat: Catalogue,
    pub(super) ops: Vec<Operative>,
    pub(super) headings: Vec<String>,
    pub(super) plan: Plan,
    pub(super) face: Typeface,
    tex: HashMap<(String, u8), Option<egui::TextureHandle>>,
    /// Where the head is in each headshot loaded (its box, the picture's width and height), by bitmap name
    fits: HashMap<String, Option<([u32; 4], u32, u32)>>,
    /// Each picture's ground (its corner's colour) as drawn, by the texture's key: what a face cut past the picture's
    /// edge is filled with
    pub(super) grounds: HashMap<(String, u8), Color32>,
    /// The places a team has on the roster strip (the game's four until the team size is a setting)
    pub(super) team_size: usize,
    /// The item menu over a man on the strip, when open
    pub(super) item_menu: Option<ItemMenu>,
    /// What the pad did this frame (read by the launcher, which owns the device)
    pub(super) pending_pad: Vec<Action>,
    /// Whether the keyboard and mouse or the pad was used last: the prompts show its keys
    pub(super) device: Device,
    /// The prompts' pictures, and the set they show
    pub(super) glyphs: RefCell<Glyphs>,
    /// The difficulty medals cut from the level list's strip, by row
    medals: RefCell<HashMap<u32, Option<egui::TextureHandle>>>,
    /// The difficulty list's medal strip and its icon count, from the game's menus (None: no medal shown)
    medal_strip: Option<(String, u32)>,
    /// The sort control's list is open (OPERATORS or GEAR): it has the pad and the keys
    pub(super) sort_open: bool,
    /// The sort list was just opened: its highlight starts on the order shown
    sort_fresh: bool,
    /// The OPERATORS action row's item a left press went down on: its action and place, kept until the release
    pub(super) row_press: Option<(Action, Rect)>,
    pub(super) prompt_set: prompts::Set,
    /// The header is PLAN's: the watch toggle has no key
    watch_unkeyed: std::cell::Cell<bool>,
    pub(super) header: Header,
    /// The line of news in the bar's title row
    pub(super) note: Option<String>,
    // The operators screen
    pub(super) target: usize,
    pub(super) specialty: Option<usize>,
    pub(super) sort: OpsSort,
    pub(super) of: OpsFocus,
    pub(super) sel: Option<usize>,
    pub(super) scroll: f32,
    pub(super) follow: bool,
    /// The operative asking to swap in: the roster is full and the bar picks who leaves
    pub(super) swap: Option<usize>,
    pub(super) bio_open: bool,
    /// The action row's item with the pad's ring (None: the ring is in the page's zones)
    pub(super) row_focus: Option<usize>,
    /// The header's Watch toggle has the pad's ring (the page's own is not drawn meanwhile)
    pub(super) watch_ring: bool,
    /// The strip's place with MISSION's ring (None: the ring is elsewhere on that page)
    pub(super) mission_cell: Option<usize>,
    // The gear screen
    pub(super) member: usize,
    pub(super) gf: GearFocus,
    pub(super) entries: [Vec<GearEntry>; 2],
    pub(super) class_tab: usize,
    pub(super) gsort: GearSort,
    pub(super) pin: Option<String>,
    pub(super) tile_scroll: f32,
    pub(super) give: Option<GiveMenu>,
    pub(super) kits: Option<KitMenu>,
    pub(super) kit_cursor: usize,
    /// Where the saved kits are kept (the game's user folder)
    pub(super) kit_dir: Option<std::path::PathBuf>,
    /// The tiles' view follows the lit tile after a move, not after a scroll
    pub(super) tile_follow: bool,
    /// The UNIFORM slot's filters: PATTERN (one pattern's uniforms, or all) and FAVORITES (the starred alone); while
    /// `gear_list` says which of GEAR's lists is the open one (the sort's, PATTERN's, Calibre's, Suppressed's)
    pub(super) uni_pattern: Option<String>,
    pub(super) uni_favs: bool,
    pub(super) gear_list: GearList,
    /// The weapons' filters past the class tab: one calibre (or all), the suppressed alone, the starred alone (the
    /// items share the starred one)
    pub(super) calibre: Option<String>,
    pub(super) sd_only: bool,
    pub(super) gear_favs: bool,
    /// A tile's menu (right-click, or A held on it): the tile and where it opens
    pub(super) tile_menu: Option<TileMenu>,
    /// For a headless picture: the tile drawn as if the pointer stood on it
    pub(super) hover_proof: Option<usize>,
    /// GEAR: the man whose kit's popover is open (a click on his face in the strip), and the kit copied from one
    pub(super) kit_pop: Option<usize>,
    pub(super) kit_clip: Option<crate::plan::Member>,
    /// GEAR: which of the SAVE/LOAD KIT window, the give menu and the kit popover were open when the frame began. A
    /// click closes one only from the frame after the one that opened it (the click that opened it is not a click away)
    pub(super) open_before: OpenBefore,
    /// GEAR shows AUTO KIT (the launcher option, par+: auto_kit), and its menu is open
    pub auto_kit: bool,
    pub(super) auto_kit_menu: bool,
    /// How far GEAR's description and OPERATORS' history are scrolled, the text each was scrolled on, and whether the
    /// history has more than shows
    pub(super) desc_at: (String, f32),
    pub(super) history_at: (usize, f32),
    pub(super) history_more: bool,
    /// A change of weapon keeps the kind of ammunition (the launcher option, par+: keep_ammo)
    pub keep_ammo: bool,
    /// The game's settings have the squad's guns handle as modern (the kinds' compare reads the rounds so)
    pub modern_handling: bool,
    /// The man, slot and weapon the ring is on the ammunition of
    pub(super) ammo_at: Option<(usize, usize, String)>,
    /// The damage chart of the data folders read, for the compare of kinds
    pub(super) chart: Option<(Vec<std::path::PathBuf>, Option<std::rc::Rc<crate::gfcm::Gunfire>>)>,
    /// The UNIFORM showcase's turnaround step (0 the front, one of `uniform::ANGLES`)
    pub(super) uni_angle: usize,
    /// The turnaround shots (par+: launcher_uniform): the tool that makes them, the uniforms waiting, the one being
    /// made, the pictures read, and the mouse's drag along the showcase not yet a step
    pub shot_tool: Option<ShotTool>,
    pub(super) shot_queue: super::uniform::ShotQueue,
    pub(super) shot_job: Option<(String, std::process::Child, std::time::Instant)>,
    /// Each uniform's model stamp, as GEAR's lists give it (`uniform::stamp`)
    pub(super) shot_stamps: HashMap<String, String>,
    pub(super) shot_tex: HashMap<std::path::PathBuf, Option<egui::TextureHandle>>,
    pub(super) shot_drag: f32,
    pub(super) shots_asked: bool,
    /// How long one uniform's shots may take before its rrlab is stopped
    pub(super) shot_limit: std::time::Duration,
    /// The tile menu's one-man give: what is given, waiting for A on a face of the strip
    pub(super) give_pick: Option<dnd::Payload>,
    /// The roster's men (actor and name, in order) when a GEAR drag or the kit popover began: another roster ends them
    pub(super) drag_men: Vec<(String, String)>,
    /// The shot tool was looked for (`set_shot_tool`)
    pub shot_checked: bool,
    pub(super) shot_focused: String,
    /// The compare row's items as last drawn (those that fit), in their order; empty before the first draw
    /// The uniforms' sort (list order or name), apart from the weapons'
    pub(super) uni_sort: GearSort,
    pub(super) cmp_shown: Vec<Action>,
    /// Each armour file's rows as read, and each uniform picture's figure (its box and the picture's size)
    pub(super) armour: HashMap<String, Vec<(String, String)>>,
    pub(super) figures: HashMap<String, ([u32; 4], u32, u32)>,
    /// The member and slot the class tab was last chosen for
    pub(super) synced: Option<(usize, usize)>,
    /// The men a picked plan brought, as they were brought: the roster is still the pick's while it equals them
    imported: Option<Vec<crate::plan::Member>>,
    /// A kit made from the picked plan's first man, for the men added when the tables have no kit for them
    /// The kit lines of the men a picked plan brought, one for each specialty that has a man with a weapon
    pick_kit: Vec<(String, String)>,
    /// The pass of the window being drawn, and the one a kit slot was last asked about (a replace needs a pass after it)
    pub(super) pass: u64,
    pub(super) kit_armed_at: Option<u64>,
    /// Counts the player's changes of the men on the roster and of their kits (not the plan list's housekeeping): a start
    /// asked for before one is out of date
    pub(super) revision: u64,
    /// Which teams the plan PLAY will use can start (None: no plan known, every team may be filled)
    starts: Option<[bool; TEAMS]>,
    /// What AUTO builds from (`set_auto_source`): the picked plan's men, the level's most men, the mission and its
    /// difficulty (its victory conditions name the specialists it needs)
    pub(super) auto_men: Vec<crate::plan::Member>,
    auto_cap: Option<usize>,
    pub(super) auto_mission: Option<(String, crate::mission::Difficulty)>,
    /// The men an AUTO proposal put on the roster, by actor file and name, while it waits for A, X or B
    auto_added: Option<Vec<(String, String)>>,
    /// The player's favourites and the file they are kept in (None: not kept, as in a test)
    pub(super) favs: Favourites,
    favs_path: Option<std::path::PathBuf>,
    /// OPERATORS' filters past the specialty: a nationality, and the favourites alone
    pub(super) country: Option<String>,
    pub(super) favs_only: bool,
    /// Where FAVORITES was last drawn on OPERATORS (its width follows its words), for a drop on it
    pub(super) row_favs: Option<lay::R>,
    /// The menu over a card, the COUNTRY list, the page's help, the dossier's tab (STATS, HISTORY, MEDICAL) and its
    /// HISTORY scroll, and a drag of the grid's scroll bar under way
    pub(super) card_menu: Option<CardMenu>,
    pub(super) country_open: bool,
    pub(super) help: Option<widgets::HelpOverlay>,
    pub(super) dossier_tab: usize,
    pub(super) scroll_drag: bool,
    /// The size OPERATORS was last drawn at: where the pad's card menu opens
    pub(super) page_size: [f32; 2],
    /// A mouse drag under way (what is carried), and the roster as it was before the pad's pick-up
    pub(super) drag: Option<dnd::Payload>,
    /// A drag was cancelled with the button still down: no new drag starts until it is let go
    pub(super) drag_spent: bool,
    /// For a headless picture: the drag stands over GREEN's first place
    drag_proof: bool,
    /// A right press cancelled a drag: its release opens no card menu
    pub(super) right_spent: bool,
    pub(super) carry_from: Option<Vec<crate::plan::Member>>,
    /// The man last put down and when (the fade-in), and the frame's time
    landed: Option<(usize, f64)>,
    now: f64,
}

/// What the screens read of the game's files
pub(super) struct Lists {
    dp: DataPath,
    tables: Tables,
    cat: Catalogue,
    ops: Vec<Operative>,
    headings: Vec<String>,
    entries: [Vec<GearEntry>; 2],
}

impl Lists {
    pub(super) fn read(dp: DataPath) -> Lists {
        let tables = Tables::load_filled(&dp);
        let cat = Catalogue::load(&dp);
        let ops = rp::load(&dp);
        let headings = SPECIALTIES.iter().map(|(k, _)| tables.text(k).to_ascii_uppercase()).collect();
        let entries = [gear_model::load_entries(&cat, &tables, &cat.primary), gear_model::load_entries(&cat, &tables, &cat.secondary)];
        Lists { dp, tables, cat, ops, headings, entries }
    }
}

/// What makes the UNIFORM showcase's turnaround shots: rrlab beside rr, the install it draws from, and the folder its
/// shots are kept in (`uniform::shot_path`'s, under the install's key)
#[derive(Clone, Debug, PartialEq)]
pub struct ShotTool {
    pub rrlab: std::path::PathBuf,
    pub game_dir: std::path::PathBuf,
    pub dir: std::path::PathBuf,
}

impl OpsGear {
    /// Looks once for what makes the turnaround shots: `rrlab` (beside rr) drawing from the install at `game_dir`,
    /// kept under the user's cache (`cache`, None in tests) in the folder of this install's kit lists
    pub fn set_shot_tool(&mut self, rrlab: &std::path::Path, game_dir: &std::path::Path, cache: Option<&std::path::Path>) {
        if self.shot_checked {
            return;
        }
        self.shot_checked = true;
        let Some(cache) = cache.filter(|_| rrlab.is_file()) else { return };
        let key = super::uniform::cache_key(self.dp.kit_roots(3));
        let Some(dir) = super::uniform::shot_path(cache, &key, "x", 0).parent().map(std::path::Path::to_path_buf) else { return };
        self.shot_tool = Some(ShotTool { rrlab: rrlab.to_path_buf(), game_dir: game_dir.to_path_buf(), dir });
    }

    /// Stops the rrlab at work, and the rr it runs (its whole process group), and waits for it
    pub(super) fn stop_shot_job(&mut self) {
        let Some((_, mut child, _)) = self.shot_job.take() else { return };
        if matches!(child.try_wait(), Ok(None)) {
            #[cfg(unix)]
            let _ = std::process::Command::new("kill").args(["-s", "KILL", "--", &format!("-{}", child.id())]).stderr(std::process::Stdio::null()).status();
            #[cfg(windows)]
            let _ = crate::own_console::quiet(std::process::Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())).status();
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

/// GEAR going away (its page replaced, the launcher closing) stops the shots under way
impl Drop for OpsGear {
    fn drop(&mut self) {
        self.stop_shot_job();
    }
}

/// One uniform's eight shots may take this long, in seconds, before its rrlab is stopped (par+: launcher_uniform)
const SHOT_JOB_SECONDS: u64 = 120;

/// Whether a drag's payload is GEAR's (a tile, a loadout slot, a kit key, a loadout) rather than OPERATORS'
pub(super) fn is_gear_payload(p: &dnd::Payload) -> bool {
    matches!(p, dnd::Payload::Item { .. } | dnd::Payload::Slot { .. } | dnd::Payload::Kit(_) | dnd::Payload::Loadout(_) | dnd::Payload::Kind { .. })
}

/// GEAR's lists that open under the filter row
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GearList {
    #[default]
    Sort,
    Pattern,
    Calibre,
    Suppressed,
}

/// A GEAR tile's menu: the tile (its place among the tiles shown) and the menu's top left
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileMenu {
    pub tile: usize,
    pub at: Pos2,
}

/// The bar's note when men leave the roster for the team size: who, and what the teams hold now
fn left_note(left: &[String], size: usize) -> String {
    format!("{} left the roster: teams hold {size}", left.join(", "))
}

impl OpsGear {
    /// The game's lists read again (`lists`), the men kept. A weapon or item a man carries that the lists had and now
    /// lack is taken off him (a uniform he keeps, to be changed), and the bar says whose and what
    pub(super) fn take_lists(&mut self, lists: Lists) {
        let old = std::mem::replace(&mut self.cat, lists.cat);
        let names = std::mem::replace(&mut self.tables, lists.tables);
        let chosen = self.sel.and_then(|k| self.ops.get(k)).map(|o| o.actor.clone());
        (self.dp, self.ops, self.headings, self.entries) = (lists.dp, lists.ops, lists.headings, lists.entries);
        self.sel = chosen.and_then(|a| self.ops.iter().position(|o| o.actor == a));
        self.face = Typeface::new(self.dp.clone());
        let mut gone = Vec::new();
        for m in &mut self.plan.members {
            gone.extend(gear_model::drop_lost(m, &old, &self.cat).into_iter().map(|token| format!("{} ({})", m.name.to_uppercase(), names.text(&token))));
        }
        // The men a plan brought are compared with the roster as they were brought: they lose the same
        for m in self.imported.iter_mut().flatten().chain(&mut self.auto_men) {
            gear_model::drop_lost(m, &old, &self.cat);
        }
        if !gone.is_empty() {
            self.revision += 1;
            self.note = Some(format!("No longer in the game's lists (weapons and items are taken off, a uniform stays on): {}", gone.join(", ")));
        }
        // Menus over things that may be gone, the filters that name one, and what was drawn from the old files
        (self.item_menu, self.card_menu, self.tile_menu, self.give, self.kits, self.kit_pop, self.swap, self.give_pick, self.drag) = (None, None, None, None, None, None, None, None, None);
        (self.bio_open, self.sort_open, self.country_open, self.auto_kit_menu) = (false, false, false, false);
        (self.help, self.uni_pattern, self.calibre, self.country, self.pin, self.synced) = (None, None, None, None, None, None);
        (self.tile_scroll, self.scroll, self.follow, self.tile_follow) = (0.0, 0.0, true, true);
        self.tex.clear();
        self.fits.clear();
        self.grounds.clear();
        self.medals.borrow_mut().clear();
        self.armour.clear();
        self.figures.clear();
        self.stop_shot_job();
        (self.shot_tool, self.shot_checked, self.shots_asked) = (None, false, false);
        self.shot_queue = super::uniform::ShotQueue::default();
        self.shot_stamps.clear();
        self.shot_tex.clear();
        self.shot_focused.clear();
    }

    /// The screens for the install `dp` reads
    pub fn new(dp: DataPath) -> OpsGear {
        let Lists { dp, tables, cat, ops, headings, entries } = Lists::read(dp);
        OpsGear {
            face: Typeface::new(dp.clone()),
            dp,
            tables,
            cat,
            ops,
            headings,
            plan: Plan::default(),
            tex: HashMap::new(),
            fits: HashMap::new(),
            grounds: HashMap::new(),
            team_size: lay::PLACES,
            item_menu: None,
            pending_pad: Vec::new(),
            device: Device::default(),
            glyphs: RefCell::new(Glyphs::new(&crate::portable::addon("addons"))),
            medals: RefCell::new(HashMap::new()),
            medal_strip: None,
            sort_open: false,
            row_focus: None,
            watch_ring: false,
            mission_cell: None,
            sort_fresh: false,
            row_press: None,
            prompt_set: prompts::Set::Keys,
            watch_unkeyed: Default::default(),
            header: Header::default(),
            note: None,
            target: 0,
            specialty: None,
            sort: OpsSort::Order,
            of: OpsFocus::default(),
            sel: None,
            scroll: 0.0,
            follow: true,
            swap: None,
            bio_open: false,
            member: 0,
            gf: GearFocus::default(),
            entries,
            class_tab: 0,
            gsort: GearSort::ListOrder,
            pin: None,
            tile_scroll: 0.0,
            give: None,
            kits: None,
            kit_cursor: 0,
            kit_dir: crate::testrun::data_dir(),
            tile_follow: true,
            synced: None,
            uni_pattern: None,
            uni_favs: false,
            gear_list: GearList::Sort,
            calibre: None,
            sd_only: false,
            gear_favs: false,
            tile_menu: None,
            hover_proof: None,
            kit_pop: None,
            kit_clip: None,
            open_before: OpenBefore::default(),
            auto_kit: false,
            auto_kit_menu: false,
            desc_at: (String::new(), 0.0),
            history_at: (usize::MAX, 0.0),
            history_more: false,
            keep_ammo: false,
            modern_handling: false,
            ammo_at: None,
            chart: None,
            uni_angle: 0,
            shot_tool: None,
            shot_queue: super::uniform::ShotQueue::default(),
            shot_job: None,
            shot_stamps: HashMap::new(),
            shot_tex: HashMap::new(),
            shot_drag: 0.0,
            shots_asked: false,
            shot_limit: std::time::Duration::from_secs(SHOT_JOB_SECONDS),
            give_pick: None,
            drag_men: Vec::new(),
            shot_checked: false,
            shot_focused: String::new(),
            cmp_shown: Vec::new(),
            uni_sort: GearSort::ListOrder,
            armour: HashMap::new(),
            figures: HashMap::new(),
            imported: None,
            auto_men: Vec::new(),
            auto_cap: None,
            auto_mission: None,
            auto_added: None,
            favs: Favourites::default(),
            favs_path: None,
            country: None,
            favs_only: false,
            row_favs: None,
            card_menu: None,
            country_open: false,
            help: None,
            dossier_tab: 0,
            scroll_drag: false,
            page_size: [0.0; 2],
            drag: None,
            drag_spent: false,
            drag_proof: false,
            right_spent: false,
            carry_from: None,
            landed: None,
            now: 0.0,
            pick_kit: Vec::new(),
            pass: 0,
            kit_armed_at: None,
            revision: 0,
            starts: None,
        }
    }

    /// What the header says (the kit files a new man's kit comes from depend on it)
    /// The difficulty list's medal strip and its icon count, as the game's menus declare them
    pub fn set_medal_strip(&mut self, strip: Option<(String, u32)>) {
        if self.medal_strip != strip {
            self.medal_strip = strip;
            self.medals.borrow_mut().clear();
        }
    }

    pub fn set_header(&mut self, header: Header) {
        self.header = header;
    }

    /// Fills the roster with the first `n` operatives of the game's order, two to a team, on the teams the plan can start
    /// only, each up to its limit; the men left over stay off (for a headless picture)
    pub fn fill_roster(&mut self, n: usize) {
        let open: Vec<usize> = (0..TEAMS).filter(|t| self.can_start(*t)).collect();
        let (mut at, mut here) = (0, 0);
        for k in 0..self.ops.len() {
            if self.plan.members.len() >= n.min(self.roster_total()) {
                break;
            }
            // The team to fill: this one while it has room, else the next team with a start that has
            let Some(i) = (0..open.len()).map(|d| (at + d) % open.len()).find(|i| roster_model::has_room(&self.plan, open[*i], self.team_size)) else { break };
            if i != at {
                (at, here) = (i, 0);
            }
            let kit = self.kit_text(k);
            let cap = self.roster_total();
            if roster_model::add_to_target(&mut self.plan, &self.ops, k, open[at], self.team_size, cap, kit.as_deref(), &self.cat, &self.tables).is_some() {
                here += 1;
                if here == 2 {
                    (at, here) = ((at + 1) % open.len(), 0);
                }
            }
        }
        self.target = roster_model::next_target(&self.plan, self.target, self.team_size);
        self.revision += 1;
    }

    /// For a headless picture: a state worth showing (`give` the give menu, `swap` a full roster asking who leaves,
    /// `wounded` three men in demo health states)
    pub fn proof_state(&mut self, name: &str) {
        match name {
            "give" => self.give = Some(GiveMenu { sel: 0 }),
            "swap" => {
                self.fill_roster(self.roster_total());
                let k = (0..self.ops.len()).find(|k| rp::on_roster(&self.plan, &self.ops[*k]).is_none()).unwrap_or(0);
                self.sel = Some(k);
                self.of.card = k;
                self.ops_primary_proof(k);
            }
            "wounded" => {
                for (k, h) in [(1, 1u8), (3, 2), (5, 3)] {
                    if let Some(o) = self.ops.get_mut(k) {
                        o.health = h;
                        o.wound = u32::from(h);
                    }
                }
            }
            // The UNIFORM slot: the tile after the one he wears lit, both starred
            "uniform" => self.proof_uniform(),
            // The same showcase turned three steps (its shots once made)
            "uniform-turned" => {
                self.proof_uniform();
                self.uni_angle = 3;
            }
            // GEAR's primary picker with a tile under a still pointer (its EQUIP and tooltip), two weapons starred
            "hover" => self.proof_gear_tiles(true),
            // GEAR: the weapon he has lit, so its kinds of ammunition are side by side
            "ammo" => self.proof_ammo(2),
            // GEAR: a weapon of three kinds, the ring on the third
            "ammo-ring" => self.proof_ammo(3),
            // AUTO's proposal over the roster the picture asked for
            // AUTO's proposal over the roster the picture asked for
            "auto" => self.run_auto(None, false),
            // A card held over GREEN's first place (a headless picture has no pointer: the drag stands there)
            "drag" => {
                self.proof_kits();
                let k = self.shown_cards().into_iter().find(|k| rp::on_roster(&self.plan, &self.ops[*k]).is_none());
                self.drag = k.map(dnd::Payload::Operator);
                self.drag_proof = true;
            }
            // GEAR: AUTO KIT's menu open over the loadout
            "auto-kit" => {
                self.proof_kits();
                self.gf.zone = focus::GearZone::AutoKit;
                self.auto_kit_menu = true;
            }
            // GEAR: the kit popover of RED's second man (else the first man not being kitted)
            "kit" => {
                self.proof_kits();
                let bar = roster_model::bar(&self.plan);
                let me = self.member;
                self.kit_pop = bar[1].get(1).copied().or_else(|| (0..self.plan.members.len()).find(|m| *m != me));
            }
            // The menu over the first card (where it opens is found when the page is drawn), and two favourites
            "menu" => {
                let shown = self.shown_cards();
                for k in shown.iter().filter(|k| rp::on_roster(&self.plan, &self.ops[**k]).is_none()).take(2).copied().collect::<Vec<_>>() {
                    self.favs.operators.insert(self.ops[k].actor.clone());
                }
                if let Some(&k) = shown.first() {
                    self.sel = Some(k);
                    self.card_menu = Some(CardMenu { op: k, at: Pos2::new(f32::NAN, f32::NAN) });
                }
                // On GEAR: a weapon tile's menu (each page clears the other's menu when it draws)
                self.proof_gear_tiles(false);
            }
            _ => {}
        }
    }

    /// Open the gear screen on member `n` of the roster, with the picker on the primary slot
    pub fn focus_member(&mut self, n: usize) {
        self.member = n.min(self.plan.members.len().saturating_sub(1));
    }

    /// Whether a menu or overlay holds the keys and the pointer
    pub(super) fn modal_open(&self) -> bool {
        self.overlay_open() || self.swap.is_some()
    }

    /// Where the sort list opens on `page`: under its control, as wide (its top left and its width, in the window's
    /// points before the page's origin)
    pub(super) fn sort_menu_at(&self, page: Page, size: [f32; 2]) -> (Pos2, f32) {
        let r = match page {
            Page::Operators => lay::ops(size).sort,
            _ => self.gear_list_rect(size),
        };
        let u = lay::unit(size);
        (Pos2::new(r.x, r.bottom() + ITEM_MENU_PAD * u), r.w)
    }

    /// Opens the sort list (A or Enter on the sort control, or a click on it): its highlight starts on the order shown
    pub(super) fn open_sort(&mut self) {
        // A swap waiting for the man who leaves is called off first: Sort takes the focus
        if self.swap.take().is_some() {
            self.note = Some("Swap cancelled".to_string());
        }
        self.sort_open = true;
        self.sort_fresh = true;
        self.gear_list = GearList::Sort;
    }

    /// Opens one of GEAR's filter lists (PATTERN, Calibre, Suppressed), as the sort's list opens
    pub(super) fn open_gear_list(&mut self, list: GearList) {
        self.open_sort();
        self.gear_list = list;
    }

    /// The sort list's rows on `page` and the one shown now
    pub(super) fn sort_rows(&self, page: Page) -> (Vec<widgets::MenuItem>, usize) {
        let row = |label: String| widgets::MenuItem { label, act: None, enabled: true };
        if page == Page::Operators {
            let all = OpsSort::all();
            (all.iter().map(|s| row(self.ops_sort_word(*s))).collect(), all.iter().position(|s| *s == self.sort).unwrap_or(0))
        } else {
            let (rows, now) = self.gear_list_rows();
            (rows.into_iter().map(row).collect(), now)
        }
    }

    /// Draws the open sort list and does what was picked: `acts` are the frame's pad and key actions, the list's while it
    /// is open. A pick or a cancel puts the focus back on the sort control
    pub(super) fn draw_sort_menu(&mut self, ui: &egui::Ui, cx: &Cx, size: [f32; 2], page: Page, acts: &[Action]) {
        if !self.sort_open {
            return;
        }
        let (items, now) = self.sort_rows(page);
        let id = egui::Id::new(("sort-menu", page.word()));
        if std::mem::take(&mut self.sort_fresh) {
            ui.data_mut(|d| d.insert_temp(id.with("highlight"), now));
        }
        let (at, w) = self.sort_menu_at(page, size);
        let mut open = true;
        let picked = {
            let ink = Ink { cx, face: &self.face };
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, id, at + cx.origin, w, &items, acts, &mut open)
        };
        if open {
            return;
        }
        self.sort_open = false;
        match page {
            Page::Operators => {
                let pick = picked.and_then(|n| OpsSort::all().get(n).copied()).unwrap_or(self.sort);
                self.set_ops_sort(pick);
            }
            _ => {
                if let Some(n) = picked {
                    self.gear_list_pick(n);
                }
                self.gear_list = GearList::Sort;
                self.gf.zone = focus::GearZone::Sort;
            }
        }
    }

    /// Whether the dossier's button shows A's key: only while A on the focus does what that button does (the cards, no
    /// swap pending)
    pub(super) fn dossier_key(&self) -> bool {
        self.of.zone == focus::OpsZone::Grid && self.swap.is_none()
    }

    /// Who has the pad's input now (see `Owner`)
    pub fn input_owner(&self) -> Owner {
        Owner { give: self.give.is_some(), kits: self.kits.map(|k| k.save), bio: self.bio_open, item_menu: self.item_menu, sort: self.sort_open, card_menu: self.card_menu.map(|m| m.op), tile_menu: self.tile_menu.map(|m| m.tile), kit_pop: self.kit_pop, country: self.country_open, help: self.help.is_some(), carry: self.of.carry, drag: self.drag.is_some(), swap: self.swap, watch: self.watch_ring, row: self.row_focus.is_some() }
    }

    /// A press and release of the left button inside `r` this frame (its release now): a click the page takes before its
    /// actions
    pub(super) fn clicked_in(&self, cx: &Cx, r: Rect) -> bool {
        cx.ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Primary) && i.pointer.interact_pos().is_some_and(|p| r.contains(p)))
    }

    /// AUTO's look: its prompt's width (its key, G or the pad's View) and whether it is live: always, AUTO and each
    /// team's AUTO are the squad builder's
    pub(super) fn auto_look(&self, cx: &Cx) -> (f32, bool) {
        (self.keycap_w(cx, input::binding(Action::Auto).label), true)
    }

    /// What A does on the cards now, in the page's words
    fn grid_main(&self) -> &'static str {
        match self.sel.and_then(|k| self.ops.get(k)).map(|op| roster_model::primary(&self.plan, op, &self.ops, self.sel.unwrap_or(0), self.target, self.roster_total())) {
            Some(roster_model::Primary::Remove(..)) => "Remove",
            Some(roster_model::Primary::SwapIn) => "Swap in",
            Some(roster_model::Primary::Unfit | roster_model::Primary::None) => "Not fit",
            _ => "Add",
        }
    }

    /// The OPERATORS page's prompts for its action row, by the focus: A's work there, Y the next team, the item menu
    /// (A held) on a man of the strip, and Sort on the sort control
    pub(super) fn ops_row(&self) -> Vec<(Action, &'static str)> {
        if self.bio_open {
            return Vec::new();
        }
        match self.of.zone {
            // The dossier's button is A's on the cards: the row does not repeat it
            // OPTIONS first: a narrow row leaves out its last items, and the row is the pad's only way to OPTIONS
            focus::OpsZone::Grid => vec![(Action::Options, "Options"), (Action::RB, "Next: Gear"), (Action::Y, "Next team")],
            focus::OpsZone::Bar if self.swap.is_some() => vec![(Action::Confirm, "Swap here"), (Action::Back, "Cancel")],
            focus::OpsZone::Bar => {
                // A's Select is the strip's own prompt (as the cards' A is the dossier's): the row does not repeat it
                let mut v = vec![(Action::Options, "Options"), (Action::Y, "Next team")];
                if self.focused_member(Page::Operators).is_some() {
                    v.push((Action::Menu, "Menu"));
                }
                v
            }
            focus::OpsZone::Sort => vec![(Action::Options, "Options"), (Action::Confirm, "Sort")],
            focus::OpsZone::Country => vec![(Action::Options, "Options"), (Action::Confirm, "Country")],
            focus::OpsZone::Favs => vec![(Action::Options, "Options"), (Action::Confirm, if self.favs_only { "All operators" } else { "Favorites" })],
        }
    }

    /// A right-click let go on a man of the strip this frame opens his item menu before anything else of the frame is
    /// done; whether it did
    pub(super) fn right_click_menu(&mut self, cx: &Cx, size: [f32; 2], page: Page) -> bool {
        if self.overlay_open() || self.swap.is_some() {
            return false;
        }
        let Some(at) = cx.ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Secondary).then(|| i.pointer.interact_pos()).flatten()) else { return false };
        let s = self.strip_layout(size);
        let hit = (0..TEAMS).flat_map(|t| (0..s.slots[t].len()).map(move |p| (t, p))).find(|&(t, p)| cx.rect(&s.slots[t][p]).union(cx.rect(&s.surnames[t][p])).contains(at));
        let Some((t, p)) = hit else { return false };
        let cell = focus::cell_at(t, p, self.team_size);
        if self.bar_member(cell).is_none() {
            return false;
        }
        match page {
            Page::Operators => {
                self.of.zone = focus::OpsZone::Bar;
                self.of.cell = cell;
            }
            _ => {
                self.gf.zone = focus::GearZone::Bar;
                self.gf.cell = cell;
            }
        }
        self.open_item_menu(cell);
        self.item_menu.is_some()
    }

    /// Whether a menu or the biography is drawn over the page
    pub(super) fn overlay_open(&self) -> bool {
        self.give.is_some() || self.kits.is_some() || self.bio_open || self.item_menu.is_some() || self.sort_open || self.card_menu.is_some() || self.country_open || self.help.is_some() || self.tile_menu.is_some() || self.kit_pop.is_some() || self.auto_kit_menu
    }

    /// A click on a team's header or on its empty place: the man selected goes there
    pub(super) fn team_click(&mut self, team: usize) {
        if self.modal_open() || !roster_model::has_room(&self.plan, team, self.team_size) {
            return;
        }
        let Some(k) = self.sel else { return };
        let Some(op) = self.ops.get(k).cloned() else { return };
        match rp::on_roster(&self.plan, &op).filter(|_| !op.reserve) {
            Some(m) => {
                if rp::add_to_team_of(&mut self.plan, m, team, self.team_size) {
                    self.note = Some(format!("{} moved to {}", Self::surname(&op.name), self.team_word(team)));
                }
            }
            None => {
                self.target = team;
                self.ops_primary(k);
            }
        }
    }

    /// Puts the bar's ring on a place that holds a man (the kitted one first); nothing to do when the bar is empty
    pub(super) fn fix_bar_cell(&mut self, page: Page) {
        let (on_bar, cell) = if page == Page::Operators { (self.of.zone == focus::OpsZone::Bar, self.of.cell) } else { (self.gf.zone == focus::GearZone::Bar, self.gf.cell) };
        if !on_bar || self.bar_member(cell).is_some() {
            return;
        }
        let bar = roster_model::bar(&self.plan);
        let home = |m: usize| bar.iter().enumerate().find_map(|(t, men)| men.iter().position(|x| *x == m).map(|p| focus::cell_at(t, p, self.team_size)));
        let first = bar.iter().enumerate().find_map(|(t, men)| (!men.is_empty()).then(|| focus::cell_at(t, 0, self.team_size)));
        let to = if page == Page::Gear { home(self.member).or(first) } else { first };
        if let Some(to) = to {
            if page == Page::Operators { self.of.cell = to } else { self.gf.cell = to }
        }
    }

    /// Whether the header's tabs take clicks: not behind a dialog, the biography or a pending swap
    pub(super) fn tabs_live(&self) -> bool {
        !self.modal_open()
    }

    /// The device used last, for the prompts
    pub fn set_device(&mut self, device: Device) {
        self.device = device;
    }

    /// The prompts' pictures (read from `addons`) and the set they show
    pub fn set_prompts(&mut self, addons: &Path, set: prompts::Set) {
        if self.glyphs.borrow().root() != addons.join("prompts").join("kenney") {
            self.glyphs = RefCell::new(Glyphs::new(addons));
        }
        self.prompt_set = set;
    }

    /// The name a prompt shows for a pad button: the button itself, or its key when the keyboard was used last
    pub(super) fn cap(&self, label: &str) -> String {
        key_label(self.device, label)
    }

    /// The pad's actions for the next frame
    pub fn set_pad(&mut self, actions: Vec<Action>) {
        self.pending_pad = actions;
    }

    /// Takes member `idx` off the roster; the gear screen stays on the same man
    pub(super) fn remove_member(&mut self, idx: usize) -> bool {
        if !rp::remove_from_roster(&mut self.plan, idx) {
            return false;
        }
        self.revision += 1;
        if idx < self.member {
            self.member -= 1;
        }
        self.member = self.member.min(self.plan.members.len().saturating_sub(1));
        // The man the gear screen showed may be another now: what it knew of him is dropped
        self.synced = None;
        self.pin = None;
        true
    }

    /// Show GEAR on the man in place `i` of a team
    pub fn show_man(&mut self, team: usize, i: usize) {
        let mut of_team: Vec<(i32, usize)> = self.plan.members.iter().enumerate().filter(|(_, m)| m.team == team as i32).map(|(k, m)| (m.slot, k)).collect();
        of_team.sort_unstable();
        if let Some(&(_, k)) = of_team.get(i) {
            self.member = k;
            self.synced = None;
            self.pin = None;
        }
    }

    /// The men on the roster, as the plan holds them
    pub fn plan_members(&self) -> Vec<crate::plan::Member> {
        self.plan.members.clone()
    }

    /// Whether the roster is still exactly the men a picked plan brought
    pub fn from_pick(&self) -> bool {
        self.imported.as_ref().is_some_and(|m| *m == self.plan.members)
    }

    /// Takes the picked plan's men off the roster when nobody has changed them since; an edited roster stays. The player's
    /// own choice (the mission's own plan chosen): a change of the roster (`revision`)
    pub fn drop_pick_roster(&mut self) {
        if self.from_pick() {
            self.revision += 1;
        }
        self.leave_pick_roster();
    }

    /// `drop_pick_roster` as the list's housekeeping (the mission or difficulty changed, or the chosen file went): not
    /// counted as a change of the roster, so a PLAY of the next mission waiting for its list still starts
    pub fn leave_pick_roster(&mut self) {
        self.auto_added = None;
        if self.from_pick() {
            self.plan.members.clear();
            self.member = 0;
            self.sel = None;
            self.synced = None;
            self.pin = None;
        }
        self.imported = None;
        self.pick_kit.clear();
    }

    /// Puts a plan's men on the roster (the roster bar shows them, the player changes them from there)
    pub fn load_roster(&mut self, members: Vec<crate::plan::Member>) {
        // A new roster: a proposal made on the old one is gone (B must never take off men it did not put on)
        self.auto_added = None;
        // A plan with more men than the team size and the roster hold: those past them stay off, each named
        let mut fits = Plan { members, ..Plan::default() };
        let left = roster_model::trim(&mut fits, self.team_size, self.roster_total());
        if !left.is_empty() {
            self.note = Some(left_note(&left, self.team_size));
        }
        let members = fits.members;
        self.put_roster(members);
    }

    /// The team size, from the one in force up, that holds `members` as the game's planning left them
    pub fn size_holding(&self, members: &[crate::plan::Member]) -> usize {
        let plan = Plan { members: members.to_vec(), ..Plan::default() };
        let bar = roster_model::bar(&plan);
        let fits = |size: &usize| bar.iter().all(|t| t.len() <= *size) && members.len() <= rp::roster_cap(*size, rp::MOST_ON_ROSTER);
        (self.team_size..=crate::plan::MOST_TEAM_SIZE).find(fits).unwrap_or(crate::plan::MOST_TEAM_SIZE)
    }

    /// `load_roster` with nobody left off: the squad as it comes back from planning
    pub fn put_roster(&mut self, members: Vec<crate::plan::Member>) {
        self.auto_added = None;
        self.pick_kit.clear();
        for m in members.iter().filter(|m| m.weapons.iter().any(|w| !w.eq_ignore_ascii_case("none.wpn"))) {
            let Some(op) = rp::operative_of(&self.ops, m).and_then(|k| self.ops.get(k)) else { continue };
            let specialty = op.specialty.to_ascii_uppercase();
            if !self.pick_kit.iter().any(|(s, _)| *s == specialty) {
                self.pick_kit.push((specialty, pick_kit_text(m)));
            }
        }
        self.imported = Some(members.clone());
        self.plan.members = members;
        self.revision += 1;
        self.target = roster_model::next_target(&self.plan, 0, self.team_size);
        self.member = 0;
        self.sel = None;
        self.synced = None;
        self.pin = None;
    }

    /// Men put on as AUTO puts them: a change of the roster that is no plan's
    #[cfg(test)]
    pub(super) fn put_men(&mut self, members: Vec<crate::plan::Member>) {
        self.plan.members = members;
        self.revision += 1;
    }

    pub fn members(&self) -> usize {
        self.plan.members.len()
    }

    /// Whether the roster has anyone to play
    pub fn can_play(&self) -> bool {
        self.header.play_ready.unwrap_or(!self.plan.members.is_empty() && !self.header.mission.is_empty())
    }

    /// What AUTO takes a weapon file for, by the slot icon it names
    fn gun_of(&self, file: Option<&String>) -> super::auto_squad::Gun {
        use super::auto_squad::Gun;
        let icon = file.and_then(|f| self.cat.weapon_text(f)).and_then(|t| super::gear_model::slot_icon(&t));
        match icon.map(|i| super::gear_model::class_word(&i)).as_deref() {
            Some("SHOTGUN") => Gun::Shotgun,
            Some("SNIPER") => Gun::Sniper,
            _ => Gun::Long,
        }
    }

    /// The gun operative `k` would be added with: the first of the kit `kit_text` gives him
    fn gun_of_kit(&self, k: usize) -> super::auto_squad::Gun {
        let mut man = crate::plan::Member::default();
        let read = self.kit_text(k).is_some_and(|text| crate::shell::kit_page::apply_kit_file(&mut man, &text, &self.cat));
        self.gun_of(man.weapons.first().filter(|_| read))
    }

    pub(super) fn kit_text(&self, k: usize) -> Option<String> {
        let from_tables = match &self.header.campaign_kits {
            Some(kits) => roster_model::campaign_kit_text(&self.dp, kits, self.ops.get(k)?),
            None => self.header.kit_type.as_deref().and_then(|t| roster_model::kit_text(&self.dp, t, self.ops.get(k)?)),
        };
        // With no tables, a man gets the kit of a picked man of his own specialty; none when the pick has none
        let specialty = self.ops.get(k)?.specialty.to_ascii_uppercase();
        from_tables.or_else(|| self.pick_kit.iter().find(|(s, _)| *s == specialty).map(|(_, kit)| kit.clone()))
    }

    // ------------------------------------------------------------------------ art

    /// A picture of the game's: `name` as a bitmap, in a texture (None when the game has none)
    pub(super) fn tex(&mut self, ctx: &egui::Context, name: &str, nearest: bool) -> Option<egui::TextureHandle> {
        self.tex_with(ctx, name, nearest, false, false)
    }

    /// The same with its black ground made clear (`uniform::BLACK_LIMIT`): the picture sits on its panel
    pub(super) fn tex_clear(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
        self.tex_with(ctx, name, false, false, true)
    }

    /// A picture already loaded in colour (the page drew it), with no loading
    pub(super) fn tex_cached(&self, name: &str) -> Option<egui::TextureHandle> {
        self.tex.get(&(name.to_string(), 0)).cloned().flatten()
    }

    /// A picture already loaded with its black made clear (`tex_clear`), for a painter with no `&mut self`
    pub(super) fn tex_cached_clear(&self, name: &str) -> Option<egui::TextureHandle> {
        self.tex.get(&(name.to_string(), 1 << 2)).cloned().flatten()
    }

    /// The same drawn grey and dark, for a man who is not fit
    pub(super) fn tex_grey(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureHandle> {
        self.tex_with(ctx, name, false, true, false)
    }

    fn tex_with(&mut self, ctx: &egui::Context, name: &str, nearest: bool, grey: bool, clear: bool) -> Option<egui::TextureHandle> {
        let key = (name.to_string(), u8::from(nearest) | (u8::from(grey) << 1) | (u8::from(clear) << 2));
        if let Some(t) = self.tex.get(&key) {
            return t.clone();
        }
        let t = super::briefing::picture_rgba(&self.dp, name).map(|(w, h, mut px)| {
            // The head is found once, on the picture as read, beside its texture
            self.fits.entry(name.to_ascii_lowercase()).or_insert_with(|| Some((facefit::head_box(&facefit::grey_of(&px), w, h), w, h)));
            // And the figure on its black ground (a uniform's picture), as read
            self.figures.entry(name.to_ascii_lowercase()).or_insert_with(|| (super::uniform::figure_box(&px, w, h), w, h));
            if clear {
                super::uniform::clear_black(&mut px);
            }
            if grey {
                for c in px.chunks_exact_mut(4) {
                    let l = ((c[0] as u32 * 30 + c[1] as u32 * 59 + c[2] as u32 * 11) / 100) as f32 * 0.45;
                    c[..3].fill(l as u8);
                }
            }
            let [r, g, b, _] = facefit::ground(&px, w, h);
            self.grounds.insert(key.clone(), Color32::from_rgb(r, g, b));
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            ctx.load_texture(format!("og:{name}:{}", key.1), img, if nearest { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR })
        });
        self.tex.insert(key, t.clone());
        t
    }

    // ------------------------------------------------------------------------ colours and words

    pub(super) fn colour(&self, key: &str) -> Color32 {
        let [r, g, b] = self.tables.colour(Some(key));
        Color32::from_rgb(r, g, b)
    }

    pub(super) fn team_colour(&self, team: usize) -> Color32 {
        self.colour(rp::TEAM_COLOURS[team.min(TEAMS - 1)])
    }

    /// The ink on a team's colour: white on blue and red, dark on green and gold
    pub(super) fn on_team(&self, team: usize) -> Color32 {
        if team < 2 { Color32::WHITE } else { BG }
    }

    /// Which teams the plan PLAY will use can start (`launch_plan::starts`); None when no plan is known
    pub fn set_starts(&mut self, starts: Option<[bool; TEAMS]>) {
        self.starts = starts;
    }

    /// Whether `team` can be started by the plan PLAY will use (any team while no plan is known)
    pub fn can_start(&self, team: usize) -> bool {
        self.starts.is_none_or(|s| s.get(team).copied().unwrap_or(false))
    }

    /// The word under a team the plan cannot start
    pub fn team_hint(&self, team: usize) -> Option<&'static str> {
        (!self.can_start(team)).then_some(NO_START_HINT)
    }

    /// PLAY's refusal of a team with men and no start: the game's own planning prompt with the team's name, or our
    /// words when the game's strings do not hold it
    pub fn no_start_words(&self, team: usize) -> String {
        match self.tables.strings.get(NO_START_PROMPT) {
            Some(words) => format!("{words} ({})", self.team_word(team)),
            None => super::launch_plan::no_start(team),
        }
    }

    pub(super) fn team_word(&self, team: usize) -> String {
        self.tables.text(rp::TEAM_KEYS[team.min(TEAMS - 1)]).to_ascii_uppercase()
    }

    /// The health word of a state, and its colour
    pub(super) fn health_word(&self, health: u8) -> (String, Color32) {
        let (key, colour) = match health {
            0 => ("OPS_HEALTH_READY", "RSC_PMR_HEALTH_HEALTHY"),
            1 => ("OPS_HEALTH_WOUNDED", "RSC_PMR_HEALTH_WOUNDED"),
            2 => ("OPS_HEALTH_INCAPACITATED", "RSC_PMR_HEALTH_INCAPACITATED"),
            _ => ("OPS_HEALTH_DEAD", "RSC_PMR_HEALTH_DEAD"),
        };
        (self.tables.text(key).to_ascii_uppercase(), self.colour(colour))
    }

    // ------------------------------------------------------------------------ drawing helpers

    /// The painter for this frame
    pub(super) fn ink<'a>(&'a self, cx: &'a Cx) -> Ink<'a> {
        Ink { cx, face: &self.face }
    }

    /// Text in the game's font at the listed size
    pub(super) fn say(&self, cx: &Cx, listed: u32, at: Pos2, align: Align, text: &str, colour: Color32) {
        self.ink(cx).say(listed, at, align, text, colour);
    }

    pub(super) fn text_w(&self, cx: &Cx, listed: u32, text: &str) -> f32 {
        self.ink(cx).text_w(listed, text)
    }

    /// Body text in egui's own font, wrapped to `rect` and cut at `rows` lines
    pub(super) fn body(&self, cx: &Cx, rect: Rect, size: f32, rows: usize, text: &str, colour: Color32) {
        self.ink(cx).body(rect, size, rows, text, colour);
    }

    /// A long text in `area`, with a scroll bar at its right when it does not fit (the wheel over it, a drag of the
    /// thumb). Whether it has more than shows
    pub(super) fn text_scroll(&self, ui: &egui::Ui, cx: &Cx, id: &str, area: Rect, size: f32, text: &str, colour: Color32, top: &mut f32) -> bool {
        let u = cx.u;
        let track = Rect::from_min_max(Pos2::new(area.right() - lay::SCROLL_BAR_W * u, area.top()), area.max);
        let words = Rect::from_min_max(area.min, Pos2::new(track.left() - lay::SCROLL_BAR_W * u, area.bottom()));
        let height = self.ink(cx).body_scrolled(words, size, text, colour, *top);
        let more = height > area.height();
        *top = top.clamp(0.0, (height - area.height()).max(0.0));
        if more && !self.overlay_open() {
            widgets::scrollbar(&self.ink(cx), ui, egui::Id::new(id), area, track, area.height(), height, top, &[]);
        }
        more
    }

    /// A line of the game's font in a box, centred up and down
    pub(super) fn say_in(&self, cx: &Cx, listed: u32, r: Rect, align: Align, pad: f32, text: &str, colour: Color32) {
        self.ink(cx).say_in(listed, r, align, pad, text, colour);
    }

    pub(super) fn fill(&self, cx: &Cx, r: Rect, colour: Color32) {
        self.ink(cx).fill(r, colour);
    }

    pub(super) fn round(&self, cx: &Cx, r: Rect, radius: f32, colour: Color32) {
        self.ink(cx).round(r, radius, colour);
    }

    pub(super) fn outline(&self, cx: &Cx, r: Rect, width: f32, colour: Color32) {
        self.ink(cx).outline(r, width, colour);
    }

    /// The one focus ring: 2u FOCUS, 3u outside the element
    pub(super) fn ring(&self, cx: &Cx, r: Rect) {
        if !self.watch_ring {
            self.ink(cx).ring(r);
        }
    }

    /// The frame's actions while the ring is on the header's Watch toggle: A switches it, Down and B go back into the page,
    /// the page's own moves and buttons wait. A press of the mouse, and an AUTO squad waiting for its answer, take the ring
    /// off it. What is left for the page, and what was asked
    pub(super) fn watch_acts(&mut self, ctx: &egui::Context, acts: Vec<Action>) -> (Vec<Action>, Out) {
        if self.overlay_open() || self.auto_pending() || ctx.input(|i| i.pointer.any_pressed()) {
            self.watch_ring = false;
        }
        let mut out = Out::Stay;
        let mut rest = Vec::new();
        for a in acts {
            match a {
                a if !self.watch_ring => rest.push(a),
                Action::Confirm => out = Out::Watch,
                Action::Move(focus::Dir::Down) | Action::Back => self.watch_ring = false,
                Action::Move(_) | Action::X | Action::Y | Action::Menu => {}
                a => rest.push(a),
            }
        }
        (rest, out)
    }

    /// A picture in a rectangle, kept in proportion and centred
    pub(super) fn picture_in(&self, cx: &Cx, tex: &egui::TextureHandle, r: Rect, scale: f32) {
        self.ink(cx).picture_in(tex, r, scale);
    }

    /// A prompt for a pad label ("A", "LT RT", "Hold X"): its pictures in the set shown, else its keycap; nothing
    /// on a pad set with no picture for it. Returns the width used
    pub(super) fn keycap(&self, cx: &Cx, at: Pos2, key: &str) -> f32 {
        self.prompt(cx, at, key, false, true)
    }

    /// The same on an ACCENT button: the pictures in ON_ACCENT
    pub(super) fn keycap_on_accent(&self, cx: &Cx, at: Pos2, key: &str) -> f32 {
        self.prompt(cx, at, key, true, true)
    }

    /// The width `keycap` uses for a label
    pub(super) fn keycap_w(&self, cx: &Cx, key: &str) -> f32 {
        self.prompt(cx, Pos2::ZERO, key, false, false)
    }

    fn prompt(&self, cx: &Cx, at: Pos2, key: &str, on_accent: bool, paint: bool) -> f32 {
        let set = self.prompt_set;
        let Some(acts) = prompt_actions(key, set) else { return self.text_keycap(cx, at, key, paint) };
        // A pad set shows a label only when it has a picture for each of its parts
        if set != prompts::Set::Keys && acts.iter().any(|&a| prompts::file(set, a).is_none()) {
            return 0.0;
        }
        let ink = self.ink(cx);
        let mut g = self.glyphs.borrow_mut();
        let mut x = at.x;
        for (i, &a) in acts.iter().enumerate() {
            if i > 0 {
                x += PROMPT_GAP * cx.u;
            }
            let label = input::binding(a).label;
            x += if paint { prompts::draw(&ink, &mut g, set, Pos2::new(x, at.y), a, label, on_accent) } else { prompts::width(&ink, &mut g, set, a, label) };
        }
        x - at.x
    }

    /// A keycap: a small box with the key's name in it
    fn text_keycap(&self, cx: &Cx, at: Pos2, key: &str, paint: bool) -> f32 {
        prompts::keycap(&self.ink(cx), at, &self.cap(key), paint)
    }

    // ------------------------------------------------------------------------ the header

    /// The tabs the header shows
    fn header_tabs(&self) -> Vec<Page> {
        let mut tabs = Page::ALL[..if self.header.plan_tab { 5 } else { 4 }].to_vec();
        tabs.extend(self.header.players_tab.then_some(Page::Players));
        tabs
    }

    /// Where the header's parts are at a window size, with the labels and prompts measured
    pub(super) fn header_parts(&self, ink: &Ink, g: &mut Glyphs, set: prompts::Set, size: [f32; 2]) -> HeaderParts {
        let u = ink.cx.u;
        let mut key_w = |a: Action| prompts::width(ink, g, set, a, input::binding(a).label);
        let keys = [key_w(Action::LB), key_w(Action::RB)];
        let (watch_key, play_key) = (if self.watch_unkeyed.get() { 0.0 } else { key_w(Action::Watch) }, key_w(Action::Start));
        let widths: Vec<f32> = self.header_tabs().iter().map(|p| ink.text_w(TAB_TEXT, p.word())).collect();
        let l = lay::header(size, &widths, ink.text_w(TAB_TEXT, HOME_WORD), keys);
        // The watch toggle sits left of the block, and both right of RB: the block's texts are cut to the room left
        let gap = if watch_key > 0.0 { INSET * u } else { 0.0 };
        let watch_w = INSET * u + watch_key + gap + ink.text_w(WATCH_TEXT, WATCH_WORD) + INSET * u;
        let play_left = l.play.x;
        let right = play_left - GROUP_GAP * u;
        let left = l.rb.right() + GROUP_GAP * u + watch_w + GROUP_GAP * u;
        let texts = self.block_texts(ink, size, right, left);
        let block = texts.as_ref().map(|t| lay::mission_block(size, right, self.block_widths(ink, t)));
        let watch_right = block.map_or(play_left, |b| b.well.x) - GROUP_GAP * u;
        let watch = lay::watch_toggle(size, watch_right, watch_w);
        HeaderParts { lay: l, block, watch, play_key, texts }
    }

    /// The mission block's texts, cut to their room: each to the most a text takes, then together to what is left
    /// between `left` and `right` once the block's own parts are counted
    fn block_texts(&self, ink: &Ink, size: [f32; 2], right: f32, left: f32) -> Option<(String, String, String, u32)> {
        if self.header.mission.is_empty() {
            return None;
        }
        let u = ink.cx.u;
        let one = lay::block_one_line(u);
        let name_size = if one { KIND_TEXT } else { NAME_TEXT };
        let most = lay::BLOCK_TEXT_MOST * u;
        let name = lay::fit(&self.header.mission.to_ascii_uppercase(), most, |t| ink.text_w(name_size, t));
        let kind = lay::fit(&self.header.mode.to_ascii_uppercase(), most, |t| ink.text_w(KIND_TEXT, t));
        let word = self.header.difficulty.to_ascii_uppercase();
        let bare = (String::new(), String::new(), word.clone(), name_size);
        let chrome = lay::mission_block(size, right, self.block_widths(ink, &bare)).well.w;
        let room = (right - left - chrome).max(0.0);
        let (nw, kw) = (ink.text_w(name_size, &name), ink.text_w(KIND_TEXT, &kind));
        let (name_room, kind_room) = lay::block_text_rooms(u, room, [nw, kw]);
        let name = lay::fit(&name, name_room, |t| ink.text_w(name_size, t));
        let kind = lay::fit(&kind, kind_room, |t| ink.text_w(KIND_TEXT, t));
        Some((name, kind, word, name_size))
    }

    /// What the mission block holds, measured
    fn block_widths(&self, ink: &Ink, texts: &(String, String, String, u32)) -> lay::BlockWidths {
        let (name, kind, word, name_size) = texts;
        let medal = self.header.medal_row.and_then(|r| self.medal(&ink.cx.ctx, r)).map_or([0.0; 2], |t| (t.size_vec2() * MEDAL_SCALE * ink.cx.u).into());
        lay::BlockWidths { name: ink.text_w(*name_size, name), kind: ink.text_w(KIND_TEXT, kind), word: ink.text_w(NAME_TEXT, word), medal }
    }

    /// A difficulty's medal: its row of the level list's medal strip, the strip's clear colour taken out and cut to
    /// the medal's own pixels
    pub(super) fn medal(&self, ctx: &egui::Context, row: u32) -> Option<egui::TextureHandle> {
        self.medals
            .borrow_mut()
            .entry(row)
            .or_insert_with(|| {
                // The difficulty list's own strip and icon count, as the game's menus declare them
                let (strip, icons) = self.medal_strip.clone()?;
                let path = self.dp.find_in(&crate::shell::assets::BITMAP_DIRS, &strip, "rsb")?;
                let rsb = crate::rsb::read(&path).ok()?;
                let px = rsb.to_rgba8_keyed_solid(self.tables.transparent());
                let (w, h, px) = medal_cut(rsb.width as usize, rsb.height as usize, &px, row, icons)?;
                Some(ctx.load_texture(format!("og:medal:{row}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::NEAREST))
            })
            .clone()
    }

    /// The flow header: the HOME crumb, the tabs between their shoulder prompts, the watch toggle, the mission block and
    /// PLAY with its key. What it was asked to do, if anything
    pub(super) fn draw_header(&self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, page: Page) -> Out {
        let cx = ink.cx;
        let u = cx.u;
        let size = [ui.max_rect().width(), ui.max_rect().height()];
        // On PLAN the watch key is the view's, so the toggle shows no key there
        self.watch_unkeyed.set(page == Page::Plan);
        let parts = self.header_parts(ink, g, set, size);
        let l = &parts.lay;
        let mut out = Out::Stay;
        let band = cx.rect(&lay::page_grid(size).header);
        ink.fill(band, PANEL);
        cx.p.hline(band.x_range(), band.bottom(), Stroke::new(1.0, LINE));
        let key_at = |r: Rect| Pos2::new(r.left(), r.center().y - prompts::KEYCAP_H * u / 2.0);
        let word_at = |r: Rect, listed: u32| Pos2::new(r.left(), r.center().y - self.face.height(&cx.ctx, listed, u) / 2.0);
        // HOME, the rule, the tabs between LB and RB
        let crumb = cx.rect(&l.crumb);
        let resp = ui.interact(crumb, egui::Id::new("crumb-home"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ink.say(TAB_TEXT, word_at(crumb, TAB_TEXT), Align::Min, HOME_WORD, if resp.hovered() { TEXT } else { DIM });
        if resp.clicked() && self.tabs_live() {
            out = Out::Home;
        }
        ink.fill(cx.rect(&l.divider), LINE);
        prompts::draw(ink, g, set, key_at(cx.rect(&l.lb)), Action::LB, input::binding(Action::LB).label, false);
        prompts::draw(ink, g, set, key_at(cx.rect(&l.rb)), Action::RB, input::binding(Action::RB).label, false);
        for (w, r) in self.header_tabs().iter().zip(&l.tabs) {
            let rect = cx.rect(r);
            let on = *w == page;
            ink.say(TAB_TEXT, word_at(rect, TAB_TEXT), Align::Min, w.word(), if on { TEXT } else { DIM });
            if on {
                ink.fill(Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - 2.0 * u), egui::vec2(rect.width(), TAB_FOOT * u)), ACCENT);
            }
            if !w.live() {
                continue;
            }
            let resp = ui.interact(rect, egui::Id::new(("tab", w.word())), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() && !on && self.tabs_live() {
                out = Out::Tab(*w);
            }
        }
        // PLAYERS has the mission on the page and a PLAY of its own
        if page == Page::Players {
            return out;
        }
        // The watch toggle: chosen when on
        let watch = cx.rect(&parts.watch);
        let resp = ui.interact(watch, egui::Id::new("header-watch"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = self.header.watch;
        ink.round(watch, super::tokens::RADIUS, if on { SELECTED } else { RAISED });
        if on {
            ink.fill(Rect::from_min_max(Pos2::new(watch.left(), watch.bottom() - TAB_FOOT * u), watch.max), ACCENT);
        } else if resp.hovered() {
            cx.p.rect_stroke(watch, super::tokens::RADIUS * u, Stroke::new(u.max(1.0), super::tokens::HOVER), StrokeKind::Inside);
        }
        let kw = if self.watch_unkeyed.get() { 0.0 } else { prompts::draw(ink, g, set, key_at(watch) + egui::vec2(INSET * u, 0.0), Action::Watch, input::binding(Action::Watch).label, false) };
        let tx = watch.left() + INSET * u + kw + if kw > 0.0 { INSET * u } else { 0.0 };
        ink.say(WATCH_TEXT, Pos2::new(tx, word_at(watch, WATCH_TEXT).y), Align::Min, WATCH_WORD, if on { TEXT } else { DIM });
        if resp.clicked() && self.tabs_live() {
            out = Out::Watch;
        }
        if self.watch_ring {
            ink.ring(watch);
        }
        // The mission block: name over type (one line on small windows), a rule, the medal and the difficulty
        if let (Some(b), Some((name, kind, word, name_size))) = (parts.block, parts.texts.clone()) {
            let well = cx.rect(&b.well);
            ink.round(well, super::tokens::RADIUS, BG);
            cx.p.rect_stroke(well, super::tokens::RADIUS * u, Stroke::new(u.max(1.0), LINE), StrokeKind::Inside);
            ink.say(name_size, cx.rect(&b.name).left_top(), Align::Min, &name, TEXT);
            ink.say(KIND_TEXT, cx.rect(&b.kind).left_top(), Align::Min, &kind, DIM);
            ink.fill(cx.rect(&b.rule), LINE);
            if let Some(t) = self.header.medal_row.and_then(|r| self.medal(&cx.ctx, r)) {
                cx.p.image(t.id(), cx.rect(&b.medal), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
            ink.say(NAME_TEXT, cx.rect(&b.word).left_top(), Align::Min, &word, TEXT);
        }
        // PLAY: filled when it is the page's one primary, outlined beside a page's own; its key inside
        let play = cx.rect(&l.play);
        let ready = self.can_play();
        let filled = ready && self.header.play_primary;
        ink.round(play, super::tokens::RADIUS, if filled { ACCENT } else { RAISED });
        if ready && !filled {
            cx.p.rect_stroke(play, super::tokens::RADIUS * u, Stroke::new(u.max(1.0), ACCENT), StrokeKind::Inside);
        }
        let kw = prompts::draw(ink, g, set, key_at(play) + egui::vec2(INSET * u, 0.0), Action::Start, input::binding(Action::Start).label, filled);
        let centre = play.left() + INSET * u + kw + (play.width() - INSET * u - kw) / 2.0;
        let colour = if filled { ON_ACCENT } else if ready { TEXT } else { DIM };
        ink.say(TAB_TEXT, Pos2::new(centre, word_at(play, TAB_TEXT).y), Align::Center, "PLAY", colour);
        let resp = ui.interact(play, egui::Id::new("play"), Sense::click());
        if ready && !self.overlay_open() && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            out = Out::Play;
        }
        out
    }

    // ------------------------------------------------------------------------ the roster bar

    /// What the bar's prompt strip says for the focused zone
    pub(super) fn prompts(&self, page: Page) -> Vec<(&'static str, &'static str)> {
        // A dialog shows only its own keys: the screen under it takes none
        if self.bio_open {
            return vec![("B", "Close")];
        }
        if self.watch_ring {
            return vec![("A", "Watch mode"), ("B", "Back")];
        }
        if page == Page::Gear && self.kits.is_some() {
            return vec![("A", "Confirm"), ("B", "Cancel")];
        }
        if page == Page::Gear && self.give.is_some() {
            return vec![("A", "Give"), ("B", "Cancel")];
        }
        self.zone_prompts(page)
    }

    /// The man the focus is on, when he is on the roster: the card lit in the gallery, or the face lit in the bar
    pub(super) fn focused_member(&self, page: Page) -> Option<usize> {
        match page {
            Page::Operators if self.of.zone == focus::OpsZone::Grid => {
                let op = self.sel.and_then(|k| self.ops.get(k))?;
                rp::on_roster(&self.plan, op).filter(|_| !op.reserve)
            }
            Page::Operators => self.bar_member(self.of.cell),
            Page::Gear if self.gf.zone == focus::GearZone::Bar => self.bar_member(self.gf.cell),
            _ => None,
        }
    }

    pub(super) fn bar_member(&self, cell: usize) -> Option<usize> {
        let (t, p) = focus::cell_of(cell, self.team_size);
        roster_model::bar(&self.plan)[t].get(p).copied()
    }

    /// Takes a man off the roster and says who left
    pub(super) fn leave(&mut self, member: usize) {
        let who = self.plan.members.get(member).map(|m| Self::surname(&m.name));
        if let Some(who) = who.filter(|_| self.remove_member(member)) {
            self.note = Some(format!("{who} left the roster"));
        }
    }

    /// Moves the man on a bar cell to the next team (Y on the bar); returns the cell he is on now
    pub(super) fn to_next_team(&mut self, cell: usize) -> Option<usize> {
        let (t, p) = focus::cell_of(cell, self.team_size);
        let m = roster_model::bar(&self.plan)[t].get(p).copied()?;
        let next = roster_model::cycle_target(&self.plan, t, self.team_size);
        (next != t && rp::add_to_team_of(&mut self.plan, m, next, self.team_size)).then(|| focus::cell_at(next, roster_model::bar(&self.plan)[next].len().saturating_sub(1), self.team_size))
    }

    fn zone_prompts(&self, page: Page) -> Vec<(&'static str, &'static str)> {
        match page {
            Page::Operators => match self.of.zone {
                focus::OpsZone::Grid => vec![("A", self.grid_main()), ("X", "Biography"), ("Y", "Team"), ("LT RT", "Filter")],
                focus::OpsZone::Bar if self.swap.is_some() => vec![("A", "Swap here"), ("B", "Cancel")],
                focus::OpsZone::Bar => vec![("A", "Select"), ("X", "Make leader"), ("Y", "Next team"), ("B", "Back")],
                focus::OpsZone::Sort => vec![("A", "Sort"), ("B", "Back")],
                focus::OpsZone::Country => vec![("A", "Country"), ("B", "Back")],
                focus::OpsZone::Favs => vec![("A", "Favorites"), ("B", "Back")],
            },
            _ => match self.gf.zone {
                focus::GearZone::Bar => vec![("A", "Operator"), ("Y", "Pin to compare"), ("B", "Back"), ("LT RT", "Operator")],
                focus::GearZone::Slots => vec![("A", "Choose"), ("X", "Give to team"), ("LT RT", "Operator")],
                focus::GearZone::Ammo => vec![("A", "Choose"), ("X", "Give to team"), ("LT RT", "Operator")],
                focus::GearZone::Tabs => vec![("A", "Choose class"), ("X", "Give to team"), ("LT RT", "Operator")],
                focus::GearZone::Compare if self.gf.button == 1 => vec![("A", "Give to team"), ("X", "Give to team"), ("LT RT", "Operator")],
                _ => vec![("A", "Equip"), ("X", "Give to team"), ("Y", "Pin to compare"), ("LT RT", "Operator")],
            },
        }
    }

    /// The roster prompts on the strip's title line (spec 4.7: placed with what they act on): an open dialog's own
    /// keys; with the focus on the strip, its keys and the item menu's; on GEAR elsewhere, Pin to compare and the
    /// operator switch. The page's own actions are its action row's
    pub(super) fn strip_prompts(&self, page: Page) -> Vec<(&'static str, &'static str)> {
        let dialog = self.bio_open || (page == Page::Gear && (self.kits.is_some() || self.give.is_some()));
        if dialog {
            return self.prompts(page);
        }
        // The one-man give waits for a face: A gives, B leaves it
        if page == Page::Gear && self.give_pick.is_some() {
            return vec![("A", "Give"), ("B", "Cancel")];
        }
        // The action row has the ring: its own items say what A does, the strip says nothing
        if page == Page::Operators && self.row_focus.is_some() {
            return Vec::new();
        }
        let on_strip = match page {
            Page::Operators => self.of.zone == focus::OpsZone::Bar,
            Page::Mission | Page::Briefing => false,
            _ => self.gf.zone == focus::GearZone::Bar,
        };
        if on_strip {
            let mut out = self.zone_prompts(page);
            if self.swap.is_none() && self.focused_member(page).is_some() {
                out.push((input::binding(Action::Menu).label, "Menu"));
            }
            return out;
        }
        // The uniform shown turns by the right stick, or A and D (the device used last draws it)
        // A weapon with a choice of ammunition takes the same keys
        let turn = match (page, self.gf.slot.min(4)) {
            (Page::Gear, 4) => Some((input::binding(Action::Turn(1)).label, "Turn")),
            (Page::Gear, slot @ (0 | 1)) if self.kinds_of(slot).len() > 1 => Some((input::binding(Action::Turn(1)).label, "Ammunition")),
            _ => None,
        };
        let mut out = match page {
            // On a tile, A held opens its menu
            Page::Gear if self.gf.zone == focus::GearZone::Tiles => vec![("Y", "Pin to compare"), (input::binding(Action::Menu).label, "Menu"), ("LT RT", "Operator")],
            // On a loadout slot or its ammunition, A held opens its give menu (the whole kit, all teams, save)
            Page::Gear if matches!(self.gf.zone, focus::GearZone::Slots | focus::GearZone::Ammo) => vec![("Y", "Pin to compare"), (input::binding(Action::Menu).label, "Give menu"), ("LT RT", "Operator")],
            Page::Gear => vec![("Y", "Pin to compare"), ("LT RT", "Operator")],
            _ => Vec::new(),
        };
        out.extend(turn);
        out
    }

    /// The cards OPERATORS shows: the specialty, COUNTRY and FAVORITES filters and the sort
    pub(super) fn shown_cards(&self) -> Vec<usize> {
        let favs = self.favs_only.then_some(&self.favs.operators);
        roster_model::visible(&self.ops, &self.headings, self.specialty, self.sort, self.country.as_deref(), favs)
    }

    /// A double-click on operative `k`'s card: he goes to the selected team, or asks who leaves when the roster is full;
    /// a man already on the roster stays where he is
    pub fn card_double_click(&mut self, k: usize) {
        let Some(op) = self.ops.get(k).cloned() else { return };
        self.sel = Some(k);
        if rp::on_roster(&self.plan, &op).is_some() && !op.reserve {
            return;
        }
        self.ops_primary(k);
    }

    /// A double-click on roster member `m`: he leaves the roster
    pub fn member_double_click(&mut self, m: usize) {
        self.leave(m);
    }

    /// The card menu's width at unit `u`
    pub(super) fn card_menu_width(&self, u: f32) -> f32 {
        ITEM_MENU_W * u
    }

    /// The card menu's rows for operative `k` and what each does
    pub(super) fn card_menu_rows(&self, k: usize) -> Vec<(widgets::MenuItem, CardPick)> {
        let Some(op) = self.ops.get(k) else { return Vec::new() };
        let on = rp::on_roster(&self.plan, op).filter(|_| !op.reserve);
        let room = on.is_some() || self.plan.members.len() < self.roster_total();
        let row = |label: String, act: Option<Action>, enabled: bool| widgets::MenuItem { label, act, enabled };
        let mut rows: Vec<(widgets::MenuItem, CardPick)> = (0..TEAMS)
            .map(|t| {
                let here = on.is_some_and(|m| self.plan.members[m].team == t as i32);
                let enabled = roster_model::fit(op) && room && !here && roster_model::has_room(&self.plan, t, self.team_size);
                (row(format!("Add to {}", title_word(&self.team_word(t))), None, enabled), CardPick::AddTo(t))
            })
            .collect();
        rows.push((row("Make lead".to_string(), None, on.is_some_and(|m| rp::can_promote(&self.plan, m))), CardPick::Lead));
        let fav = if self.favs.has_operator(&op.actor) { "Remove from favorites" } else { "Add to favorites" };
        rows.push((row(fav.to_string(), None, true), CardPick::Favourite));
        rows.push((row("Biography".to_string(), Some(Action::X), true), CardPick::Biography));
        rows.push((row("Gear".to_string(), None, on.is_some()), CardPick::Gear));
        rows
    }

    /// Opens the menu over operative `k`'s card at `at` (page points), kept inside a page of `size`
    pub(super) fn open_card_menu(&mut self, k: usize, at: Pos2, size: [f32; 2]) {
        if self.swap.is_some() || self.overlay_open() {
            return;
        }
        let u = lay::unit(size);
        let w = self.card_menu_width(u);
        let rows = self.card_menu_rows(k).len();
        let h = widgets::menu_row(Pos2::ZERO, w, rows, u).top() + ITEM_MENU_PAD * u;
        let x = at.x.min(size[0] - w).max(0.0);
        let y = if at.y + h > size[1] { (at.y - h).max(0.0) } else { at.y };
        self.card_menu = Some(CardMenu { op: k, at: Pos2::new(x, y) });
    }

    /// Draws the open card menu and does what was picked: `acts` are the frame's actions, the menu's while it is open.
    /// GEAR asks for the GEAR page
    pub(super) fn draw_card_menu(&mut self, ui: &egui::Ui, cx: &Cx, acts: &[Action]) -> Option<Out> {
        let mut menu = self.card_menu?;
        // A menu asked for before the page was drawn opens over its card's middle
        if menu.at.x.is_nan() {
            let at = self.shown_cards().iter().position(|k| *k == menu.op).map(|n| lay::ops(self.page_size).card_rect(n, self.scroll)).map_or(Pos2::ZERO, |c| Pos2::new(c.x + c.w / 2.0, c.y + c.h / 2.0));
            self.card_menu = None;
            let size = self.page_size;
            self.open_card_menu(menu.op, at, size);
            menu = self.card_menu?;
        }
        let rows = self.card_menu_rows(menu.op);
        let items: Vec<widgets::MenuItem> = rows.iter().map(|(it, _)| it.clone()).collect();
        let mut open = true;
        let picked = {
            let ink = Ink { cx, face: &self.face };
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, egui::Id::new("card-menu"), menu.at + cx.origin, self.card_menu_width(cx.u), &items, acts, &mut open)
        };
        if !open {
            self.card_menu = None;
        }
        let k = menu.op;
        let op = self.ops.get(k).cloned()?;
        let on = rp::on_roster(&self.plan, &op).filter(|_| !op.reserve);
        match picked.and_then(|n| rows.get(n).map(|r| r.1))? {
            CardPick::AddTo(team) => match on {
                Some(m) => {
                    if rp::add_to_team_of(&mut self.plan, m, team, self.team_size) {
                        self.note = Some(format!("{} moved to {}", Self::surname(&op.name), self.team_word(team)));
                    }
                }
                None => {
                    let kit = self.kit_text(k);
                    let cap = self.roster_total();
                    if roster_model::add_to_target(&mut self.plan, &self.ops, k, team, self.team_size, cap, kit.as_deref(), &self.cat, &self.tables).is_some() {
                        self.note = Some(format!("{} added to {}", Self::surname(&op.name), self.team_word(team)));
                    }
                }
            },
            CardPick::Lead => {
                if let Some(m) = on.filter(|m| roster_model::make_leader(&mut self.plan, *m)) {
                    let t = self.plan.members[m].team.max(0) as usize;
                    self.note = Some(format!("{} leads {}", Self::surname(&op.name), self.team_word(t)));
                }
            }
            CardPick::Favourite => self.toggle_favourite(k),
            CardPick::Biography => {
                self.sel = Some(k);
                self.bio_open = true;
            }
            CardPick::Gear => {
                if let Some(m) = on {
                    self.member = m;
                    self.synced = None;
                    return Some(Out::Tab(Page::Gear));
                }
            }
        }
        None
    }

    /// Where a card's picture goes in `card` and the part of it shown: every head the same share of the card's width
    /// (None: no head found in the picture)
    pub(super) fn card_face(&self, headshot: &str, card: Rect) -> Option<(Rect, Rect)> {
        let (b, w, h) = self.head_of(headshot)?;
        facefit::clip(facefit::card_uv(b, w, h, [card.width(), card.height()]), card)
    }

    /// The COUNTRY filter: a nationality, or all
    pub(super) fn set_country(&mut self, country: Option<String>) {
        self.country = country;
        self.scroll = 0.0;
        let shown = self.shown_cards();
        self.refocus(&shown);
    }

    /// FAVORITES on or off: the cards of the favourites alone
    pub(super) fn set_favs_only(&mut self, on: bool) {
        self.favs_only = on;
        self.scroll = 0.0;
        let shown = self.shown_cards();
        self.refocus(&shown);
    }

    /// The file the favourites are kept in, read now
    pub fn set_favourites_file(&mut self, path: Option<std::path::PathBuf>) {
        self.favs = path.as_deref().map(favourites::load).unwrap_or_default();
        self.favs_path = path;
    }

    /// Writes the favourites to their file (nothing when none is kept, as in a test)
    pub(super) fn save_favourites(&self) -> std::io::Result<()> {
        match &self.favs_path {
            Some(p) => favourites::save(p, &self.favs),
            None => Ok(()),
        }
    }

    /// Stars or unstars operative `k`, kept at once
    pub(super) fn toggle_favourite(&mut self, k: usize) {
        let Some(op) = self.ops.get(k) else { return };
        let name = Self::surname(&op.name);
        // A file that could not be read (or a newer launcher's) is put aside by this star: the note says so
        let replacing = !self.favs.writable() && self.favs_path.is_some();
        let on = self.favs.toggle_operator(&op.actor.clone());
        if let Err(e) = self.save_favourites() {
            self.note = Some(format!("Favourites not saved: {e}"));
            return;
        }
        let said = if on { format!("{name} added to favorites") } else { format!("{name} removed from favorites") };
        self.note = Some(if replacing { format!("{said}; the favourites file this launcher could not read was replaced, and kept beside the new one") } else { said });
    }

    /// The teams' words, for the drop notes ("GREEN is full")
    fn team_words(&self) -> [String; TEAMS] {
        std::array::from_fn(|t| self.team_word(t))
    }

    /// The pad's pick-up put back: the roster as it was before A picked the man up
    pub(super) fn cancel_carry(&mut self) {
        if let Some(before) = self.carry_from.take() {
            self.plan.members = before;
        }
        self.of.carry = None;
    }

    /// Does what a drop decided: the page's own steps for a new man (his kit) and a star, `dnd::apply` for the rest
    pub(super) fn do_drop(&mut self, e: dnd::Effect, label: &str) {
        let words = |og: &OpsGear, m: usize| Self::surname(&og.plan.members[m].name);
        match e {
            dnd::Effect::Add { op, team } => {
                let kit = self.kit_text(op);
                let cap = self.roster_total();
                if roster_model::add_to_target(&mut self.plan, &self.ops, op, team, self.team_size, cap, kit.as_deref(), &self.cat, &self.tables).is_some() {
                    self.note = Some(format!("{} added to {}", Self::surname(&self.ops[op].name), self.team_word(team)));
                    self.land(rp::on_roster(&self.plan, &self.ops[op]));
                }
            }
            dnd::Effect::SwapIn { op, member } => {
                let kit = self.kit_text(op);
                if roster_model::swap_in(&mut self.plan, member, &self.ops, op, kit.as_deref(), &self.cat, &self.tables) {
                    self.note = Some(format!("{} swapped in", Self::surname(&self.ops[op].name)));
                    self.land(Some(member));
                }
            }
            dnd::Effect::Star { op } => self.toggle_favourite(op),
            dnd::Effect::Remove { member } => self.leave(member),
            other => {
                let m = match other {
                    dnd::Effect::Reorder { member, .. } | dnd::Effect::Move { member, .. } | dnd::Effect::Exchange { member, .. } => member,
                    _ => return,
                };
                if dnd::apply(&other, &mut self.plan, self.team_size) {
                    let t = self.plan.members[m].team.max(0) as usize;
                    self.note = Some(format!("{} {} {}", words(self, m), if label == dnd::SWAP { "swapped onto" } else { "moved to" }, self.team_word(t)));
                    self.land(Some(m));
                }
            }
        }
    }

    /// A man just put somewhere fades in there (none when the style has no animation time: reduced motion)
    fn land(&mut self, member: Option<usize>) {
        self.landed = member.map(|m| (m, self.now));
    }

    /// The drop target under `at` on OPERATORS: a place of a team, a team's column, the FAVORITES chip or the grid
    pub(super) fn target_at(&self, size: [f32; 2], at: Pos2) -> Option<dnd::Target> {
        let s = self.strip_layout(size);
        let inside = |r: &R| at.x >= r.x && at.x <= r.x + r.w && at.y >= r.y && at.y <= r.y + r.h;
        for t in 0..TEAMS {
            for (p, slot) in s.slots[t].iter().enumerate() {
                if inside(slot) || inside(&s.surnames[t][p]) {
                    // An empty team's one wide slot is the team's
                    return Some(if roster_model::bar(&self.plan)[t].is_empty() { dnd::Target::Team(t) } else { dnd::Target::Cell { team: t, place: p } });
                }
            }
            if inside(&s.cols[t]) {
                return Some(dnd::Target::Team(t));
            }
        }
        let l = lay::ops(size);
        if inside(&self.row_favs.unwrap_or(l.favs)) {
            return Some(dnd::Target::Favourites);
        }
        inside(&l.grid).then_some(dnd::Target::Grid)
    }

    /// GEAR's drop target under `at`: a man's face or a team's column on the strip, or a loadout slot
    pub(super) fn gear_target_at(&self, size: [f32; 2], at: Pos2) -> Option<dnd::Target> {
        let inside = |r: &R| at.x >= r.x && at.x <= r.x + r.w && at.y >= r.y && at.y <= r.y + r.h;
        if let Some(i) = lay::gear(size).slots.iter().position(inside) {
            return Some(dnd::Target::Slot(i));
        }
        self.target_at(size, at).filter(|t| matches!(t, dnd::Target::Team(_) | dnd::Target::Cell { .. }))
    }

    /// What dropping `p` on `t` does, by the page the payload is from
    pub(super) fn drop_answer(&self, p: &dnd::Payload, t: &dnd::Target) -> dnd::Drop {
        if is_gear_payload(p) {
            self.gear_answer(p, t)
        } else {
            dnd::rule(p, t, &self.plan, &self.ops, self.team_size, self.roster_total(), &self.team_words())
        }
    }

    /// A drag under way, each frame: Esc (taken as B before the page's actions), a right click or a release end it; a
    /// release on a target that takes it does the drop, on one that refuses says why. Drawn: the targets that can take
    /// it, the one under the pointer with its DROP label and the place lit, and the ghost under the pointer
    pub(super) fn drag_frame(&mut self, cx: &Cx, size: [f32; 2], page: Page) {
        // Esc, a right press, the pointer leaving the window or the window losing the focus end a drag
        let (pos, released, cancel, down, right_down) = cx.ctx.input(|i| {
            let gone = i.events.iter().any(|e| matches!(e, egui::Event::PointerGone | egui::Event::WindowFocused(false)));
            (i.pointer.latest_pos(), i.pointer.primary_released(), i.pointer.button_pressed(egui::PointerButton::Secondary) || i.key_pressed(egui::Key::Escape) || gone, i.pointer.primary_down(), i.pointer.secondary_down())
        });
        if !right_down {
            self.right_spent = false;
        }
        let gear = self.drag.as_ref().is_some_and(is_gear_payload);
        let pos = pos.or_else(|| {
            let s = self.drag_proof.then(|| self.strip_layout(size))?;
            // OPERATORS' picture: GREEN's first place; GEAR's: RED's second man
            let r = if gear { s.slots[1].get(1)? } else { s.slots[2].first()? };
            Some(Pos2::new(r.x + r.w / 2.0, r.y + r.h / 2.0) + cx.origin)
        });
        if !down {
            self.drag_spent = false;
        }
        let Some(payload) = self.drag.clone() else { return };
        // A headless picture's drag has no pointer or window focus of its own: nothing ends it
        let (cancel, released) = (cancel && !self.drag_proof, released && !self.drag_proof);
        if cancel {
            self.drag = None;
            self.drag_spent = down;
            // The right button that cancelled opens no menu when it is let go
            self.right_spent = right_down;
            return;
        }
        let at = pos.map(|p| p - cx.origin);
        // A face on GEAR has the teams' strip only: the grid and the FAVORITES chip are OPERATORS'
        let target = at.and_then(|p| if gear || page != Page::Operators { self.gear_target_at(size, p) } else { self.target_at(size, p) });
        let answer = target.map(|t| self.drop_answer(&payload, &t));
        if released {
            self.drag = None;
            match answer {
                Some(dnd::Drop::Does(e, _)) if gear => self.do_gear_drop(e),
                Some(dnd::Drop::Does(e, label)) => self.do_drop(e, label),
                Some(dnd::Drop::No(why)) if !why.is_empty() => self.note = Some(why),
                _ => {}
            }
            return;
        }
        if let Some(dnd::Drop::No(why)) = &answer {
            if !why.is_empty() {
                self.note = Some(why.clone());
            }
        }
        self.draw_drag(cx, size, page, &payload, target, answer.as_ref(), pos);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_drag(&self, cx: &Cx, size: [f32; 2], page: Page, payload: &dnd::Payload, target: Option<dnd::Target>, answer: Option<&dnd::Drop>, pos: Option<Pos2>) {
        let u = cx.u;
        let p = egui::Painter::new(cx.ctx.clone(), egui::LayerId::new(egui::Order::Foreground, egui::Id::new("ops-drag")), egui::Rect::EVERYTHING);
        let fg = Cx { ctx: cx.ctx.clone(), p, u, origin: cx.origin };
        let s = self.strip_layout(size);
        let takes = |t: dnd::Target| matches!(dnd::rule(payload, &t, &self.plan, &self.ops, self.team_size, self.roster_total(), &self.team_words()), dnd::Drop::Does(..));
        let hovered_team = match target {
            Some(dnd::Target::Team(t) | dnd::Target::Cell { team: t, .. }) => Some(t),
            _ => None,
        };
        let live = matches!(answer, Some(dnd::Drop::Does(..)));
        if is_gear_payload(payload) {
            self.draw_gear_drag(&fg, size, payload, target, answer, pos);
            return;
        }
        for t in 0..TEAMS {
            let col = fg.rect(&s.cols[t]);
            let colour = self.team_colour(t);
            let can = takes(dnd::Target::Team(t)) || (0..s.slots[t].len()).any(|p| takes(dnd::Target::Cell { team: t, place: p }));
            if hovered_team == Some(t) && live {
                fg.p.rect_stroke(col, 0.0, Stroke::new(DROP_BORDER * u, colour), StrokeKind::Inside);
                // The DROP label: a tag in the team's colour on the column's top edge (a collapsed column is too narrow
                // for it inside)
                if let Some(dnd::Drop::Does(_, label)) = answer {
                    let word = format!("DROP: {label}");
                    let tag = Rect::from_min_size(Pos2::new(col.left(), col.top() - DROP_TAG_H * u), egui::vec2(self.text_w(&fg, TEAM_TEXT, &word) + 2.0 * TAG_PAD * u, DROP_TAG_H * u));
                    fg.p.rect_filled(tag, 0.0, colour);
                    self.say_in(&fg, TEAM_TEXT, tag, Align::Min, TAG_PAD * u, &word, self.on_team(t));
                }
                if let Some(dnd::Target::Cell { place, .. }) = target {
                    if let Some(slot) = s.slots[t].get(place) {
                        let r = fg.rect(slot);
                        fg.p.rect_filled(r, 0.0, colour.gamma_multiply(DROP_TINT));
                        fg.p.rect_stroke(r, 0.0, Stroke::new(DROP_BORDER * u, colour), StrokeKind::Inside);
                    }
                }
            } else if can {
                fg.p.rect_stroke(col, 0.0, Stroke::new(u.max(1.0), colour), StrokeKind::Inside);
            }
        }
        if matches!(payload, dnd::Payload::Face { .. }) && page == Page::Operators {
            let grid = fg.rect(&lay::ops(size).grid);
            let w = if target == Some(dnd::Target::Grid) { DROP_BORDER * u } else { u.max(1.0) };
            fg.p.rect_stroke(grid, 0.0, Stroke::new(w, LINE), StrokeKind::Inside);
            if target == Some(dnd::Target::Grid) {
                self.say_in(&fg, TEAM_TEXT, Rect::from_min_size(grid.min, egui::vec2(grid.width(), BODY_LINE * u)), Align::Max, 8.0 * u, &format!("DROP: {}", dnd::REMOVE), TEXT);
            }
        }
        // The ghost: the man's headshot, 75% under the pointer
        let op = match payload {
            dnd::Payload::Operator(k) => self.ops.get(*k),
            dnd::Payload::Face { member } => self.plan.members.get(*member).and_then(|m| rp::operative_of(&self.ops, m)).and_then(|k| self.ops.get(k)),
            _ => None,
        };
        if let (Some(op), Some(at)) = (op, pos) {
            let r = Rect::from_center_size(at, egui::vec2(GHOST[0] * u, GHOST[1] * u));
            let tint = Color32::from_white_alpha(GHOST_ALPHA);
            if let Some(t) = self.tex_cached(&op.headshot) {
                let (dest, uv) = self.card_face(&op.headshot, r).unwrap_or((r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
                fg.p.image(t.id(), dest, uv, tint);
            } else {
                fg.p.rect_filled(r, 0.0, RAISED.gamma_multiply(GHOST_ALPHA as f32 / 255.0));
            }
        }
    }

    /// The level's own cap on the men in all (MaxOperatives, LONE WOLF's one): None when the level sets none
    pub fn level_cap(&self) -> Option<usize> {
        self.auto_cap
    }

    /// What AUTO builds from: the picked plan's men, for its teams, places and specialties (none: the level's most men
    /// spread over the teams with a start),
    /// the level's most men (None: the roster's), the mission and difficulty whose objectives ask for specialists
    pub fn set_auto_source(&mut self, men: Vec<crate::plan::Member>, cap: Option<usize>, mission: Option<(String, crate::mission::Difficulty)>) {
        // Another mission: a proposal made for the one before is gone
        if mission != self.auto_mission {
            self.auto_added = None;
        }
        self.auto_men = men;
        self.auto_cap = cap;
        self.auto_mission = mission;
    }

    /// Whether an AUTO proposal is waiting for A (keep), X (keep, OPERATORS) or B (undo)
    pub fn auto_pending(&self) -> bool {
        self.auto_added.is_some()
    }

    /// The members drawn as proposed (55%, the dashed outline, the AUTO tag)
    pub fn auto_shown(&self) -> Vec<usize> {
        let Some(added) = &self.auto_added else { return Vec::new() };
        (0..self.plan.members.len()).filter(|&m| added.iter().any(|(a, n)| self.plan.members[m].actor == *a && self.plan.members[m].name == *n)).collect()
    }

    /// Runs AUTO for the roster (`only_team`: a team's own AUTO); `keep` makes it at once, with no proposal to answer.
    /// Men already on the roster stay; AUTO fills empty places only
    pub fn run_auto(&mut self, only_team: Option<usize>, keep: bool) {
        // A proposal waiting is kept before another is made
        self.auto_added = None;
        if only_team.is_some_and(|t| !self.can_start(t)) {
            self.note = Some(NO_START_HINT.to_string());
            return;
        }
        let teams: Vec<usize> = (0..TEAMS).filter(|t| self.can_start(*t)).collect();
        let total = self.roster_total();
        let cap = total;
        // The objectives' needs; a mission whose conditions cannot be read asks for no specialist, and the note says so
        let read = self.auto_mission.as_ref().map(|(m, d)| super::auto_squad::needs_for(m, *d));
        let unread = matches!(read, Some(None));
        let needs = read.flatten().unwrap_or_default();
        let p = super::auto_squad::auto_squad(&self.auto_men, &self.plan, &self.ops, &self.headings, cap, self.team_size, &teams, &needs, only_team, &super::auto_squad::Guns { of: &|k| self.gun_of_kit(k), held: &|m| self.gun_of(m.weapons.first()) });
        let mut added = Vec::new();
        for &(team, _, k) in &p.places {
            let kit = self.kit_text(k);
            if roster_model::add_to_target(&mut self.plan, &self.ops, k, team, self.team_size, total, kit.as_deref(), &self.cat, &self.tables).is_some() {
                if let Some(m) = rp::on_roster(&self.plan, &self.ops[k]) {
                    added.push((self.plan.members[m].actor.clone(), self.plan.members[m].name.clone()));
                }
            }
        }
        self.note = Some(if unread { format!("{}; the mission's objectives could not be read, so no specialist was chosen", p.note) } else { p.note });
        if !added.is_empty() {
            self.revision += 1;
            self.target = roster_model::next_target(&self.plan, 0, self.team_size);
            if !keep {
                self.auto_added = Some(added);
            }
        }
    }

    /// A on a proposal: the men stay, as if added one by one
    pub fn auto_keep(&mut self) {
        self.auto_added = None;
    }

    /// B on a proposal: the proposed men leave, the roster is as it was
    pub fn auto_undo(&mut self) {
        let Some(added) = self.auto_added.take() else { return };
        self.plan.members.retain(|m| !added.iter().any(|(a, n)| m.actor == *a && m.name == *n));
        self.member = self.member.min(self.plan.members.len().saturating_sub(1));
        self.synced = None;
        self.revision += 1;
        self.target = roster_model::next_target(&self.plan, 0, self.team_size);
        self.note = Some("Auto squad undone".to_string());
    }

    /// The frame's actions through AUTO: AUTO (G, the pad's View) proposes; with a proposal waiting, A keeps it, X keeps
    /// it and opens OPERATORS, B undoes it. The rest go on to the page
    pub(super) fn auto_actions(&mut self, acts: Vec<Action>) -> (Vec<Action>, Option<Out>) {
        let mut rest = Vec::new();
        let mut out = None;
        for a in acts {
            match a {
                // A man picked up, or a drag under way, holds the roster: AUTO waits
                Action::Auto if self.of.carry.is_some() || self.drag.is_some() => {}
                Action::Auto => self.run_auto(None, false),
                Action::Confirm if self.auto_pending() => self.auto_keep(),
                Action::X if self.auto_pending() => {
                    self.auto_keep();
                    out = Some(Out::Tab(Page::Operators));
                }
                Action::Back if self.auto_pending() => self.auto_undo(),
                a => rest.push(a),
            }
        }
        (rest, out)
    }

    /// What the strip's AUTO and a team's AUTO asked
    pub(super) fn strip_auto(&mut self, out: Option<StripOut>) {
        if self.of.carry.is_some() || self.drag.is_some() {
            return;
        }
        match out {
            Some(StripOut::Auto) => self.run_auto(None, false),
            Some(StripOut::AutoTeam(t)) => self.run_auto(Some(t), false),
            _ => {}
        }
    }

    /// Sets the places a team has (the team_size setting, 4 to 6). Men past the new size on a team, or past the
    /// roster's new total, leave it, each named in the bar's note
    pub fn set_team_size(&mut self, size: usize) {
        let size = size.clamp(crate::plan::TEAM_SIZE, crate::plan::MOST_TEAM_SIZE);
        // A proposal made at another size is gone
        if size != self.team_size {
            self.auto_added = None;
        }
        self.team_size = size;
        let cap = self.roster_total();
        let left = roster_model::trim(&mut self.plan, self.team_size, cap);
        if !left.is_empty() {
            self.note = Some(left_note(&left, self.team_size));
            self.revision += 1;
            self.member = self.member.min(self.plan.members.len().saturating_sub(1));
            self.sel = None;
            self.synced = None;
            self.pin = None;
        }
        self.target = roster_model::next_target(&self.plan, self.target, self.team_size);
    }

    /// The men a mission takes in all: `roster_cap` (the game's eight at its four a team, else every place of the four
    /// teams), and no more than the level's own cap (its MaxOperatives count, LONE WOLF's one) at any size
    pub(super) fn roster_total(&self) -> usize {
        let total = rp::roster_cap(self.team_size, rp::MOST_ON_ROSTER);
        self.auto_cap.map_or(total, |c| c.min(self.team_size * TEAMS))
    }

    /// The strip's layout for this roster at a window size
    pub(super) fn strip_layout(&self, size: [f32; 2]) -> lay::Strip {
        let order = roster_model::bar(&self.plan);
        lay::strip(size, self.team_size, std::array::from_fn(|t| order[t].len().min(self.team_size)))
    }

    /// A step along the strip from `cell`: to the next place with a man, the way asked; with nobody on the strip, to the
    /// next team's one place. Stays at the ends
    pub(super) fn strip_step(&self, cell: usize, d: focus::Dir) -> usize {
        let last = focus::cells(self.team_size) - 1;
        let order = roster_model::bar(&self.plan);
        let anyone = order.iter().any(|t| !t.is_empty());
        let shown = |c: usize| {
            let (t, p) = focus::cell_of(c, self.team_size);
            if anyone { p < order[t].len() } else { p == 0 }
        };
        let mut c = cell;
        loop {
            c = match d {
                focus::Dir::Left if c > 0 => c - 1,
                focus::Dir::Right if c < last => c + 1,
                _ => return cell,
            };
            if shown(c) {
                return c;
            }
        }
    }

    /// The item menu's rows for member `m`: Remove, then Move to each other team (greyed when it is full)
    fn item_rows(&self, m: usize) -> (Vec<widgets::MenuItem>, Vec<ItemPick>) {
        let team = self.plan.members.get(m).map_or(0, |x| x.team.max(0) as usize);
        let mut items = vec![widgets::MenuItem { label: "Remove".to_string(), act: Some(Action::Remove), enabled: true }];
        let mut picks = vec![ItemPick::Remove];
        for t in (0..TEAMS).filter(|t| *t != team) {
            items.push(widgets::MenuItem { label: format!("Move to {}", self.team_word(t)), act: None, enabled: roster_model::has_room(&self.plan, t, self.team_size) });
            picks.push(ItemPick::Move(t));
        }
        (items, picks)
    }

    /// Opens the item menu on the man on strip cell `cell` (held A, M, or a right-click); nothing on an empty place
    pub(super) fn open_item_menu(&mut self, cell: usize) {
        if let Some(member) = self.bar_member(cell).filter(|_| self.swap.is_none()) {
            self.item_menu = Some(ItemMenu { member, cell });
        }
    }

    /// Where the item menu opens over strip cell `cell`: its top left and its width, above the slot and inside the window
    pub(super) fn item_menu_at(&self, size: [f32; 2], cell: usize, rows: usize) -> (Pos2, f32) {
        let s = self.strip_layout(size);
        let u = s.u;
        let (t, p) = focus::cell_of(cell, self.team_size);
        let slot = s.slots[t.min(TEAMS - 1)].get(p).or(s.slots[t.min(TEAMS - 1)].first()).copied().unwrap_or_default();
        let w = ITEM_MENU_W * u;
        let h = widgets::menu_row(Pos2::ZERO, w, rows, u).top() + ITEM_MENU_PAD * u;
        let x = slot.x.min(size[0] - lay::MARGIN * u - w).max(0.0);
        (Pos2::new(x, (slot.y - ITEM_MENU_GAP * u - h).max(0.0)), w)
    }

    /// Draws the open item menu and does what was picked in it: `acts` are the frame's pad and key actions, the menu's
    /// while it is open
    pub(super) fn draw_item_menu(&mut self, ui: &egui::Ui, cx: &Cx, size: [f32; 2], acts: &[Action]) {
        let Some(menu) = self.item_menu else { return };
        // The menu is its man's on his place: if the place holds no one, or someone else, it closes
        if self.bar_member(menu.cell) != Some(menu.member) {
            self.item_menu = None;
            return;
        }
        let (items, picks) = self.item_rows(menu.member);
        let (at, w) = self.item_menu_at(size, menu.cell, items.len());
        let at = at + cx.origin;
        let mut open = true;
        let picked = {
            let ink = Ink { cx, face: &self.face };
            let mut g = self.glyphs.borrow_mut();
            widgets::menu(&ink, &mut g, self.prompt_set, ui, egui::Id::new("strip-item-menu"), at, w, &items, acts, &mut open)
        };
        if !open {
            self.item_menu = None;
        }
        match picked.and_then(|n| picks.get(n).copied()) {
            Some(ItemPick::Remove) => self.leave(menu.member),
            Some(ItemPick::Move(team)) => {
                if rp::add_to_team_of(&mut self.plan, menu.member, team, self.team_size) {
                    let who = Self::surname(&self.plan.members[menu.member].name);
                    self.note = Some(format!("{who} moved to {}", self.team_word(team)));
                    let cell = focus::cell_at(team, roster_model::bar(&self.plan)[team].len().saturating_sub(1), self.team_size);
                    self.of.cell = cell;
                    self.gf.cell = cell;
                }
            }
            None => {}
        }
    }

    /// The roster strip (spec 4.7): the rule, the title line (MISSION ROSTER, the count, the roster's prompts, the news,
    /// AUTO at the right end) and the four team columns. A click on a place or on AUTO is returned; the x on a face is
    /// done here. A right-click (the item menu) is taken before the page's actions (`right_click_menu`)
    pub(super) fn draw_strip(&mut self, ui: &egui::Ui, cx: &Cx, size: [f32; 2], page: Page) -> Option<StripOut> {
        let s = self.strip_layout(size);
        let u = cx.u;
        let mut out = None;
        cx.p.hline(cx.origin.x..=cx.origin.x + size[0], cx.origin.y + s.rule_y, Stroke::new(1.0, LINE));
        // The title line
        let title = cx.rect(&s.title);
        let ty = title.center().y - self.face.height(&cx.ctx, TITLE_TEXT, u) / 2.0;
        self.say(cx, TITLE_TEXT, Pos2::new(title.left(), ty), Align::Min, ROSTER_WORD, TEXT);
        let n = self.plan.members.len();
        let total = self.roster_total();
        let mut x = title.left() + self.text_w(cx, TITLE_TEXT, ROSTER_WORD) + COUNT_GAP * u;
        let count = format!("{n} / {total}");
        self.say(cx, TITLE_TEXT, Pos2::new(x, ty), Align::Min, &count, if n >= total { ACCENT } else { DIM });
        x += self.text_w(cx, TITLE_TEXT, &count) + PROMPTS_GAP * u;
        let note_box = cx.rect(&s.note);
        let key_y = title.center().y - prompts::KEYCAP_H * u / 2.0;
        let body_y = title.center().y - BODY_LINE * u / 2.0;
        for (key, label) in self.strip_prompts(page) {
            // A held pad button says so after its words ("Menu (hold)"); its prompt is the button alone
            let label = &match label_actions(key).as_deref() {
                Some([a]) => prompts::held_words(self.prompt_set, *a, label),
                _ => label.to_string(),
            };
            let kw = self.keycap_w(cx, key);
            let lw = self.body_width(cx, label);
            if x + kw + PROMPT_LABEL_GAP * u + lw > note_box.right() {
                break;
            }
            self.keycap(cx, Pos2::new(x, key_y), key);
            if kw > 0.0 {
                x += kw + PROMPT_LABEL_GAP * u;
            }
            self.body(cx, Rect::from_min_size(Pos2::new(x, body_y), egui::vec2(lw + 4.0, BODY_LINE * u)), 14.0, 1, label, BODY);
            x += lw + PROMPTS_GAP * u;
        }
        let hint = (n == 0 && page == Page::Operators).then(|| format!("Add up to {total} operators, {} to a team.", self.team_size));
        if let Some(note) = self.note.as_ref().or(self.header.last.as_ref()).or(hint.as_ref()) {
            let w = note_box.right() - x;
            if w > 0.0 {
                self.body(cx, Rect::from_min_size(Pos2::new(x, body_y), egui::vec2(w, BODY_LINE * u)), 14.0, 1, note, DIM);
            }
        }
        // AUTO: the prompt and the word, in a raised button
        let auto = cx.rect(&s.auto);
        let (kw, live) = self.auto_look(cx);
        self.round(cx, auto, super::tokens::RADIUS, RAISED);
        let words = self.text_w(cx, TEAM_TEXT, AUTO_WORD);
        let gap = if kw > 0.0 { PROMPT_LABEL_GAP * u } else { 0.0 };
        let left = auto.center().x - (kw + gap + words) / 2.0;
        if live {
            let resp = ui.interact(auto, egui::Id::new("strip-auto"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.hovered() {
                cx.p.rect_stroke(auto, super::tokens::RADIUS * u, Stroke::new(u.max(1.0), super::tokens::HOVER), StrokeKind::Inside);
            }
            self.keycap(cx, Pos2::new(left, auto.center().y - prompts::KEYCAP_H * u / 2.0), input::binding(Action::Auto).label);
            if resp.clicked() && !self.overlay_open() {
                out = Some(StripOut::Auto);
            }
        }
        self.say_in(cx, TEAM_TEXT, Rect::from_min_max(Pos2::new(left + kw + gap, auto.top()), auto.max), Align::Min, 0.0, AUTO_WORD, if live { TEXT } else { DIM });
        // The team columns
        let order = roster_model::bar(&self.plan);
        let on_ops = page == Page::Operators;
        let selected_member = match page {
            Page::Operators => self.sel.and_then(|k| self.ops.get(k)).and_then(|op| rp::on_roster(&self.plan, op).filter(|_| !op.reserve)),
            Page::Mission | Page::Briefing => None,
            _ => Some(self.member),
        };
        let focus_cell = match page {
            Page::Operators => (self.of.zone == focus::OpsZone::Bar && self.row_focus.is_none()).then_some(self.of.cell),
            Page::Mission => self.mission_cell,
            Page::Briefing => None,
            _ => (self.gf.zone == focus::GearZone::Bar).then_some(self.gf.cell),
        };
        let mut leaving = None;
        for t in 0..TEAMS {
            let men = &order[t];
            let colour = self.team_colour(t);
            let rule = cx.rect(&s.colour_rules[t]);
            if men.is_empty() {
                self.fill(cx, Rect::from_min_size(rule.min, egui::vec2(rule.width(), u.max(1.0))), LINE);
            } else {
                self.fill(cx, rule, colour);
            }
            // The header: the name (a click takes the man selected there), the count, the team's AUTO
            let name_r = cx.rect(&s.names[t]);
            let word = self.team_word(t);
            let shown = lay::fit(&word, name_r.width(), |w| self.text_w(cx, TEAM_TEXT, w));
            self.say_in(cx, TEAM_TEXT, name_r, Align::Min, 0.0, &shown, if men.is_empty() { DIM } else { TEXT });
            if ui.interact(name_r, egui::Id::new(("team", t)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() && on_ops {
                self.team_click(t);
            }
            if !men.is_empty() {
                self.say_in(cx, TEAM_TEXT, cx.rect(&s.counts[t]), Align::Max, 0.0, &format!("{} / {}", men.len(), self.team_size), DIM);
            }
            let ta = cx.rect(&s.team_autos[t]);
            let hovered = if live {
                let resp = ui.interact(ta, egui::Id::new(("team-auto", t)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() && !self.overlay_open() {
                    out = Some(StripOut::AutoTeam(t));
                }
                resp.hovered()
            } else {
                false
            };
            cx.p.rect_stroke(ta, super::tokens::TAG_RADIUS * u, Stroke::new(u.max(1.0), if hovered { super::tokens::HOVER } else { LINE }), StrokeKind::Inside);
            self.say_in(cx, SMALL_TEXT, ta, Align::Center, 0.0, AUTO_WORD, if hovered { TEXT } else { DIM });
            let target_here = on_ops && self.target == t && self.plan.members.len() < total && roster_model::has_room(&self.plan, t, self.team_size);
            for (p, (slot, surname)) in s.slots[t].iter().zip(&s.surnames[t]).enumerate() {
                let face = cx.rect(slot);
                let name_r = cx.rect(surname);
                let n = focus::cell_at(t, p, self.team_size);
                let member = men.get(p).copied();
                let focused = focus_cell == Some(n) && !self.overlay_open();
                let hit = face.union(name_r);
                // A face can be dragged to another place or another team (on OPERATORS to the grid as well)
                let sense = if member.is_some() { Sense::click_and_drag() } else { Sense::click() };
                let resp = ui.interact(hit, egui::Id::new(("cell", n)), sense).on_hover_cursor(CursorIcon::PointingHand);
                if let Some(m) = member.filter(|_| resp.drag_started() && !self.overlay_open() && self.of.carry.is_none() && !self.drag_spent) {
                    self.drag = Some(dnd::Payload::Face { member: m });
                }
                match member {
                    Some(m) => {
                        let is_sel = Some(m) == selected_member;
                        self.draw_face(cx, face, p, m, is_sel, page);
                        let full = Self::surname(&self.plan.members[m].name);
                        let (shown, cut) = widgets::name_fit(&self.ink(cx), &full, name_r.width());
                        self.say(cx, SMALL_TEXT, Pos2::new(name_r.center().x, name_r.top()), Align::Center, &shown, if focused || is_sel { TEXT } else { BODY });
                        if cut {
                            widgets::name_tip(&self.ink(cx), &resp, focused, &full);
                        }
                    }
                    None => {
                        cx.p.rect_stroke(face, super::tokens::RADIUS * u, Stroke::new(u.max(1.0), super::tokens::EMPTY_EDGE), StrokeKind::Inside);
                        let next_free = target_here && p == men.len().min(s.slots[t].len() - 1);
                        if next_free {
                            self.say_in(cx, PLUS_TEXT, face, Align::Center, 0.0, "+", DIM);
                        } else if men.is_empty() && self.team_hint(t).is_none() {
                            self.body(cx, Rect::from_center_size(face.center(), egui::vec2(self.body_width(cx, NONE_WORD) + 4.0, BODY_LINE * u)), 14.0, 1, NONE_WORD, DIM);
                        }
                    }
                }
                if focused {
                    self.ring(cx, hit);
                }
                if self.overlay_open() {
                    continue;
                }
                // The second click of a double-click is the double-click's alone
                if resp.clicked() && !resp.double_clicked() {
                    out = Some(StripOut::Cell(t, p));
                }
                // A double-click on a man of the roster on OPERATORS takes him off it
                if let Some(m) = member.filter(|_| resp.double_clicked() && page == Page::Operators) {
                    leaving = Some(m);
                }
                if let Some(m) = member {
                    // A small x on the face under the pointer or the ring: the mouse's quick way to remove him
                    // (by where the pointer is: on the x itself the face under it is no longer the hovered one)
                    if ui.rect_contains_pointer(hit) || focused {
                        let x = Rect::from_min_size(Pos2::new(face.right() - REMOVE_X * u, face.top()), egui::vec2(REMOVE_X * u, REMOVE_X * u));
                        self.fill(cx, x, Color32::from_black_alpha(210));
                        self.say_in(cx, SMALL_TEXT, x, Align::Center, 0.0, "x", TEXT);
                        if ui.interact(x, egui::Id::new(("leave", n)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            leaving = Some(m);
                        }
                    }
                }
            }
            // A team the plan cannot start: the hint once, over its empty places
            if let (true, Some(hint)) = (men.is_empty(), self.team_hint(t)) {
                let across = s.slots[t].iter().map(|slot| cx.rect(slot)).reduce(|a, b| a.union(b));
                // Inside its outlined place, centred, as "none" is
                if let Some(across) = across {
                    self.ink(cx).body_centred(across, 8.0 * u, 14.0, HINT_ROWS, hint, DIM);
                }
            }
        }
        if let Some(m) = leaving {
            self.leave(m);
            return None;
        }
        out
    }

    /// Egui's own font's width for a line of body text at 14
    pub(super) fn body_width(&self, cx: &Cx, text: &str) -> f32 {
        cx.p.layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0 * cx.u.max(0.75)), BODY).size().x
    }

    /// Where the head is in a headshot already loaded (its box, and the picture's width and height)
    pub(super) fn head_of(&self, name: &str) -> Option<([u32; 4], u32, u32)> {
        self.fits.get(&name.to_ascii_lowercase()).copied().flatten()
    }

    /// One face of the strip: the headshot cut to the same head size as every other face, LEAD, health, the chosen
    /// man's ACCENT foot, and on GEAR the class icon of his primary
    /// A man's face cut square, on his picture's own ground (a face cut past the picture's edge shows that there, not
    /// black); grey when he is not fit
    pub(super) fn face_picture(&mut self, cx: &Cx, face: Rect, op: Option<&Operative>, tint: Color32) {
        let head_name = op.map(|o| o.headshot.clone()).unwrap_or_default();
        let unfit = op.is_some_and(|o| !roster_model::fit(o));
        let tex = if unfit { self.tex_grey(&cx.ctx, &head_name) } else { self.tex(&cx.ctx, &head_name, false) };
        let ground = self.grounds.get(&(head_name.clone(), u8::from(unfit) << 1)).copied().unwrap_or(Color32::BLACK);
        cx.p.rect_filled(face, 0.0, ground);
        if let (Some(t), Some((b, w, h))) = (&tex, self.head_of(&head_name)) {
            if let Some((dest, uv)) = facefit::clip(facefit::square_uv(b, w, h), face) {
                cx.p.image(t.id(), dest, uv, tint);
            }
        }
    }

    fn draw_face(&mut self, cx: &Cx, face: Rect, place: usize, member: usize, selected: bool, page: Page) {
        let u = cx.u;
        let op = rp::operative_of(&self.ops, &self.plan.members[member]).and_then(|k| self.ops.get(k)).cloned();
        // A man AUTO proposes: the face at 55%, a dashed outline in the accent and the AUTO tag (the launcher's own look)
        let proposed = self.auto_shown().contains(&member);
        // A man just put down fades in (no fade when the style's animation time is nothing: reduced motion)
        let fade = self.landed.filter(|(m, _)| *m == member).map(|(_, at)| ((self.now - at) / LAND_SECS).clamp(0.0, 1.0) as f32).filter(|f| *f < 1.0 && cx.ctx.global_style().animation_time > 0.0);
        if fade.is_some() {
            cx.ctx.request_repaint();
        }
        let tint = if proposed { Color32::from_white_alpha(PROPOSED_ALPHA) } else { Color32::from_white_alpha(fade.map_or(u8::MAX, |f| (f * u8::MAX as f32) as u8)) };
        self.face_picture(cx, face, op.as_ref(), tint);
        if proposed {
            let r = face.shrink(u.max(1.0) / 2.0);
            let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            cx.p.extend(egui::Shape::dashed_line(&corners, Stroke::new(u.max(1.0), ACCENT), DASH * u, DASH * u));
            let w = self.text_w(cx, SMALL_TEXT, AUTO_WORD) + 2.0 * TAG_PAD * u;
            let tag = Rect::from_min_size(Pos2::new(face.right() - w, face.top()), egui::vec2(w, LEAD_TAG[1] * u));
            self.fill(cx, tag, ACCENT);
            self.say_in(cx, SMALL_TEXT, tag, Align::Min, TAG_PAD * u, AUTO_WORD, BG);
        }
        if place == 0 {
            // The tag holds its word whole where the game's font does not scale down (small windows)
            let w = (LEAD_TAG[0] * u).max(self.text_w(cx, SMALL_TEXT, "LEAD") + 2.0 * TAG_PAD * u).min(face.width());
            let tag = Rect::from_min_size(face.min, egui::vec2(w, LEAD_TAG[1] * u));
            self.fill(cx, tag, BG);
            self.say_in(cx, SMALL_TEXT, tag, Align::Min, TAG_PAD * u, "LEAD", BODY);
        }
        if let Some(o) = op.as_ref().filter(|o| o.health > 0 || o.fatigued) {
            let strip = Rect::from_min_max(Pos2::new(face.min.x, face.max.y - LEAD_TAG[1] * u), face.max);
            self.fill(cx, strip, BG);
            let (word, c) = self.health_word(o.health);
            self.say_in(cx, SMALL_TEXT, strip, Align::Min, TAG_PAD * u, &word, c);
        }
        if selected {
            self.fill(cx, Rect::from_min_max(Pos2::new(face.min.x, face.max.y - CHOSEN_FOOT * u), face.max), ACCENT);
        }
        if page == Page::Gear {
            let file = self.plan.members[member].weapons.first().cloned().unwrap_or_default();
            if let Some(icon) = self.entries[0].iter().find(|e| e.item.file.eq_ignore_ascii_case(&file)).map(|e| e.class.clone()).filter(|c| !c.is_empty()) {
                if let Some(t) = self.tex(&cx.ctx, &icon, true) {
                    let size = egui::vec2(30.0, 20.0) * u.max(1.0).floor();
                    let r = Rect::from_min_size(Pos2::new(face.right() - size.x - 4.0 * u, face.bottom() - size.y - 4.0 * u - CHOSEN_FOOT * u), size);
                    cx.p.rect_filled(r.expand(2.0 * u), 2.0 * u, Color32::from_black_alpha(190));
                    cx.p.image(t.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 0.5)), Color32::WHITE);
                }
            }
        }
    }

    // ------------------------------------------------------------------------ input

    /// The keys and the pad as actions. Letter keys act only when no text field has the focus; a held key
    /// repeats only the moves, so a held Enter cannot confirm twice.
    pub(super) fn actions(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let mut out = std::mem::take(&mut self.pending_pad);
        if egui::Popup::is_any_open(ctx) {
            // The pad cannot work an open list: its B closes it, nothing else gets through to the page
            if out.contains(&Action::Back) {
                egui::Popup::close_all(ctx);
            }
            out.clear();
        }
        if native_owns_keys(ctx) {
            // An open list, or a native control holding the focus, has the keys: Enter and the arrows are the control's
            // own, and Esc closes the list. Esc with the list shut lets go of the control and is Back, as anywhere else
            if !egui::Popup::is_any_open(ctx) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                release_focus(ctx);
                out.push(Action::Back);
            }
            return out;
        }
        if !typing(ctx) {
            ctx.input(|i| out.extend(key_actions(&i.events)));
        }
        out
    }
}

impl OpsGear {
    /// Draws the page and does what it was asked: the header's tabs and PLAY, keys, pad and mouse
    pub fn show(&mut self, root: &mut egui::Ui, header: Header, page: Page) -> Out {
        self.header = header;
        let ctx = root.ctx().clone();
        self.pass = ctx.cumulative_pass_nr();
        self.now = ctx.input(|i| i.time);
        // Whatever the page did to the men or their kits counts as a change (`revision`)
        let before = self.plan.members.clone();
        let mut out = Out::Stay;
        // A drag belongs to the page it started on (OPERATORS' men, GEAR's kit), the pad's pick-up to OPERATORS: on
        // another page it is let go, the roster as it was
        // A GEAR drag, the kit popover and the one-man give end with the roster they began on
        self.end_gear_holds_on_a_new_roster();
        // A headless picture's drag on GEAR carries the man's PRIMARY (OPERATORS' carries a card)
        if self.drag_proof && page != Page::Operators && !self.drag.as_ref().is_some_and(is_gear_payload) {
            if let Some(p) = self.plan.members.get(self.member).map(|m| dnd::Payload::Slot { slot: 0, file: gear_model::file_of(m, 0) }) {
                self.start_gear_drag(p);
            }
        }
        let gear_drag = self.drag.as_ref().is_some_and(is_gear_payload);
        // A face moves in the teams' strip on both pages
        let face_drag = matches!(self.drag, Some(dnd::Payload::Face { .. }));
        if (page == Page::Operators) == gear_drag && !face_drag {
            self.drag = None;
        }
        if page != Page::Operators {
            self.cancel_carry();
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show_inside(root, |ui| {
            let rect = ui.max_rect();
            let size = [rect.width(), rect.height()];
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: rect.min.to_vec2() };
            out = match page {
                Page::Operators => self.show_operators(ui, &cx, size),
                _ => self.show_gear(ui, &cx, size),
            };
        });
        // Leaving the page lets a pick-up go; PLAY keeps the men a proposal put on, as A would
        if matches!(out, Out::Tab(_) | Out::Back | Out::Home | Out::Play) {
            self.drag = None;
            self.cancel_carry();
        }
        if out == Out::Play {
            self.auto_added = None;
        }
        if self.plan.members != before {
            self.revision += 1;
        }
        out
    }
}

/// A word in capitals as a menu shows it: `BLUE` is `Blue`
fn title_word(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + &c.as_str().to_lowercase())
}

/// A kit file's text from a man of a picked plan, the kit a man added later is given when the tables have none
fn pick_kit_text(m: &crate::plan::Member) -> String {
    let q = |v: &str| format!("\"{v}\"");
    let mut out = vec![q(&m.kind), q("Custom Kit")];
    out.extend(m.head_lines.iter().map(|h| q(h)));
    for (n, label) in m.labels.iter().enumerate().take(2) {
        let weapon = m.weapons.get(n).map_or("none.wpn", String::as_str);
        let ammo = m.ammo.get(n).map(String::as_str).unwrap_or_default();
        let count = m.magazines.get(n).copied().unwrap_or(0);
        out.push(if label.ends_with('+') { format!("{} {} {count} {}", q(label), q(weapon), q(ammo)) } else { format!("{} {} {count}", q(label), q(weapon)) });
    }
    out.push(q(&m.uniform));
    out.push(m.models.len().to_string());
    out.extend(m.models.iter().map(|v| q(v)));
    out.push(m.equipment.len().to_string());
    out.extend(m.equipment.iter().map(|(f, n)| format!("{} {n}", q(f))));
    out.join("\n")
}

/// Whether a text field is being typed in (every other focused widget leaves the keys to the screens)
pub(super) fn typing(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused()
}

/// The native controls the launcher draws that work by keyboard (a combo box, a check box, a slider, a difficulty
/// button): each registers its id by name while it is drawn, so the input policy lets them keep the focus. Ones not
/// drawn for a while are forgotten
pub(super) fn native_control(ctx: &egui::Context, id: egui::Id, name: &'static str) {
    let now = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let map = d.get_temp_mut_or_default::<std::collections::HashMap<egui::Id, (&'static str, u64)>>(egui::Id::new("native-controls"));
        map.insert(id, (name, now));
        map.retain(|_, (_, seen)| *seen + 2 >= now);
    });
}

/// How many native controls are registered
pub(super) fn native_count(ctx: &egui::Context) -> usize {
    ctx.data(|d| d.get_temp::<std::collections::HashMap<egui::Id, (&'static str, u64)>>(egui::Id::new("native-controls"))).map_or(0, |m| m.len())
}

/// The name a registered native control has (None: not one the launcher knows)
pub(super) fn native_name(ctx: &egui::Context, id: egui::Id) -> Option<&'static str> {
    ctx.data(|d| d.get_temp::<std::collections::HashMap<egui::Id, (&'static str, u64)>>(egui::Id::new("native-controls"))).and_then(|m| m.get(&id).map(|(n, _)| *n))
}

/// The widget that holds egui's keyboard focus and is not the launcher's own (`keep` names its rings) nor a text
/// field: a native control, whose Enter is its own
pub(super) fn native_focus(ctx: &egui::Context, keep: &dyn Fn(egui::Id) -> bool) -> Option<egui::Id> {
    if typing(ctx) {
        return None;
    }
    ctx.memory(|m| m.focused()).filter(|id| !keep(*id))
}

/// Whether the keys belong to a native control: a list of a combo box is open, or a registered control holds the focus
pub(super) fn native_owns_keys(ctx: &egui::Context) -> bool {
    egui::Popup::is_any_open(ctx) || (!typing(ctx) && ctx.memory(|m| m.focused()).is_some_and(|id| native_name(ctx, id).is_some()))
}

/// The input policy of the screens with their own rings (OPERATORS, GEAR): egui's keyboard focus is kept only for a text
/// field, the controls `keep` names and the registered native controls (a combo box, with its open list); any other widget
/// holding it would take Enter beside the launcher's dispatcher. Returns whether a native control held the focus this
/// frame: its Enter belongs to it, so the caller must not read that Enter as PLAY
pub(super) fn input_policy(ctx: &egui::Context, keep: &dyn Fn(egui::Id) -> bool) -> bool {
    let Some(id) = native_focus(ctx, keep) else { return false };
    if egui::Popup::is_any_open(ctx) || native_name(ctx, id).is_some() {
        return true;
    }
    ctx.memory_mut(|m| m.surrender_focus(id));
    true
}

/// The shoulder presses of a frame (first presses only), the one reader every page uses
pub(super) fn shoulders(events: &[egui::Event]) -> Vec<Action> {
    key_actions(events).into_iter().filter(|a| matches!(a, Action::LB | Action::RB)).collect()
}

/// Takes the keyboard focus from whatever holds it (a page change or a new screen starts with the keys free)
pub(super) fn release_focus(ctx: &egui::Context) {
    ctx.memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
    });
}

/// The header's words in the game's font: the tabs, HOME and PLAY; the mission's name and the difficulty; the game
/// type; the watch toggle
const TAB_TEXT: u32 = 18;
const NAME_TEXT: u32 = 16;
const KIND_TEXT: u32 = 12;
const WATCH_TEXT: u32 = 16;
const HOME_WORD: &str = "HOME";
const WATCH_WORD: &str = "WATCH";
/// The lit tab's foot, in units
const TAB_FOOT: f32 = 4.0;
/// The room inside PLAY and the watch toggle before their key and between the key and the word, in units
const INSET: f32 = 10.0;
/// The room between PLAY, the mission block and the watch toggle, in units
const GROUP_GAP: f32 = 12.0;
/// The medals are drawn at twice their size, each pixel a block
const MEDAL_SCALE: f32 = 2.0;

/// Row `row` of a medal strip (`w` x `h` RGBA, its clear pixels clear), cut to the medal's own pixels: width, height,
/// pixels. None when the row is out of the strip or all clear
fn medal_cut(w: usize, h: usize, px: &[u8], row: u32, icons: u32) -> Option<(usize, usize, Vec<u8>)> {
    let row_h = crate::shell::layout::highlight_row_h(h as u32, icons) as usize;
    if row_h == 0 || px.len() < w * h * 4 {
        return None;
    }
    // The row the shell's list shows for this medal (kept inside the strip's icons), not lit
    let row = crate::shell::layout::highlight_src_row(row, icons, false) as usize;
    let solid = |x: usize, y: usize| px[(y * w + x) * 4 + 3] != 0;
    let ys = row * row_h..(row + 1) * row_h;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in ys {
        for x in (0..w).filter(|x| solid(*x, y)) {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 <= x0 {
        return None;
    }
    let out = (y0..y1).flat_map(|y| px[(y * w + x0) * 4..(y * w + x1) * 4].iter().copied()).collect();
    Some((x1 - x0, y1 - y0, out))
}

/// The roster strip's words: the title and its count, a team's name and count, the small labels (surnames, LEAD,
/// health, a team's AUTO), the "+" of the next free place; the title, AUTO and an empty team's word
const TITLE_TEXT: u32 = 16;
const TEAM_TEXT: u32 = 12;
const SMALL_TEXT: u32 = 10;
const PLUS_TEXT: u32 = 18;
const ROSTER_WORD: &str = "MISSION ROSTER";
const AUTO_WORD: &str = "AUTO";
/// A drag's look: the ghost (a card's headshot, 88x130u at 75%), the border of the target under the pointer and its
/// place's tint, and how long a man put down takes to fade in (the launcher's own design)
const GHOST: [f32; 2] = [88.0, 130.0];
const GHOST_ALPHA: u8 = 191;
const DROP_BORDER: f32 = 2.0;
const DROP_TINT: f32 = 0.35;
const LAND_SECS: f64 = 0.12;
const DROP_TAG_H: f32 = 20.0;
/// A proposed man's face: 55% (the launcher's own look for AUTO's proposal)
const PROPOSED_ALPHA: u8 = 140;
/// The proposal outline's dash and gap
const DASH: f32 = 4.0;
const NONE_WORD: &str = "none";
/// Under a team the plan cannot start, in place of its empty places' word
const NO_START_HINT: &str = "No start in this mission's plan";
/// The hint's lines at most, over a team's places
const HINT_ROWS: usize = 2;
/// The game's string for a team with men and no plan (the planning page's status prompt)
const NO_START_PROMPT: &str = "PMPW_STATUS_PROMPT";
/// The strip's title line, in units: title to count, after the count and between prompts, a prompt to its label, the
/// body text's line
const COUNT_GAP: f32 = 16.0;
const PROMPTS_GAP: f32 = 32.0;
pub(super) const PROMPT_LABEL_GAP: f32 = 8.0;
pub(super) const BODY_LINE: f32 = 22.0;
/// A face's parts, in units: the x that removes him, the LEAD tag (and the health line's height), the tags' text
/// margin, the chosen man's ACCENT foot
const REMOVE_X: f32 = 16.0;
const LEAD_TAG: [f32; 2] = [34.0, 14.0];
const TAG_PAD: f32 = 3.0;
const CHOSEN_FOOT: f32 = 4.0;
/// The item menu over a face, in units: its width, its padding at the foot, its gap above the face
const ITEM_MENU_W: f32 = 210.0;
const ITEM_MENU_PAD: f32 = 4.0;
const ITEM_MENU_GAP: f32 = 8.0;

/// GEAR's windows open when a frame began (`OpsGear::open_before`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OpenBefore {
    pub kits: bool,
    pub give: bool,
    pub kit_pop: bool,
}

/// The actions a prompt's label pictures. The keyboard turns both ways with two keys, and shows both
fn prompt_actions(key: &str, set: prompts::Set) -> Option<Vec<Action>> {
    if set == prompts::Set::Keys && key == input::binding(Action::Turn(1)).label {
        return Some(vec![Action::Turn(-1), Action::Turn(1)]);
    }
    label_actions(key)
}

/// The room between two pictures of one prompt ("LT RT"), in units
const PROMPT_GAP: f32 = 2.0;

/// The actions a prompt's pad label shows: the label's own, else one for each of its words. None when a word has none
fn label_actions(label: &str) -> Option<Vec<Action>> {
    input::label_action(label).map(|a| vec![a]).or_else(|| label.split(' ').map(input::label_action).collect())
}

/// The device used last: the pad when it sent actions (a scroll counts when it starts), the keyboard
/// and mouse when a key or a mouse button was pressed. Tie-break when both come in one frame: a pad button or a
/// direction just pressed (`fresh_move`) is the newer input and wins; a held direction repeating on its own loses to the
/// key or click
pub(super) fn device_after(prev: Device, pad: &[Action], events: &[egui::Event], fresh_move: bool, fresh_scroll: bool) -> Device {
    let fresh = events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, repeat: false, .. } | egui::Event::PointerButton { pressed: true, .. } | egui::Event::MouseWheel { .. }));
    let moved = pad.iter().any(|a| matches!(a, Action::Move(_)));
    // A scroll starting (the deflection that starts it, slow ones too) is the pad; a scroll held on is no new input, so
    // a key or a click under it is the keys'
    let scrolled = fresh_scroll && pad.iter().any(|a| matches!(a, Action::Scroll(_)));
    if pad.iter().any(|a| !matches!(a, Action::Scroll(_) | Action::Move(_))) || scrolled || (moved && (fresh_move || !fresh)) {
        return Device::Pad;
    }
    if events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::PointerButton { pressed: true, .. } | egui::Event::MouseWheel { .. })) {
        return Device::Keys;
    }
    prev
}

/// A key the pages share: the kit slot's number for a saved kit
pub(super) fn kit_slot_label(n: usize) -> String {
    ((n + 1) % kit_page::USER_KITS).to_string()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::shell::kit_page::Item;

    /// The screens over an install with no files: the lists are filled by the test
    pub(in crate::launcher) fn bare(men: &[(&str, &str)]) -> (tempfile::TempDir, OpsGear) {
        let dir = tempfile::tempdir().unwrap();
        let mut og = OpsGear::new(DataPath::plain(dir.path()));
        og.ops = men.iter().map(|(n, s)| Operative { name: format!("{n}, X"), actor: format!("{n}.act"), specialty: s.to_string(), headshot: n.to_lowercase(), ..Operative::default() }).collect();
        og.headings = ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().map(|s| s.to_string()).collect();
        (dir, og)
    }

    pub(in crate::launcher) fn weapons(og: &mut OpsGear) {
        let item = |f: &str, n: u32| Item { token: f.to_string(), file: f.to_string(), count: n, ..Item::default() };
        og.cat = Catalogue::of(vec![item("none.wpn", 0), item("pw_a.wpn", 5), item("pw_b.wpn", 3)], vec![item("none.wpn", 0), item("sw_a.wpn", 2)], vec![item("none.eq", 1), item("ex_frag.eq", 3)], vec![item("u1.eq", 1)]);
        og.entries = [gear_model::load_entries(&og.cat, &og.tables, &og.cat.primary), gear_model::load_entries(&og.cat, &og.tables, &og.cat.secondary)];
    }

    #[test]
    fn a_picked_plans_men_fill_the_roster_and_stay_the_players_to_change() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let man = |n: &str, team: i32, slot: i32| crate::plan::Member { name: n.to_string(), team, slot, ..Default::default() };
        og.load_roster(vec![man("One", 0, 0), man("Two", 0, 1), man("Three", 1, 0)]);
        assert_eq!(og.members(), 3);
        assert_eq!(og.plan_members()[2].name, "Three");
        assert!(og.remove_member(1), "a man from the plan comes off like any other");
        assert_eq!(og.members(), 2);
        og.load_roster((0..12).map(|i| man("X", i % 4, i / 4)).collect());
        assert_eq!(og.members(), rp::MOST_ON_ROSTER, "no more than the roster holds");
    }

    fn picked_men() -> Vec<crate::plan::Member> {
        let man = |n: &str, team: i32, slot: i32| crate::plan::Member {
            name: n.to_string(), team, slot, kit: "Kit".to_string(), kind: "TEAM MEMBER".to_string(), uniform: "u1.eq".to_string(),
            head_lines: vec!["none.bmp".to_string(), "dummy.txt".to_string()], labels: vec!["Primary+".to_string(), "Secondary+".to_string()],
            weapons: vec!["pw_a.wpn".to_string(), "sw_a.wpn".to_string()], magazines: vec![5, 2], ammo: vec![String::new(); 2],
            equipment: vec![("ex_frag.eq".to_string(), 3); 3], ..Default::default()
        };
        vec![man("One", 0, 0), man("Two", 0, 1)]
    }

    #[test]
    fn a_roster_from_a_pick_goes_with_the_pick_but_an_edited_one_stays() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.load_roster(picked_men());
        assert!(og.from_pick());
        og.drop_pick_roster();
        assert_eq!(og.members(), 0, "nobody changed it: it leaves with the pick");
        og.load_roster(picked_men());
        assert!(og.remove_member(1));
        assert!(!og.from_pick(), "a man was taken off: the roster is the player's now");
        og.drop_pick_roster();
        assert_eq!(og.members(), 1);
    }

    #[test]
    fn a_roster_emptied_after_a_pick_is_the_players_empty_roster() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.load_roster(picked_men());
        assert!(og.remove_member(0));
        assert!(og.remove_member(0));
        assert!(!og.from_pick());
        assert_eq!(og.members(), 0);
    }

    #[test]
    fn a_man_added_after_a_pick_gets_the_kit_of_a_picked_man_of_his_own_specialty() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "SNIPER"), ("C", "ASSAULT"), ("D", "RECON")]);
        weapons(&mut og);
        og.header.kit_type = None;
        // The pick brings an assault man with the first weapon and a sniper with the other
        let mut men = picked_men();
        men[0].actor = "A.act".to_string();
        men[1].actor = "B.act".to_string();
        men[1].weapons[0] = "pw_b.wpn".to_string();
        og.load_roster(men);
        let kit = og.kit_text(2);
        assert!(kit.is_some(), "no kit type known: a man of his specialty in the pick stands in");
        roster_model::add_to_target(&mut og.plan, &og.ops, 2, 1, og.team_size, crate::shell::roster_page::roster_cap(og.team_size, crate::shell::roster_page::MOST_ON_ROSTER), kit.as_deref(), &og.cat, &og.tables).unwrap();
        assert_eq!(og.plan.members.last().unwrap().weapons[0], "pw_a.wpn", "the assault man's kit, not the first or the sniper's");
        let sniper = og.kit_text(1).unwrap();
        assert!(sniper.contains("pw_b.wpn"), "the sniper's own");
        assert_eq!(og.kit_text(3), None, "no recon man in the pick: no borrowed kit");
    }

    #[test]
    fn tabs_step_through_five_pages_and_stop_at_the_ends() {
        assert_eq!(Page::ALL, [Page::Mission, Page::Briefing, Page::Operators, Page::Gear, Page::Plan]);
        assert_eq!(Page::Mission.step(1), Page::Briefing);
        assert_eq!(Page::Briefing.step(1), Page::Operators);
        assert_eq!(Page::Operators.step(1), Page::Gear);
        assert_eq!(Page::Gear.step(1), Page::Plan);
        assert_eq!(Page::Plan.step(1), Page::Plan);
        assert_eq!(Page::Mission.step(-1), Page::Mission);
        assert_eq!(Page::Plan.step(-1), Page::Gear);
        assert_eq!(Page::Operators.step(-1), Page::Briefing);
    }

    #[test]
    fn the_shoulders_stop_on_the_briefing_tab() {
        assert!(Page::Briefing.live());
        assert_eq!(Page::Mission.step_live(1), Page::Briefing);
        assert_eq!(Page::Operators.step_live(-1), Page::Briefing);
        assert_eq!(Page::Plan.step_live(1), Page::Plan);
    }

    #[test]
    fn a_shoulder_asks_for_the_next_or_previous_tab_and_the_ends_stay() {
        assert_eq!(tab_for(Page::Mission, &[Action::RB]), Some(Page::Briefing));
        assert_eq!(tab_for(Page::Operators, &[Action::LB]), Some(Page::Briefing));
        assert_eq!(tab_for(Page::Mission, &[Action::LB]), None);
        assert_eq!(tab_for(Page::Gear, &[Action::RB]), Some(Page::Plan));
        assert_eq!(tab_for(Page::Plan, &[Action::RB]), None);
        assert_eq!(tab_for(Page::Gear, &[Action::Confirm, Action::LB]), Some(Page::Operators));
    }

    #[test]
    fn the_ten_kit_keys_are_numbered_one_to_nine_then_nought() {
        let labels: Vec<String> = (0..10).map(kit_slot_label).collect();
        assert_eq!(labels.join(""), "1234567890");
    }

    #[test]
    fn an_empty_roster_cannot_play_and_a_filled_one_can() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "SNIPER")]);
        assert!(!og.can_play());
        og.fill_roster(2);
        assert_eq!(og.members(), 2);
        assert!(!og.can_play(), "no mission is picked");
        og.header.mission = "M".to_string();
        assert!(og.can_play());
    }

    #[test]
    fn a_roster_fills_two_to_a_team_up_to_eight() {
        let names: Vec<(String, &str)> = (0..10).map(|k| (format!("M{k}"), "ASSAULT")).collect();
        let men: Vec<(&str, &str)> = names.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        let (_d, mut og) = bare(&men);
        og.fill_roster(8);
        assert_eq!(og.members(), 8);
        let bar = roster_model::bar(&og.plan);
        assert!(bar.iter().all(|t| t.len() == 2), "{bar:?}");
    }

    fn ten_men() -> (tempfile::TempDir, OpsGear) {
        let names: Vec<(String, &str)> = (0..10).map(|k| (format!("M{k}"), "ASSAULT")).collect();
        let men: Vec<(&str, &str)> = names.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        bare(&men)
    }

    #[test]
    fn the_roster_fills_only_the_teams_the_plan_can_start() {
        let (_d, mut og) = ten_men();
        og.set_starts(Some([true, false, false, false]));
        og.fill_roster(8);
        let bar = roster_model::bar(&og.plan);
        assert_eq!(bar.iter().map(Vec::len).collect::<Vec<_>>(), [rp::MOST_ON_TEAM, 0, 0, 0], "the rest are left off");
        // Three teams with a start: the men in order, two to a team, until each is full
        let (_d, mut og) = ten_men();
        og.set_starts(Some([true, true, true, false]));
        og.fill_roster(8);
        let bar = roster_model::bar(&og.plan);
        assert_eq!(bar.iter().map(Vec::len).collect::<Vec<_>>(), [4, 2, 2, 0]);
    }

    #[test]
    fn a_team_the_plan_cannot_start_says_so_and_one_it_can_does_not() {
        let (_d, mut og) = ten_men();
        assert_eq!(og.team_hint(3), None, "no plan known: nothing is said");
        og.set_starts(Some([true, false, false, false]));
        assert_eq!(og.team_hint(0), None);
        assert_eq!(og.team_hint(3), Some("No start in this mission's plan"));
    }

    #[test]
    fn a_team_with_no_start_is_refused_in_the_stock_words_with_its_name() {
        let (_d, mut og) = ten_men();
        og.tables.strings.insert("PMPW_STATUS_PROMPT".to_string(), "You cannot continue until each active fire team has a plan.".to_string());
        og.tables.strings.insert("PMTW_GOLD".to_string(), "Gold".to_string());
        assert_eq!(og.no_start_words(3), "You cannot continue until each active fire team has a plan. (GOLD)");
        // A hand-placed man on GOLD, with a plan that starts BLUE only: PLAY gives those words
        let base = crate::plan::parse("a.map\nA\nA.THT\n0\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        let gold = crate::plan::Member { name: "G".to_string(), team: 3, slot: 0, ..Default::default() };
        let err = super::super::launch_plan::squad_for_said(None, || Some(base), &[gold], og.team_size, None, &|t| og.no_start_words(t)).unwrap_err();
        assert_eq!(err, "You cannot continue until each active fire team has a plan. (GOLD)");
    }

    #[test]
    fn a_missing_stock_refusal_keeps_our_words() {
        let (_d, og) = ten_men();
        assert_eq!(og.no_start_words(3), "This mission has no start for team 4");
    }

    #[test]
    fn the_roster_filled_for_bt01s_hunt_can_play() {
        let Some(base) = super::super::launch_plan::base_for("MP_BT01_THT", crate::mission::Difficulty::Medium) else {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and BT01's hunt plan is missing");
            return;
        };
        let (_d, mut og) = ten_men();
        og.set_starts(Some(super::super::launch_plan::starts(&base)));
        og.fill_roster(8);
        assert!(og.members() > 0);
        let members = og.plan_members();
        assert!(super::super::launch_plan::squad_for(None, || Some(base), &members).is_ok_and(|p| p.is_some()));
    }

    #[test]
    fn the_prompt_strip_follows_the_focused_zone() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.sel = Some(0);
        assert_eq!(og.prompts(Page::Operators)[0], ("A", "Add"));
        og.fill_roster(1);
        assert_eq!(og.prompts(Page::Operators)[0], ("A", "Remove"));
        og.of.zone = focus::OpsZone::Bar;
        assert!(og.prompts(Page::Operators).iter().any(|p| p.1 == "Make leader"));
        og.swap = Some(0);
        assert_eq!(og.prompts(Page::Operators)[0], ("A", "Swap here"));
        assert_eq!(og.prompts(Page::Gear)[0], ("A", "Choose"), "on a slot A opens the picker");
        og.gf.zone = focus::GearZone::Tiles;
        assert!(og.prompts(Page::Gear).iter().any(|p| p.1 == "Pin to compare"));
    }

    use crate::launcher::focus::Dir;
    use crate::launcher::input::{key_text, label_action, BINDINGS};
    use crate::launcher::pad::Device;
    use egui::{Event, Key, Modifiers};

    fn key(k: Key, repeat: bool) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat, modifiers: Modifiers::NONE }
    }

    /// Every pad label the screens show, over every zone of both pages
    fn shown_labels() -> Vec<String> {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.sel = Some(0);
        let mut all = Vec::new();
        for swap in [None, Some(0)] {
            og.swap = swap;
            for zone in [focus::OpsZone::Grid, focus::OpsZone::Bar] {
                og.of.zone = zone;
                all.extend(og.prompts(Page::Operators).into_iter().map(|p| p.0.to_string()));
            }
        }
        for zone in [focus::GearZone::Bar, focus::GearZone::Slots, focus::GearZone::Tiles, focus::GearZone::Tabs, focus::GearZone::Compare] {
            og.gf.zone = zone;
            all.extend(og.prompts(Page::Gear).into_iter().map(|p| p.0.to_string()));
        }
        all.extend(["LB", "RB", "LT", "RT", "R3", "L3"].map(String::from));
        all.sort();
        all.dedup();
        all
    }

    #[test]
    fn the_keyboards_turn_prompt_shows_both_keys() {
        let right = input::binding(Action::Turn(1)).label;
        assert_eq!(prompt_actions(right, prompts::Set::Keys), Some(vec![Action::Turn(-1), Action::Turn(1)]));
        assert_eq!(prompt_actions("A", prompts::Set::Keys), label_actions("A"));
    }

    #[test]
    fn every_key_a_prompt_shows_does_what_the_prompt_says() {
        for label in shown_labels() {
            for one in label.split(' ') {
                let want = label_action(one).unwrap_or_else(|| panic!("no action for the prompt {one}"));
                let shown = key_label(Device::Keys, one);
                let (k, m) = BINDINGS.iter().flat_map(|b| b.keys).find(|(k, m)| key_text(*k, *m) == shown).unwrap_or_else(|| panic!("{one} shows {shown}, a key nothing listens to"));
                let modifiers = if *m == crate::launcher::input::Mods::Shift { Modifiers::SHIFT } else { Modifiers::NONE };
                let press = Event::Key { key: *k, physical_key: None, pressed: true, repeat: false, modifiers };
                assert_eq!(key_actions(&[press]), vec![want], "{one} -> {shown}");
            }
        }
    }

    #[test]
    fn a_held_key_repeats_the_moves_only() {
        assert_eq!(key_actions(&[key(Key::Enter, false), key(Key::Enter, true), key(Key::Enter, true)]), vec![Action::Confirm]);
        assert!(key_actions(&[key(Key::Enter, true)]).is_empty());
        assert_eq!(key_actions(&[key(Key::ArrowDown, true)]), vec![Action::Move(Dir::Down)]);
    }

    #[test]
    fn the_last_device_used_decides_the_prompts() {
        let click = Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        assert_eq!(device_after(Device::Keys, &[Action::Confirm], &[], false, false), Device::Pad);
        assert_eq!(device_after(Device::Pad, &[], &[key(Key::R, false)], false, false), Device::Keys);
        assert_eq!(device_after(Device::Pad, &[], &[click], false, false), Device::Keys);
        assert_eq!(device_after(Device::Pad, &[Action::Scroll(0.3)], &[], false, false), Device::Pad, "a drifting stick changes nothing");
        assert_eq!(device_after(Device::Keys, &[Action::Scroll(0.3)], &[], false, false), Device::Keys);
        // The stick takes the prompts when a scroll starts, slow ones too; a scroll held on does not take them back from a
        // newer key or click
        assert_eq!(device_after(Device::Keys, &[Action::Scroll(0.4)], &[], false, true), Device::Pad, "a slow scroll's start is the pad");
        assert_eq!(device_after(Device::Keys, &[Action::Scroll(-0.6)], &[], false, true), Device::Pad);
        assert_eq!(device_after(Device::Keys, &[Action::Scroll(0.8)], &[], false, false), Device::Keys, "a scroll held on is no new input");
        assert_eq!(device_after(Device::Pad, &[Action::Scroll(0.8)], &[key(Key::R, false)], false, false), Device::Keys, "a key under a held scroll is the keys'");
        assert_eq!(device_after(Device::Pad, &[], &[], false, false), Device::Pad);
    }

    /// One frame of an egui context over `events`, running `f` in it
    fn frame<R>(ctx: &egui::Context, events: Vec<Event>, mut f: impl FnMut(&mut egui::Ui) -> R) -> R {
        let mut out = None;
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        ctx.run_ui(input, |ui| out = Some(f(ui)));
        out.unwrap()
    }

    #[test]
    fn the_keys_make_their_actions_in_a_real_frame() {
        let ctx = egui::Context::default();
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let acts = frame(&ctx, vec![key(Key::T, false), key(Key::Z, false)], |ui| og.actions(ui.ctx()));
        assert_eq!(acts, vec![Action::Y, Action::LT]);
    }

    #[test]
    fn a_text_field_keeps_its_keys_and_a_page_change_gives_them_back() {
        let ctx = egui::Context::default();
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut text = String::new();
        let field = egui::Id::new("find");
        frame(&ctx, vec![], |ui| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text).id(field));
                r.request_focus();
            });
        });
        frame(&ctx, vec![], |ui| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id(field));
            });
        });
        assert!(typing(&ctx), "the field has the focus");
        assert!(!key_actions(&[key(Key::R, false)]).is_empty(), "R is a key the screens listen to");
        assert!(frame(&ctx, vec![key(Key::R, false)], |ui| og.actions(ui.ctx())).is_empty(), "R is a letter for the field");
        release_focus(&ctx);
        assert!(!typing(&ctx));
        assert!(!frame(&ctx, vec![], |ui| typing(ui.ctx())), "the field no longer holds the keys");
    }

    #[test]
    fn letters_go_to_a_focused_text_box() {
        let ctx = egui::Context::default();
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut text = String::new();
        let field = egui::Id::new("find");
        for _ in 0..2 {
            frame(&ctx, vec![], |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut text).id(field));
                    r.request_focus();
                });
            });
        }
        assert!(typing(&ctx), "the field has the focus");
        for k in [Key::G, Key::V, Key::Z, Key::Slash] {
            assert!(!key_actions(&[key(k, false)]).is_empty(), "{k:?} is a key the screens listen to");
            // The field is drawn each frame, as a page does, so it keeps the focus
            let acts = frame(&ctx, vec![key(k, false)], |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut text).id(field));
                });
                og.actions(ui.ctx())
            });
            assert!(acts.is_empty(), "{k:?} is a letter for the field");
            assert!(typing(&ctx), "{k:?}: the field still has the focus");
        }
    }

    #[test]
    fn a_clicked_button_does_not_take_the_keys_from_the_screens() {
        let ctx = egui::Context::default();
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let at = egui::Pos2::new(50.0, 50.0);
        let click = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
            frame(&ctx, events, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    ui.add(egui::Button::new("a control the size of the corner").min_size(egui::vec2(200.0, 200.0)));
                });
            });
        }
        assert_eq!(frame(&ctx, vec![key(Key::T, false)], |ui| og.actions(ui.ctx())), vec![Action::Y], "T still works after a click on a control");
    }

    #[test]
    fn delete_takes_the_focused_man_off_the_roster_and_says_who() {
        assert_eq!(key_actions(&[key(Key::Delete, false)]), vec![Action::Remove]);
        assert_eq!(key_actions(&[key(Key::Backspace, false)]), vec![Action::Remove]);
        let (_d, mut og) = bare(&[("Ding", "ASSAULT"), ("Eve", "ASSAULT"), ("Fox", "SNIPER")]);
        og.fill_roster(3);
        let ids: Vec<usize> = (0..3).collect();
        og.sel = Some(ids[1]);
        og.of.zone = focus::OpsZone::Grid;
        assert!(!og.prompts(Page::Operators).iter().any(|p| p.0 == "View"), "the View button is AUTO now: no Remove prompt on it");
        // From the bar
        og.of.zone = focus::OpsZone::Bar;
        og.of.cell = focus::cell_at(0, 0, og.team_size);
        let who = og.bar_member(og.of.cell).expect("a man on the bar");
        let name = OpsGear::surname(&og.plan.members[who].name);
        og.leave(who);
        assert_eq!(og.members(), 2);
        assert_eq!(og.note, Some(format!("{name} left the roster")));
    }

    /// One frame of the page; what it asked for in any of its passes (egui may draw a frame twice, the events in the first)
    fn show_frame(og: &mut OpsGear, ctx: &egui::Context, events: Vec<Event>, page: Page) -> Out {
        let mut asked = Out::Stay;
        frame(ctx, events, |ui| {
            let out = og.show(ui, Header::default(), page);
            if out != Out::Stay {
                asked = out;
            }
        });
        asked
    }

    /// One frame of the page with a header; what it asked for
    fn show_with(og: &mut OpsGear, ctx: &egui::Context, events: Vec<Event>, page: Page, header: &Header) -> Out {
        let mut asked = Out::Stay;
        frame(ctx, events, |ui| {
            let out = og.show(ui, header.clone(), page);
            if out != Out::Stay {
                asked = out;
            }
        });
        asked
    }

    /// A mouse click at `at` over three frames (move, press, release); what the page asked for
    fn click(og: &mut OpsGear, ctx: &egui::Context, at: egui::Pos2, page: Page, header: &Header) -> Out {
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut asked = Out::Stay;
        for events in [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
            let out = show_with(og, ctx, events, page, header);
            if out != Out::Stay {
                asked = out;
            }
        }
        asked
    }

    /// Where the header's parts are in the 1280x800 test frame
    fn header_parts_in_frame(og: &OpsGear, ctx: &egui::Context) -> HeaderParts {
        frame(ctx, vec![], |ui| {
            let size = [ui.max_rect().width(), ui.max_rect().height()];
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: egui::Vec2::ZERO };
            let ink = og.ink(&cx);
            let mut g = og.glyphs.borrow_mut();
            og.header_parts(&ink, &mut g, og.prompt_set, size)
        })
    }

    #[test]
    fn the_header_works_by_mouse_keys_and_pad() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "ASSAULT")]);
        og.fill_roster(2);
        let ctx = egui::Context::default();
        let header = Header { mission: "Mansion".into(), mode: "Terrorist Hunt".into(), difficulty: "Veteran".into(), medal_row: Some(2), ..Default::default() };
        show_with(&mut og, &ctx, vec![], Page::Operators, &header);
        let parts = header_parts_in_frame(&og, &ctx);
        // A key pressed and let go in one frame (a key held down from an earlier frame comes as a repeat)
        let tap = |k: Key| vec![key(k, false), Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }];
        let mid = |r: &R| egui::Pos2::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert!(parts.block.is_some(), "a picked mission has its block");
        // Mouse: the HOME crumb, the watch toggle, PLAY, a tab, and the briefing tab
        assert_eq!(click(&mut og, &ctx, mid(&parts.lay.crumb), Page::Operators, &header), Out::Home);
        assert_eq!(click(&mut og, &ctx, mid(&parts.watch), Page::Gear, &header), Out::Watch);
        assert_eq!(click(&mut og, &ctx, mid(&parts.lay.play), Page::Operators, &header), Out::Play);
        assert_eq!(click(&mut og, &ctx, mid(&parts.lay.tabs[3]), Page::Operators, &header), Out::Tab(Page::Gear));
        assert_eq!(click(&mut og, &ctx, mid(&parts.lay.tabs[1]), Page::Operators, &header), Out::Tab(Page::Briefing));
        // Keys: V the watch toggle, F PLAY, Q / E the tabs, Esc back toward HOME
        for page in [Page::Operators, Page::Gear] {
            assert_eq!(show_with(&mut og, &ctx, tap(Key::V), page, &header), Out::Watch, "{page:?}");
            assert_eq!(show_with(&mut og, &ctx, tap(Key::F), page, &header), Out::Play, "{page:?}");
        }
        assert_eq!(show_with(&mut og, &ctx, tap(Key::Q), Page::Operators, &header), Out::Tab(Page::Briefing));
        assert_eq!(show_with(&mut og, &ctx, tap(Key::E), Page::Operators, &header), Out::Tab(Page::Gear));
        assert_eq!(show_with(&mut og, &ctx, tap(Key::Escape), Page::Operators, &header), Out::Back);
        // Pad: Start PLAY, LB / RB the tabs, B back; the watch toggle has no pad button of its own: the ring goes up to it
        for (pad, page, want) in [(Action::Start, Page::Gear, Out::Play), (Action::LB, Page::Operators, Out::Tab(Page::Briefing)), (Action::RB, Page::Operators, Out::Tab(Page::Gear)), (Action::LB, Page::Gear, Out::Tab(Page::Operators)), (Action::Back, Page::Operators, Out::Back)] {
            og.set_pad(vec![pad]);
            assert_eq!(show_with(&mut og, &ctx, vec![], page, &header), want, "{pad:?} on {page:?}");
        }
        assert!(input::binding(Action::Watch).pad.is_none());
        for page in [Page::Operators, Page::Gear] {
            let mut press = |a: Action| {
                og.set_pad(vec![a]);
                show_with(&mut og, &ctx, vec![], page, &header)
            };
            for _ in 0..12 {
                assert_eq!(press(Action::Move(focus::Dir::Up)), Out::Stay);
            }
            assert_eq!(press(Action::Confirm), Out::Watch, "A on the toggle, {page:?}");
            assert_eq!(press(Action::Confirm), Out::Watch, "the ring stays on it, {page:?}");
            // B goes back into the page, not off it; Down does the same
            assert_eq!(press(Action::Back), Out::Stay, "{page:?}");
            assert_eq!(press(Action::Back), Out::Back, "{page:?}");
            for _ in 0..12 {
                press(Action::Move(focus::Dir::Up));
            }
            press(Action::Move(focus::Dir::Down));
            assert_ne!(press(Action::Start), Out::Watch, "{page:?}");
            assert_eq!(press(Action::Back), Out::Back, "Down left the toggle, {page:?}");
        }
    }

    #[test]
    fn a_medal_is_its_rows_own_pixels_cut_from_the_strip() {
        // A strip 20 wide of 16 rows 2 high: row 3 holds a 3x1 medal at x 5, the rest clear
        let (w, h) = (20, 32);
        let mut px = vec![0u8; w * h * 4];
        for x in 5..8 {
            let i = ((3 * 2 + 1) * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[200, 150, 50, 255]);
        }
        let (mw, mh, cut) = medal_cut(w, h, &px, 3, 8).expect("row 3 has a medal");
        assert_eq!((mw, mh), (3, 1));
        assert_eq!(&cut[..4], &[200, 150, 50, 255]);
        assert!(medal_cut(w, h, &px, 0, 8).is_none(), "an all-clear row has no medal");
        assert!(medal_cut(w, h, &px, 8, 8).is_none(), "the lit rows are not medals");
    }

    #[test]
    fn a_medal_strip_is_cut_by_the_icon_count_its_list_declares() {
        // A strip 20 wide declaring 4 icons: 8 rows 2 high; row 3 holds a 3x1 medal at x 5
        let (w, h) = (20, 16);
        let mut px = vec![0u8; w * h * 4];
        for x in 5..8 {
            let i = ((3 * 2 + 1) * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[200, 150, 50, 255]);
        }
        assert_eq!(medal_cut(w, h, &px, 3, 4).map(|(w, h, _)| (w, h)), Some((3, 1)));
        assert_eq!(medal_cut(w, h, &px, 4, 4).map(|(w, h, _)| (w, h)), Some((3, 1)), "past the declared icons: the last icon's row, as the shell shows");
    }

    /// One frame of a window of `size`
    fn frame_sized<R>(ctx: &egui::Context, size: [f32; 2], events: Vec<Event>, mut f: impl FnMut(&mut egui::Ui) -> R) -> R {
        let mut out = None;
        let input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]))), ..Default::default() };
        ctx.run_ui(input, |ui| out = Some(f(ui)));
        out.unwrap()
    }

    #[test]
    fn a_long_mission_title_at_720_is_cut_to_the_room_left_of_the_watch_toggle() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        og.set_header(Header {
            mission: "A Very Long Mod Mission Title That Runs On And On".into(),
            mode: "A Mod Game Type With A Long Name".into(),
            difficulty: "Veteran".into(),
            medal_row: Some(2),
            ..Default::default()
        });
        let ctx = egui::Context::default();
        let parts = frame_sized(&ctx, [1280.0, 720.0], vec![], |ui| {
            let size = [ui.max_rect().width(), ui.max_rect().height()];
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: egui::Vec2::ZERO };
            let ink = og.ink(&cx);
            let mut g = og.glyphs.borrow_mut();
            og.header_parts(&ink, &mut g, og.prompt_set, size)
        });
        let b = parts.block.expect("a block");
        assert!(b.one_line);
        assert!(parts.watch.x >= parts.lay.rb.right() - 0.01, "the watch toggle {:?} runs into RB {:?}", parts.watch, parts.lay.rb);
        assert!(parts.watch.right() <= b.well.x + 0.01, "the toggle {:?} and the block {:?}", parts.watch, b.well);
        assert!(b.name.right() <= b.kind.x + 0.01 && b.kind.right() <= b.rule.x + 0.01, "the cut name and type stay in the block");
    }

    #[test]
    fn a_face_cut_past_its_picture_shows_the_pictures_ground_not_black() {
        let (d, mut og) = bare(&[("A", "ASSAULT")]);
        // A 32x40 headshot on a mid-grey ground with a bright head
        let (w, h) = (32u32, 40u32);
        let grey: Vec<u8> = (0..w * h).map(|i| if (10..22).contains(&(i % w)) && (6..20).contains(&(i / w)) { 230 } else { 96 }).collect();
        let faces = d.path().join("data/shell/faces");
        std::fs::create_dir_all(&faces).unwrap();
        std::fs::write(faces.join("a.rsb"), crate::launcher::crosshair::rsb_565(w, h, &grey)).unwrap();
        og.fill_roster(1);
        let ctx = egui::Context::default();
        let (_, _, px) = crate::launcher::briefing::picture_rgba(&og.dp, "a").expect("the headshot reads");
        let [r, g, b, _] = facefit::ground(&px, w, h);
        let dark = |c: u8| (c as f32 * 0.45) as u8;
        let l = ((r as u32 * 30 + g as u32 * 59 + b as u32 * 11) / 100) as u8;
        let want = [Color32::from_rgb(r, g, b), Color32::from_rgb(dark(l), dark(l), dark(l))];
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            shapes = ctx.run_ui(input, |ui| {
                og.show(ui, Header::default(), Page::Operators);
            }).shapes;
        }
        let slot = og.strip_layout([1280.0, 800.0]).slots[0][0];
        let face = egui::Rect::from_min_size(egui::pos2(slot.x, slot.y), egui::vec2(slot.w, slot.h));
        let fills: Vec<Color32> = shapes.iter().filter_map(|c| match &c.shape {
            egui::Shape::Rect(s) if (s.rect.min - face.min).length() < 0.5 && (s.rect.max - face.max).length() < 0.5 => Some(s.fill),
            _ => None,
        }).collect();
        assert!(fills.iter().any(|f| want.contains(f)), "the face's ground {fills:?}, want one of {want:?}");
        assert!(!fills.contains(&Color32::BLACK), "no black ground");
    }

    #[test]
    fn the_watch_toggle_and_play_sit_right_of_the_tabs_and_play_has_its_key() {
        let (_d, og) = bare(&[("A", "ASSAULT")]);
        let ctx = egui::Context::default();
        let parts = header_parts_in_frame(&og, &ctx);
        assert!(parts.block.is_none(), "no mission picked: no block");
        let u = lay::unit([1280.0, 800.0]);
        assert!((parts.watch.right() - (parts.lay.play.x - 12.0 * u)).abs() < 0.01, "with no block the toggle is 12u left of PLAY");
        assert!(parts.lay.rb.right() <= parts.watch.x);
        assert!(parts.play_key > 0.0, "PLAY draws its key inside it");
        assert!(parts.play_key < parts.lay.play.w / 2.0);
    }

    fn first_bar_cell(og: &OpsGear) -> usize {
        (0..lay::TEAMS * lay::PLACES).find(|c| og.bar_member(*c).is_some()).expect("a man on the bar")
    }

    #[test]
    fn deleting_the_last_man_from_the_gear_bar_leaves_an_empty_screen_not_a_panic() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        og.fill_roster(1);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        og.gf.zone = focus::GearZone::Bar;
        og.gf.cell = first_bar_cell(&og);
        show_frame(&mut og, &ctx, vec![key(Key::Delete, false)], Page::Gear);
        assert_eq!(og.members(), 0);
        show_frame(&mut og, &ctx, vec![], Page::Gear);
    }

    #[test]
    fn a_focused_button_does_not_take_enter_beside_the_launchers_own_keys() {
        let ctx = egui::Context::default();
        let button = |ui: &mut egui::Ui, grab: bool| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                let r = ui.button("go");
                if grab {
                    r.request_focus();
                }
                r.clicked()
            })
            .inner
        };
        frame(&ctx, vec![], |ui| button(ui, true));
        assert!(input_policy(&ctx, &|_| false), "the policy says a native control held the focus, so its Enter is not PLAY");
        assert!(!input_policy(&ctx, &|_| false), "nothing holds it the next frame");
        assert!(!frame(&ctx, vec![key(Key::Enter, false)], |ui| button(ui, false)), "no native control activates on Enter");
    }

    #[test]
    fn a_native_control_the_launcher_knows_keeps_the_focus_and_works_by_keyboard() {
        let ctx = egui::Context::default();
        let button = |ui: &mut egui::Ui, grab: bool| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                let r = ui.button("go");
                native_control(ui.ctx(), r.id, "go");
                if grab {
                    r.request_focus();
                }
                (r.id, r.clicked())
            })
            .inner
        };
        let (id, _) = frame(&ctx, vec![], |ui| button(ui, true));
        assert!(input_policy(&ctx, &|_| false), "a native control holds the focus: its Enter is not PLAY");
        assert_eq!(ctx.memory(|m| m.focused()), Some(id), "and it keeps it");
        assert!(frame(&ctx, vec![key(Key::Enter, false)], |ui| button(ui, false)).1, "Enter works the control itself");
        assert!(native_owns_keys(&ctx), "the screens' own keys leave it alone");
    }

    /// Opens the OPERATORS screen's sort list with a click, as the player does
    fn open_sort(og: &mut OpsGear, ctx: &egui::Context) {
        let size = [1280.0, 800.0];
        let p = egui::Painter::new(ctx.clone(), egui::LayerId::background(), egui::Rect::EVERYTHING);
        let at = Cx { ctx: ctx.clone(), p, u: lay::unit(size), origin: egui::Vec2::ZERO }.rect(&lay::ops(size).sort).center();
        let click = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(at)], vec![click(true)], vec![click(false)], vec![]] {
            show_frame(og, ctx, events, Page::Operators);
        }
        assert!(og.sort_open, "the click opened the list");
    }

    #[test]
    fn an_open_sort_list_has_the_keys_esc_closes_it_and_does_not_leave_the_page() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        open_sort(&mut og, &ctx);
        assert_eq!(show_frame(&mut og, &ctx, vec![key(Key::Escape, false)], Page::Operators), Out::Stay, "Esc is the list's, not Back");
        assert!(!og.sort_open, "Esc closed the list");
        show_frame(&mut og, &ctx, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }], Page::Operators);
        // With the list shut, Esc is Back again (and lets go of the sort control the click left the focus on)
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert_eq!(show_frame(&mut og, &ctx, vec![key(Key::Escape, false)], Page::Operators), Out::Back);
        assert_eq!(ctx.memory(|m| m.focused()), None);
    }

    #[test]
    fn the_pads_a_does_not_pass_through_an_open_sort_list_and_its_b_closes_it() {
        let ctx = egui::Context::default();
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        open_sort(&mut og, &ctx);
        og.set_pad(vec![Action::Confirm]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert_eq!(og.members(), 0, "A reached the roster under the open list");
        assert!(!og.sort_open, "A picks in the list, which owns the pad");
        open_sort(&mut og, &ctx);
        og.set_pad(vec![Action::Back]);
        assert_eq!(show_frame(&mut og, &ctx, vec![], Page::Operators), Out::Stay, "B closes the list, it does not leave the page");
        assert!(!og.sort_open);
    }

    #[test]
    fn the_registry_of_native_controls_does_not_grow_without_end() {
        let ctx = egui::Context::default();
        for n in 0..400u32 {
            frame(&ctx, vec![], |ui| native_control(ui.ctx(), egui::Id::new(("c", n)), "c"));
        }
        assert!(native_count(&ctx) < 100, "{}", native_count(&ctx));
        // The latest is still known
        assert!(native_name(&ctx, egui::Id::new(("c", 399u32))).is_some());
    }

    #[test]
    fn enter_in_an_open_sort_list_does_not_reach_the_roster() {
        let ctx = egui::Context::default();
        // The same Enter on the card, the list not open, adds the man
        let (_d, mut plain) = bare(&[("A", "ASSAULT")]);
        show_frame(&mut plain, &ctx, vec![], Page::Operators);
        show_frame(&mut plain, &ctx, vec![key(Key::Enter, false)], Page::Operators);
        assert_eq!(plain.members(), 1, "Enter is the card's with the list shut");
        let ctx = egui::Context::default();
        let (_d2, mut og) = bare(&[("A", "ASSAULT")]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        open_sort(&mut og, &ctx);
        show_frame(&mut og, &ctx, vec![key(Key::Enter, false)], Page::Operators);
        assert_eq!(og.members(), 0, "Enter in the list is the list's");
    }

    #[test]
    fn a_control_the_launcher_keeps_its_ring_on_keeps_the_focus() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("ring");
        frame(&ctx, vec![], |ui| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                ui.interact(ui.max_rect(), id, egui::Sense::click()).request_focus();
            });
        });
        input_policy(&ctx, &|i| i == id);
        assert_eq!(ctx.memory(|m| m.focused()), Some(id));
        input_policy(&ctx, &|_| false);
        assert_eq!(ctx.memory(|m| m.focused()), None);
    }

    #[test]
    fn a_modified_key_is_not_a_command_and_the_shoulders_read_first_presses_only() {
        let ctrl = |k: Key| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        assert!(key_actions(&[ctrl(Key::F), ctrl(Key::Backspace), ctrl(Key::Enter)]).is_empty());
        assert_eq!(key_actions(&[key(Key::F, false)]), vec![Action::Start]);
        assert_eq!(shoulders(&[key(Key::Q, false), key(Key::Q, true), key(Key::E, true), key(Key::T, false)]), vec![Action::LB]);
    }

    #[test]
    fn a_pad_repeat_under_a_mouse_click_is_the_mouse() {
        let click = Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
        // A held direction repeating under a click: the click is the newer input
        assert_eq!(device_after(Device::Pad, &[Action::Move(Dir::Down)], &[click.clone()], false, false), Device::Keys);
        // A direction just pressed, and a button, in the frame of a click: the pad's
        assert_eq!(device_after(Device::Keys, &[Action::Move(Dir::Down)], &[click.clone()], true, false), Device::Pad, "a fresh stick edge is not a repeat");
        assert_eq!(device_after(Device::Pad, &[Action::Confirm], &[click], false, false), Device::Pad, "a button press is the pad's");
    }

    #[test]
    fn the_strip_says_what_the_active_state_does() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "ASSAULT")]);
        weapons(&mut og);
        og.fill_roster(2);
        og.gf.zone = focus::GearZone::Tabs;
        assert_eq!(og.prompts(Page::Gear)[0], ("A", "Choose class"));
        og.gf.zone = focus::GearZone::Compare;
        og.gf.button = 1;
        assert_eq!(og.prompts(Page::Gear)[0], ("A", "Give to team"));
        og.gf.button = 0;
        assert_eq!(og.prompts(Page::Gear)[0], ("A", "Equip"));
        // A pending swap takes no Remove, a dialog shows only its own keys
        og.of.zone = focus::OpsZone::Bar;
        og.of.cell = first_bar_cell(&og);
        og.swap = Some(0);
        assert!(!og.prompts(Page::Operators).iter().any(|p| p.1 == "Remove"));
        og.swap = None;
        og.kits = Some(KitMenu { save: true, sel: 0, confirm: None });
        assert_eq!(og.prompts(Page::Gear), vec![("A", "Confirm"), ("B", "Cancel")]);
        og.kits = None;
        og.give = Some(GiveMenu { sel: 0 });
        assert_eq!(og.prompts(Page::Gear), vec![("A", "Give"), ("B", "Cancel")]);
        og.give = None;
        og.bio_open = true;
        assert_eq!(og.prompts(Page::Operators), vec![("B", "Close")]);
    }

    #[test]
    fn a_click_on_a_team_puts_the_man_selected_there() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "ASSAULT")]);
        og.fill_roster(1);
        og.sel = Some(1);
        og.team_click(2);
        assert_eq!(rp::team_members(&og.plan, 2).len(), 1);
        assert_eq!(og.members(), 2);
        // A man already on the roster moves to the team clicked
        og.sel = Some(1);
        og.team_click(3);
        assert_eq!((rp::team_members(&og.plan, 2).len(), rp::team_members(&og.plan, 3).len()), (0, 1));
    }

    #[test]
    fn the_bar_ring_never_rests_on_an_empty_place_while_a_man_is_on_the_bar() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        og.fill_roster(1);
        let home = first_bar_cell(&og);
        let away = (home + 1) % (lay::TEAMS * lay::PLACES);
        og.gf.zone = focus::GearZone::Bar;
        og.gf.cell = away;
        og.fix_bar_cell(Page::Gear);
        assert_eq!(og.gf.cell, home);
        og.of.zone = focus::OpsZone::Bar;
        og.of.cell = away;
        og.fix_bar_cell(Page::Operators);
        assert_eq!(og.of.cell, home);
    }

    #[test]
    fn the_header_tabs_take_no_clicks_behind_a_dialog() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        assert!(og.tabs_live());
        og.kits = Some(KitMenu { save: false, sel: 0, confirm: None });
        assert!(!og.tabs_live());
        og.kits = None;
        og.bio_open = true;
        assert!(!og.tabs_live());
    }

    // ---------------------------------------------------------------- the roster strip and its item menu

    const FRAME: [f32; 2] = [1280.0, 800.0];

    /// The centre of a strip place in the test frame
    fn strip_slot(og: &OpsGear, t: usize, p: usize) -> egui::Pos2 {
        let r = og.strip_layout(FRAME).slots[t][p];
        egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// A press and release of `button` at `at` (move, press, release frames), `with` sent in the release's frame
    fn press_at(og: &mut OpsGear, ctx: &egui::Context, at: egui::Pos2, button: egui::PointerButton, page: Page, with: Vec<Event>) {
        let ev = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        show_frame(og, ctx, vec![Event::PointerMoved(at)], page);
        show_frame(og, ctx, vec![ev(true)], page);
        let mut last = vec![ev(false)];
        last.extend(with);
        show_frame(og, ctx, last, page);
    }

    /// Three men: A and B on BLUE, C on RED; the page drawn once, the focus on the strip at BLUE's place `p`
    fn on_strip(page: Page, p: usize) -> (tempfile::TempDir, OpsGear, egui::Context) {
        let (d, mut og) = bare(&[("Able", "ASSAULT"), ("Baker", "ASSAULT"), ("Cole", "SNIPER")]);
        weapons(&mut og);
        og.fill_roster(3);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], page);
        let cell = focus::cell_at(0, p, og.team_size);
        og.of.zone = focus::OpsZone::Bar;
        og.of.cell = cell;
        og.gf.zone = focus::GearZone::Bar;
        og.gf.cell = cell;
        (d, og, ctx)
    }

    fn surnames(og: &OpsGear, team: usize) -> Vec<String> {
        rp::team_members(&og.plan, team).into_iter().map(|m| OpsGear::surname(&og.plan.members[m].name)).collect()
    }

    #[test]
    fn the_pad_removes_a_man_from_the_strip_by_the_held_a_menu() {
        for page in [Page::Operators, Page::Gear] {
            let (_d, mut og, ctx) = on_strip(page, 1);
            assert_eq!(surnames(&og, 0), ["ABLE", "BAKER"], "{page:?}");
            // Held A opens the item menu on the man under the ring; A on its first row, Remove, takes him off
            og.set_pad(vec![Action::Menu]);
            show_frame(&mut og, &ctx, vec![], page);
            assert!(og.item_menu.is_some(), "held A opens the menu on {page:?}");
            og.set_pad(vec![Action::Confirm]);
            show_frame(&mut og, &ctx, vec![], page);
            assert_eq!(og.members(), 2, "{page:?}");
            assert_eq!(surnames(&og, 0), ["ABLE"]);
            assert_eq!(og.note.as_deref(), Some("BAKER left the roster"));
            assert!(og.item_menu.is_none());
        }
    }

    #[test]
    fn the_held_a_menu_moves_a_man_to_the_team_chosen() {
        for page in [Page::Operators, Page::Gear] {
            let (_d, mut og, ctx) = on_strip(page, 0);
            og.set_pad(vec![Action::Menu]);
            show_frame(&mut og, &ctx, vec![], page);
            // Remove, then the other teams in order: down once is RED
            og.set_pad(vec![Action::Move(Dir::Down), Action::Confirm]);
            show_frame(&mut og, &ctx, vec![], page);
            assert_eq!(surnames(&og, 0), ["BAKER"], "{page:?}");
            assert_eq!(surnames(&og, 1), ["COLE", "ABLE"]);
            assert_eq!(og.members(), 3);
            let cell = if page == Page::Operators { og.of.cell } else { og.gf.cell };
            assert_eq!(focus::cell_of(cell, og.team_size), (1, 1), "the ring follows him");
            // B in the menu closes it with nothing done
            og.set_pad(vec![Action::Menu]);
            show_frame(&mut og, &ctx, vec![], page);
            og.set_pad(vec![Action::Back]);
            assert_eq!(show_frame(&mut og, &ctx, vec![], page), Out::Stay, "B closes the menu, it does not leave the page");
            assert!(og.item_menu.is_none());
            assert_eq!(og.members(), 3);
        }
    }

    #[test]
    fn a_right_click_and_m_open_the_same_menu() {
        for page in [Page::Operators, Page::Gear] {
            let (_d, mut og, ctx) = on_strip(page, 0);
            // The mouse: a right-click on BAKER's face, then a click on Remove
            let at = strip_slot(&og, 0, 1);
            press_at(&mut og, &ctx, at, egui::PointerButton::Secondary, page, vec![]);
            let menu = og.item_menu.expect("a right-click opens the menu");
            assert_eq!(OpsGear::surname(&og.plan.members[menu.member].name), "BAKER", "{page:?}");
            let (top, w) = og.item_menu_at(FRAME, menu.cell, 4);
            let row = widgets::menu_row(top, w, 0, lay::unit(FRAME));
            press_at(&mut og, &ctx, row.center(), egui::PointerButton::Primary, page, vec![]);
            assert_eq!(surnames(&og, 0), ["ABLE"], "Remove in the menu takes him off on {page:?}");
            assert!(og.item_menu.is_none());
            // The keyboard: M on the ring opens it, Down and Enter move him, Esc closes it (each key let go in its frame: a
            // key held from an earlier frame comes as a repeat)
            let tap = |k: Key| vec![key(k, false), Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }];
            show_frame(&mut og, &ctx, tap(Key::M), page);
            assert_eq!(og.item_menu.map(|m| m.member), og.bar_member(focus::cell_at(0, 0, og.team_size)), "M opens the menu on the ring's man");
            show_frame(&mut og, &ctx, tap(Key::Escape), page);
            assert!(og.item_menu.is_none(), "Esc closes it");
            assert_eq!(og.members(), 2);
            show_frame(&mut og, &ctx, tap(Key::M), page);
            show_frame(&mut og, &ctx, [tap(Key::ArrowDown), tap(Key::Enter)].concat(), page);
            assert_eq!(surnames(&og, 1), ["COLE", "ABLE"], "Move to RED by the keys on {page:?}");
        }
    }

    #[test]
    fn delete_and_backspace_still_take_the_ringed_man_off_the_strip() {
        for (page, k) in [(Page::Operators, Key::Backspace), (Page::Gear, Key::Delete), (Page::Operators, Key::Delete)] {
            let (_d, mut og, ctx) = on_strip(page, 1);
            show_frame(&mut og, &ctx, vec![key(k, false)], page);
            assert_eq!(surnames(&og, 0), ["ABLE"], "{k:?} on {page:?}");
        }
    }

    #[test]
    fn the_page_under_the_menu_takes_no_click_in_the_frame_it_opens() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        assert_eq!(og.specialty, None);
        // The second chip (the first specialty), measured as the page lays it out
        let chip = frame(&ctx, vec![], |ui| {
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(FRAME), origin: egui::Vec2::ZERO };
            og.filter_row(&cx, &lay::ops(FRAME)).chips[1]
        });
        let at = egui::pos2(chip.x + chip.w / 2.0, chip.y + chip.h / 2.0);
        // The same click with no menu opening picks the chip
        let (_d2, mut plain, ctx2) = on_strip(Page::Operators, 0);
        press_at(&mut plain, &ctx2, at, egui::PointerButton::Primary, Page::Operators, vec![]);
        assert_eq!(plain.specialty, Some(0), "the chip takes a click");
        // M in the click's release frame opens the menu: the chip under it takes nothing
        press_at(&mut og, &ctx, at, egui::PointerButton::Primary, Page::Operators, vec![key(Key::M, false)]);
        assert!(og.item_menu.is_some());
        assert_eq!(og.specialty, None, "the page under the menu took the click");
    }

    #[test]
    fn the_pad_steps_along_the_strip_over_the_empty_places() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 1);
        // BLUE has two men, RED one: right from BLUE's second goes to RED's first
        og.set_pad(vec![Action::Move(Dir::Right)]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert_eq!(focus::cell_of(og.of.cell, og.team_size), (1, 0));
        og.set_pad(vec![Action::Move(Dir::Right)]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert_eq!(focus::cell_of(og.of.cell, og.team_size), (1, 0), "no one after him: it stays");
        og.set_pad(vec![Action::Move(Dir::Left)]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert_eq!(focus::cell_of(og.of.cell, og.team_size), (0, 1));
    }

    /// The centre of a layout part
    fn mid(r: R) -> egui::Pos2 {
        egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// A press and release of `button` at `at` in one frame (a quick click), then a frame with no input
    fn quick_click(og: &mut OpsGear, ctx: &egui::Context, at: egui::Pos2, button: egui::PointerButton, page: Page) {
        let ev = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        show_frame(og, ctx, vec![Event::PointerMoved(at)], page);
        show_frame(og, ctx, vec![ev(true), ev(false)], page);
        show_frame(og, ctx, vec![], page);
    }

    #[test]
    fn a_click_on_save_or_load_kit_opens_its_window_and_it_stays_open() {
        for i in 0..2 {
            let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
            click_at(&mut og, &ctx, mid(lay::gear(FRAME).kit_hints[i]), Page::Gear);
            show_frame(&mut og, &ctx, vec![], Page::Gear);
            assert_eq!(og.kits.map(|k| k.save), Some(i == 0), "the window the click opened closed again (kit hint {i})");
            let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
            quick_click(&mut og, &ctx, mid(lay::gear(FRAME).kit_hints[i]), egui::PointerButton::Primary, Page::Gear);
            assert_eq!(og.kits.map(|k| k.save), Some(i == 0), "a quick click's window closed again (kit hint {i})");
        }
    }

    #[test]
    fn a_click_on_a_face_opens_his_kit_and_it_stays_open() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        let at = strip_slot(&og, 0, 1);
        click_at(&mut og, &ctx, at, Page::Gear);
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        assert!(og.kit_pop.is_some(), "his kit closed again after the click");
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        let at = strip_slot(&og, 0, 1);
        quick_click(&mut og, &ctx, at, egui::PointerButton::Primary, Page::Gear);
        assert!(og.kit_pop.is_some(), "a quick click's kit closed again");
        // A later click away closes it
        click_at(&mut og, &ctx, egui::pos2(FRAME[0] / 2.0, 40.0), Page::Gear);
        assert!(og.kit_pop.is_none(), "a click away closes it");
    }

    #[test]
    fn a_quick_click_on_a_dropdown_opens_its_list_and_it_stays_open() {
        // OPERATORS' COUNTRY
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        quick_click(&mut og, &ctx, mid(lay::ops(FRAME).country), egui::PointerButton::Primary, Page::Operators);
        assert!(og.country_open, "COUNTRY's list closed in the frame it opened");
        // GEAR's Sort
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        og.gf.slot = 0;
        quick_click(&mut og, &ctx, mid(lay::gear(FRAME).weapon_chips()[3]), egui::PointerButton::Primary, Page::Gear);
        assert!(og.sort_open, "Sort's list closed in the frame it opened");
        // A later press away closes it
        click_at(&mut og, &ctx, egui::pos2(FRAME[0] / 2.0, 40.0), Page::Gear);
        assert!(!og.sort_open, "a click away closes it");
    }

    #[test]
    fn a_right_click_on_a_loadout_slot_opens_the_give_menu_and_it_stays_open() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        press_at(&mut og, &ctx, mid(lay::gear(FRAME).slots[1]), egui::PointerButton::Secondary, Page::Gear, vec![]);
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        assert!(og.give.is_some(), "the give menu the right-click opened closed again");
        // A later click away closes it
        click_at(&mut og, &ctx, egui::pos2(FRAME[0] / 2.0, 40.0), Page::Gear);
        assert!(og.give.is_none(), "a click away closes it");
    }

    #[test]
    fn a_strip_of_six_a_team_draws_and_takes_clicks() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        og.team_size = 6;
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        assert_eq!(og.gf.team_size, 6);
        assert_eq!(og.roster_total(), 24, "teams x size with the setting");
        let at = strip_slot(&og, 1, 0);
        press_at(&mut og, &ctx, at, egui::PointerButton::Primary, Page::Gear, vec![]);
        assert_eq!(focus::cell_of(og.gf.cell, 6), (1, 0));
        let cole = og.kit_pop.expect("a click on a face opens his kit on GEAR");
        assert_eq!(OpsGear::surname(&og.plan.members[cole].name), "COLE");
    }

    /// `n` assault men named M0, M1, ...
    fn many(n: usize) -> (tempfile::TempDir, OpsGear) {
        let names: Vec<String> = (0..n).map(|k| format!("M{k}")).collect();
        let men: Vec<(&str, &str)> = names.iter().map(|s| (s.as_str(), "ASSAULT")).collect();
        bare(&men)
    }

    #[test]
    fn the_strip_shows_six_slots_at_six() {
        let (_d, mut og) = many(30);
        og.set_team_size(6);
        assert_eq!(og.roster_total(), 24);
        og.fill_roster(24);
        assert_eq!(og.members(), 24, "four teams of six");
        assert_eq!(roster_model::bar(&og.plan).iter().map(Vec::len).collect::<Vec<_>>(), [6, 6, 6, 6]);
        let s = og.strip_layout(FRAME);
        assert!(s.slots.iter().all(|t| t.len() == 6), "six places a team");
        // A picked plan's men past the game's eight stay on at six
        let (_d, mut og) = many(1);
        og.set_team_size(6);
        let man = |team: i32, slot: i32| crate::plan::Member { name: format!("P{team}{slot}"), team, slot, ..Default::default() };
        og.load_roster((0..24).map(|i| man(i % 4, i / 4)).collect());
        assert_eq!(og.members(), 24);
        // At the game's four: eight in all, four a team, as before
        let (_d, mut og) = many(30);
        og.fill_roster(24);
        assert_eq!((og.roster_total(), og.members()), (8, 8));
        assert!(roster_model::bar(&og.plan).iter().all(|t| t.len() <= 4));
    }

    #[test]
    fn lowering_team_size_below_a_full_team_names_who_leaves() {
        let (_d, mut og) = many(30);
        og.set_team_size(6);
        og.set_starts(Some([true, false, false, false]));
        og.fill_roster(6);
        for k in 6..8 {
            roster_model::add_to_target(&mut og.plan, &og.ops, k, 1, 6, 24, None, &og.cat, &og.tables).unwrap();
        }
        let bar = roster_model::bar(&og.plan);
        assert_eq!(bar.iter().map(Vec::len).collect::<Vec<_>>(), [6, 2, 0, 0]);
        let last_two: Vec<String> = bar[0][4..].iter().map(|&m| OpsGear::surname(&og.plan.members[m].name)).collect();
        og.set_team_size(4);
        assert_eq!(og.team_size, 4);
        assert_eq!(roster_model::bar(&og.plan).iter().map(Vec::len).collect::<Vec<_>>(), [4, 2, 0, 0], "the team's last two leave");
        let note = og.note.clone().expect("the bar says who left");
        for name in &last_two {
            assert!(note.contains(name.as_str()), "{note:?} names {name}");
        }
        assert_eq!(note.matches(", ").count() + 1, 2, "only those two: {note:?}");
        // Over the game's eight in all: the last of the last team go too, each named
        let (_d, mut og) = many(30);
        og.set_team_size(5);
        og.fill_roster(20);
        assert_eq!(og.members(), 20);
        og.set_team_size(4);
        assert_eq!(og.members(), 8);
        assert!(roster_model::bar(&og.plan).iter().all(|t| t.len() <= 4));
        let note = og.note.clone().expect("the bar says who left");
        assert_eq!(note.matches(", ").count() + 1, 12, "every one of the twelve is named: {note:?}");
        // A picked plan with five on a team, at four: the fifth stays off, named
        let (_d, mut og) = many(1);
        let man = |n: &str, slot: i32| crate::plan::Member { name: format!("{n}, X"), team: 0, slot, ..Default::default() };
        og.load_roster(["Ash", "Bell", "Cole", "Dunn", "Eyre"].iter().zip(0..).map(|(n, s)| man(n, s)).collect());
        assert_eq!(og.members(), 4);
        assert_eq!(og.note.as_deref(), Some("EYRE left the roster: teams hold 4"));
        // No one leaves when the teams fit: no note
        let (_d, mut og) = many(30);
        og.set_team_size(6);
        og.fill_roster(3);
        og.note = None;
        og.set_team_size(4);
        assert_eq!((og.members(), og.note.clone()), (3, None));
    }

    // ---------------------------------------------------------------- the review's fixes (Task 9)

    fn wheel(dy: f32) -> Event {
        Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }
    }

    fn centre(r: &R) -> egui::Pos2 {
        egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    /// A press and release of the left button at `at`, over three frames
    fn click_at(og: &mut OpsGear, ctx: &egui::Context, at: egui::Pos2, page: Page) {
        press_at(og, ctx, at, egui::PointerButton::Primary, page, vec![]);
    }

    /// A key pressed and let go in one frame
    fn tap(k: Key) -> Vec<Event> {
        vec![key(k, false), Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]
    }

    /// Keys tapped one after another in one frame
    fn taps(ks: &[Key]) -> Vec<Event> {
        ks.iter().flat_map(|k| tap(*k)).collect()
    }

    fn pad_frame(og: &mut OpsGear, ctx: &egui::Context, acts: Vec<Action>, page: Page) -> Out {
        og.set_pad(acts);
        show_frame(og, ctx, vec![], page)
    }

    #[test]
    fn a_right_click_that_opens_the_item_menu_takes_the_frame_before_the_pages_enter() {
        // GEAR: a weapon tile focused; the right-click on a face is let go in the frame of an Enter
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        og.gf.zone = focus::GearZone::Tiles;
        og.gf.tile = 2;
        let before = og.plan.members.clone();
        let at = strip_slot(&og, 0, 1);
        press_at(&mut og, &ctx, at, egui::PointerButton::Secondary, Page::Gear, vec![key(Key::Enter, false)]);
        assert!(og.item_menu.is_some(), "the right-click opened the menu");
        assert_eq!(og.plan.members, before, "the Enter of that frame equipped, or picked in the menu");
        // OPERATORS: a man not on the roster focused
        let (_d2, mut og) = bare(&[("Able", "ASSAULT"), ("Baker", "ASSAULT"), ("Cole", "SNIPER"), ("Dane", "RECON")]);
        og.fill_roster(3);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        og.of.card = 3;
        og.sel = Some(3);
        let at = strip_slot(&og, 0, 0);
        press_at(&mut og, &ctx, at, egui::PointerButton::Secondary, Page::Operators, vec![key(Key::Enter, false)]);
        assert!(og.item_menu.is_some());
        assert_eq!(og.members(), 3, "Enter added the card's man under the opening menu");
    }

    #[test]
    fn auto_is_live_with_its_prompt_and_its_click_and_a_teams_button_run_it() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        og.ops.extend((0..8).map(|k| Operative { name: format!("Z{k}, X"), actor: format!("Z{k}.act"), specialty: "ASSAULT".to_string(), ..Operative::default() }));
        let look = frame(&ctx, vec![], |ui| {
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(FRAME), origin: egui::Vec2::ZERO };
            og.auto_look(&cx)
        });
        assert!(look.0 > 0.0 && look.1, "AUTO shows its key and is live: {look:?}");
        let s = og.strip_layout(FRAME);
        // The title's AUTO proposes for the whole roster (three men there: the free places after them)
        let before = og.members();
        click_at(&mut og, &ctx, centre(&s.auto), Page::Operators);
        assert!(og.auto_pending() && og.members() > before, "the click proposed");
        pad_frame(&mut og, &ctx, vec![Action::Back], Page::Operators);
        assert_eq!(og.members(), before, "B undid it");
        // A team's own AUTO fills that team only
        let s = og.strip_layout(FRAME);
        click_at(&mut og, &ctx, centre(&s.team_autos[2]), Page::Gear);
        assert!(og.auto_pending());
        let bar = roster_model::bar(&og.plan);
        assert!(!bar[2].is_empty() && bar[0].len() == 2 && bar[1].len() == 1 && bar[3].is_empty(), "the others as they were: {bar:?}");
        pad_frame(&mut og, &ctx, vec![Action::Back], Page::Gear);
        // A team with no start: its AUTO does nothing and says why
        og.set_starts(Some([true, true, false, true]));
        let s = og.strip_layout(FRAME);
        click_at(&mut og, &ctx, centre(&s.team_autos[2]), Page::Operators);
        assert!(!og.auto_pending() && roster_model::bar(&og.plan)[2].is_empty());
        assert_eq!(og.note.as_deref(), Some("No start in this mission's plan"));
    }

    #[test]
    fn b_undoes_the_proposal_and_a_keeps_it() {
        for page in [Page::Operators, Page::Gear] {
            let (_d, mut og) = many(10);
            let ctx = egui::Context::default();
            show_frame(&mut og, &ctx, vec![], page);
            // G proposes eight, drawn as a proposal
            show_frame(&mut og, &ctx, vec![key(Key::G, false)], page);
            assert_eq!(og.members(), 8, "{page:?}");
            assert!(og.auto_pending());
            assert_eq!(og.auto_shown().len(), 8, "each proposed man is drawn as proposed");
            assert_eq!(og.note.as_deref(), Some("Auto squad: 8 men proposed over the teams that can start, the best rated for each place"));
            pad_frame(&mut og, &ctx, vec![Action::Back], page);
            assert_eq!((og.members(), og.auto_pending()), (0, false), "{page:?}: B undid it");
            // The pad's View proposes; A keeps
            pad_frame(&mut og, &ctx, vec![Action::Auto], page);
            pad_frame(&mut og, &ctx, vec![Action::Confirm], page);
            assert_eq!((og.members(), og.auto_pending()), (8, false), "{page:?}: A kept it");
            assert!(og.auto_shown().is_empty());
            // X keeps and opens OPERATORS
            og.plan.members.clear();
            pad_frame(&mut og, &ctx, vec![Action::Auto], page);
            assert_eq!(pad_frame(&mut og, &ctx, vec![Action::X], page), Out::Tab(Page::Operators));
            assert_eq!((og.members(), og.auto_pending()), (8, false));
        }
        // Men already on the roster stay where they are; B takes off only the proposed
        let (_d, mut og) = many(10);
        og.fill_roster(2);
        let kept: Vec<String> = og.plan.members.iter().map(|m| m.name.clone()).collect();
        og.run_auto(None, false);
        assert_eq!(og.members(), 8);
        og.auto_undo();
        assert_eq!(og.plan.members.iter().map(|m| m.name.clone()).collect::<Vec<_>>(), kept);
    }

    #[test]
    fn the_equip_buttons_words_start_after_its_key_and_fit_at_720() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        og.fill_roster(1);
        og.prompt_set = prompts::Set::Keys;
        // No pictures: the keys show as keycaps, Enter's wider than a picture
        let pics = tempfile::tempdir().unwrap();
        og.glyphs = RefCell::new(Glyphs::new(pics.path()));
        let ctx = egui::Context::default();
        let size = [1280.0, 720.0];
        frame_sized(&ctx, size, vec![], |ui| {
            let u = lay::unit(size);
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u, origin: egui::Vec2::ZERO };
            let l = lay::gear(size);
            let dossier = lay::ops(size).dossier.button;
            for (r, key, word) in [(&l.cmp.equip, "A", "EQUIP"), (&l.cmp.give, "X", "GIVE TO TEAM"), (&dossier, "A", "REMOVE FROM BLUE")] {
                let r = cx.rect(r);
                let (inset, shown) = og.cmp_label(&cx, r, key, word);
                let kw = og.keycap_w(&cx, key);
                assert!((inset - (8.0 * u + kw + PROMPT_LABEL_GAP * u)).abs() < 0.01, "{word}: the words start at {inset}, not a gap after the key {kw}");
                assert!(og.text_w(&cx, 12, &shown) <= r.width() - inset + 0.01, "{word}: the words run past the button");
            }
        });
    }

    #[test]
    fn the_wheel_does_not_scroll_the_page_under_an_open_menu() {
        let names: Vec<String> = (0..40).map(|k| format!("M{k}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "ASSAULT")).collect();
        let (_d, mut og) = bare(&pairs);
        og.fill_roster(2);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let over = centre(&lay::ops(FRAME).grid);
        let roll = |og: &mut OpsGear, page: Page| {
            show_frame(og, &ctx, vec![Event::PointerMoved(over), wheel(-300.0)], page);
            for _ in 0..20 {
                show_frame(og, &ctx, vec![], page);
            }
        };
        og.open_item_menu(first_bar_cell(&og));
        roll(&mut og, Page::Operators);
        assert!(og.item_menu.is_some());
        assert_eq!(og.scroll, 0.0, "the grid under the item menu scrolled");
        og.item_menu = None;
        roll(&mut og, Page::Operators);
        assert!(og.scroll > 0.0, "without a menu the wheel scrolls the grid");
        // GEAR: a picker long enough to scroll
        let item = |f: String, n: u32| Item { token: f.clone(), file: f, count: n, ..Item::default() };
        let mut prim = vec![item("none.wpn".into(), 0)];
        prim.extend((0..30).map(|k| item(format!("pw_{k}.wpn"), 3)));
        og.cat = Catalogue::of(prim, vec![item("none.wpn".into(), 0)], vec![item("none.eq".into(), 1)], vec![item("u1.eq".into(), 1)]);
        og.entries = [gear_model::load_entries(&og.cat, &og.tables, &og.cat.primary), gear_model::load_entries(&og.cat, &og.tables, &og.cat.secondary)];
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        let tiles = centre(&lay::gear(FRAME).tiles_area);
        og.open_item_menu(first_bar_cell(&og));
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(tiles), wheel(-300.0)], Page::Gear);
        for _ in 0..20 {
            show_frame(&mut og, &ctx, vec![], Page::Gear);
        }
        assert_eq!(og.tile_scroll, 0.0, "the tiles under the item menu scrolled");
    }

    #[test]
    fn the_item_menu_closes_when_its_place_no_longer_holds_its_man() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 1);
        og.open_item_menu(og.of.cell);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let m = og.item_menu.expect("open").member;
        // He moves to RED under the menu: his old place holds nobody now
        assert!(rp::add_to_team(&mut og.plan, m, 1));
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert!(og.item_menu.is_none(), "the menu stayed open on a place he left");
    }

    #[test]
    fn operators_shows_its_page_prompts_in_an_action_row_by_the_focus() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        let row = og.ops_row();
        for want in [(Action::Options, "Options"), (Action::Y, "Next team"), (Action::Menu, "Menu")] {
            assert!(row.contains(&want), "the bar: {want:?} in {row:?}");
        }
        assert!(!row.iter().any(|(a, _)| *a == Action::Confirm), "the strip's A is not repeated: {row:?}");
        assert!(og.strip_prompts(Page::Operators).iter().any(|(_, t)| *t == "Select"), "the strip says A Select");
        og.of.zone = focus::OpsZone::Grid;
        og.of.card = 0;
        og.sel = Some(0);
        let row = og.ops_row();
        assert!(row.contains(&(Action::Y, "Next team")), "the cards: {row:?}");
        og.of.zone = focus::OpsZone::Sort;
        assert!(og.ops_row().contains(&(Action::Confirm, "Sort")), "Sort focused");
        // At the body's foot right of the dossier's button, inside the body
        for size in [[1280.0, 720.0], [1920.0, 1080.0], [3440.0, 1440.0]] {
            let l = lay::ops(size);
            assert!(lay::R::new(0.0, 0.0, size[0], size[1]).contains(&l.action), "{size:?}: {:?} outside the window", l.action);
            assert!(!l.action.overlaps(&l.dossier.button) && l.action.x >= l.dossier.button.right(), "{size:?}: the row and the dossier's button");
            assert!(l.dossier.panel.contains(&l.action), "{size:?}: the row sits in the dossier's foot");
        }
        // The mouse: a click on the row's Y moves the focused bar man to the next team, as Y does
        og.of.zone = focus::OpsZone::Bar;
        og.of.cell = focus::cell_at(0, 0, og.team_size);
        let able = og.bar_member(og.of.cell).unwrap();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let y = frame(&ctx, vec![], |ui| {
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(FRAME), origin: egui::Vec2::ZERO };
            let ink = og.ink(&cx);
            let mut g = og.glyphs.borrow_mut();
            let row = cx.rect(&lay::ops(FRAME).action);
            let shown = og.ops_row_shown(&ink, &mut g, row);
            let items = widgets::row_items(&ink, &mut g, og.prompt_set, row, None, &shown, None);
            items.iter().find(|it| it.act == Action::Y).map(|it| it.rect.center()).expect("Y in the row")
        });
        click_at(&mut og, &ctx, y, Page::Operators);
        assert_eq!(og.plan.members[able].team, 1, "the row's Y moved him to RED");
    }

    fn sort_row(og: &OpsGear, page: Page, n: usize) -> egui::Pos2 {
        let (at, w) = og.sort_menu_at(page, FRAME);
        widgets::menu_row(at, w, n, lay::unit(FRAME)).center()
    }

    #[test]
    fn operators_sort_works_by_pad_its_list_picks_and_the_focus_comes_back_to_it() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "SNIPER"), ("C", "RECON")]);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Up)], Page::Operators);
        assert_eq!(og.of.zone, focus::OpsZone::Sort, "up from the first row of cards is Sort");
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert!(og.sort_open, "A opens the list");
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down), Action::Confirm], Page::Operators);
        assert_eq!(og.sort, OpsSort::Rating);
        assert!(!og.sort_open);
        assert_eq!(og.of.zone, focus::OpsZone::Sort, "the pick returns to Sort");
        assert_eq!(og.members(), 0, "A in the list reached no card");
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert_eq!(pad_frame(&mut og, &ctx, vec![Action::Back], Page::Operators), Out::Stay, "B closes the list, it does not leave");
        assert!(!og.sort_open);
        assert_eq!(og.of.zone, focus::OpsZone::Sort);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down)], Page::Operators);
        assert_eq!(og.of.zone, focus::OpsZone::Grid, "down from Sort is the cards");
    }

    #[test]
    fn operators_sort_works_by_keyboard_and_mouse() {
        let (_d, mut og) = bare(&[("A", "ASSAULT"), ("B", "SNIPER"), ("C", "RECON")]);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        show_frame(&mut og, &ctx, tap(Key::ArrowUp), Page::Operators);
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Operators);
        assert!(og.sort_open, "Enter on Sort opens it");
        show_frame(&mut og, &ctx, taps(&[Key::ArrowDown, Key::ArrowDown]), Page::Operators);
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Operators);
        assert_eq!(og.sort, OpsSort::all()[2]);
        assert_eq!(og.members(), 0);
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Operators);
        assert_eq!(show_frame(&mut og, &ctx, tap(Key::Escape), Page::Operators), Out::Stay, "Esc closes the list");
        assert!(!og.sort_open);
        // The mouse: a click on the control opens it, a click on a row picks it
        click_at(&mut og, &ctx, centre(&lay::ops(FRAME).sort), Page::Operators);
        assert!(og.sort_open, "a click opens the list");
        let at = sort_row(&og, Page::Operators, 0);
        click_at(&mut og, &ctx, at, Page::Operators);
        assert_eq!(og.sort, OpsSort::Order);
        assert!(!og.sort_open);
        assert_eq!(og.of.zone, focus::OpsZone::Sort);
    }

    /// GEAR with one man, the weapon lists filled, on the slots
    fn gear_one() -> (tempfile::TempDir, OpsGear, egui::Context) {
        let (d, mut og) = bare(&[("A", "ASSAULT")]);
        weapons(&mut og);
        og.fill_roster(1);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        (d, og, ctx)
    }

    #[test]
    fn gear_sort_works_by_pad_keyboard_and_mouse_and_the_focus_comes_back_to_it() {
        let (_d, mut og, ctx) = gear_one();
        // The pad: right into the class tabs, right past the last is Sort
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Gear);
        assert_eq!(og.gf.zone, focus::GearZone::Tabs);
        for _ in 0..8 {
            if og.gf.zone == focus::GearZone::Sort {
                break;
            }
            pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Gear);
        }
        assert_eq!(og.gf.zone, focus::GearZone::Sort);
        // The filter row: Calibre, Suppressed, FAVORITES, then Sort
        for _ in 0..3 {
            pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Gear);
        }
        assert_eq!(og.gf.chip, 3);
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Gear);
        assert!(og.sort_open);
        let weapon = og.plan.members[0].weapons.clone();
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down), Action::Confirm], Page::Gear);
        assert_eq!(og.gsort, GearSort::ALL[1]);
        assert!(!og.sort_open);
        assert_eq!(og.gf.zone, focus::GearZone::Sort);
        assert_eq!(og.plan.members[0].weapons, weapon, "A in the list equipped nothing");
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Gear);
        assert_eq!(pad_frame(&mut og, &ctx, vec![Action::Back], Page::Gear), Out::Stay);
        assert!(!og.sort_open);
        assert_eq!(og.gf.zone, focus::GearZone::Sort);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down)], Page::Gear);
        assert_eq!(og.gf.zone, focus::GearZone::Tiles, "down from Sort is the tiles");
        // Up from the compare is Sort too
        og.gf.zone = focus::GearZone::Compare;
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Up)], Page::Gear);
        assert_eq!(og.gf.zone, focus::GearZone::Sort);
        // The keyboard
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Gear);
        assert!(og.sort_open);
        show_frame(&mut og, &ctx, taps(&[Key::ArrowDown, Key::Enter]), Page::Gear);
        assert_eq!(og.gsort, GearSort::ALL[2]);
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Gear);
        assert_eq!(show_frame(&mut og, &ctx, tap(Key::Escape), Page::Gear), Out::Stay);
        assert!(!og.sort_open);
        // The mouse
        click_at(&mut og, &ctx, centre(&lay::gear(FRAME).weapon_chips()[3]), Page::Gear);
        assert!(og.sort_open);
        let at = sort_row(&og, Page::Gear, 3);
        click_at(&mut og, &ctx, at, Page::Gear);
        assert_eq!(og.gsort, GearSort::ALL[3]);
        assert!(!og.sort_open);
        assert_eq!(og.gf.zone, focus::GearZone::Sort);
    }


    // ---------------------------------------------------------------- the recheck's fixes (Task 9, round 2)

    /// Nine men, eight on the roster: M8 waits off it, focused on the cards
    fn full_roster() -> (tempfile::TempDir, OpsGear, egui::Context) {
        let names: Vec<String> = (0..9).map(|k| format!("M{k}")).collect();
        let pairs: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "ASSAULT")).collect();
        let (d, mut og) = bare(&pairs);
        og.fill_roster(8);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        og.of.card = 8;
        og.sel = Some(8);
        (d, og, ctx)
    }

    #[test]
    fn opening_sort_during_a_pending_swap_cancels_the_swap_and_says_so() {
        let (_d, mut og, ctx) = full_roster();
        let before = og.plan.members.clone();
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Operators);
        assert_eq!(og.swap, Some(8), "Swap in armed");
        click_at(&mut og, &ctx, centre(&lay::ops(FRAME).sort), Page::Operators);
        assert!(og.sort_open);
        assert_eq!(og.swap, None, "the swap is cancelled when Sort opens");
        assert!(og.note.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains("cancel")), "{:?}", og.note);
        show_frame(&mut og, &ctx, tap(Key::Escape), Page::Operators);
        show_frame(&mut og, &ctx, tap(Key::Enter), Page::Operators);
        assert!(og.sort_open, "Enter on Sort reopens it");
        assert_eq!(og.plan.members, before, "a man was swapped out");
        // The pad's A on Sort does the same
        og.sort_open = false;
        og.swap = Some(8);
        og.of.zone = focus::OpsZone::Sort;
        og.open_sort();
        assert_eq!(og.swap, None);
    }

    #[test]
    fn one_confirm_prompt_for_the_focus_the_dossier_shows_its_key_only_on_the_cards() {
        let (_d, mut og, _ctx) = on_strip(Page::Operators, 0);
        assert!(!og.dossier_key(), "on the strip Enter selects the face, not the dossier's button");
        og.of.zone = focus::OpsZone::Sort;
        assert!(!og.dossier_key());
        og.of.zone = focus::OpsZone::Grid;
        og.sel = Some(0);
        assert!(og.dossier_key(), "on the cards the dossier's button is A's");
        assert!(!og.ops_row().iter().any(|(a, _)| *a == Action::Confirm), "the row does not repeat the dossier's A: {:?}", og.ops_row());
        og.swap = Some(0);
        assert!(!og.dossier_key(), "a pending swap's A is the strip's");
    }

    #[test]
    fn a_row_click_and_its_key_in_one_frame_act_once() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        let able = og.bar_member(og.of.cell).unwrap();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let y = frame(&ctx, vec![], |ui| {
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(FRAME), origin: egui::Vec2::ZERO };
            let ink = og.ink(&cx);
            let mut g = og.glyphs.borrow_mut();
            let row = cx.rect(&lay::ops(FRAME).action);
            let shown = og.ops_row_shown(&ink, &mut g, row);
            let items = widgets::row_items(&ink, &mut g, og.prompt_set, row, None, &shown, None);
            items.iter().find(|it| it.act == Action::Y).map(|it| it.rect.center()).expect("Y in the row")
        });
        press_at(&mut og, &ctx, y, egui::PointerButton::Primary, Page::Operators, tap(Key::T));
        assert_eq!(og.plan.members[able].team, 1, "the click and T moved him twice");
    }

    #[test]
    fn a_click_that_opens_sort_owns_its_frame() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        og.of.zone = focus::OpsZone::Grid;
        let header = Header { mission: "Mansion".into(), ..Default::default() };
        let at = centre(&lay::ops(FRAME).sort);
        let ev = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for page in [Page::Operators, Page::Gear] {
            og.sort_open = false;
            let at = if page == Page::Gear { centre(&lay::gear(FRAME).sort) } else { at };
            let ev = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            show_with(&mut og, &ctx, vec![Event::PointerMoved(at)], page, &header);
            show_with(&mut og, &ctx, vec![ev(true)], page, &header);
            let mut last = vec![ev(false)];
            last.extend(tap(Key::F));
            assert_eq!(show_with(&mut og, &ctx, last, page, &header), Out::Stay, "{page:?}: F played under the opening list");
            assert!(og.sort_open, "{page:?}: the click opened the list");
            og.sort_open = false;
            show_with(&mut og, &ctx, vec![Event::PointerMoved(at)], page, &header);
            show_with(&mut og, &ctx, vec![ev(true)], page, &header);
            og.set_pad(vec![Action::Start]);
            assert_eq!(show_with(&mut og, &ctx, vec![ev(false)], page, &header), Out::Stay, "{page:?}: Start played under the opening list");
        }
        let _ = ev;
    }

    #[test]
    fn the_header_medal_takes_the_shells_row_for_a_two_icon_strip() {
        // A strip declaring 2 icons: 4 rows 4 high; row 1 holds a medal. The shell shows row 1 for a medal past the icons
        let (w, h) = (20, 16);
        let mut px = vec![0u8; w * h * 4];
        for x in 5..8 {
            let i = ((4 + 1) * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[200, 150, 50, 255]);
        }
        assert_eq!(crate::shell::layout::highlight_src_row(3, 2, false), 1, "the shell's row for medal 3 of two icons");
        assert_eq!(crate::shell::layout::highlight_src_row(1, 2, true), 3, "lit: the same row after the icons");
        assert_eq!(crate::shell::layout::highlight_src_row(5, 1, true), 0, "one icon: the whole strip");
        assert_eq!(medal_cut(w, h, &px, 3, 2).map(|(w, h, _)| (w, h)), Some((3, 1)), "the header shows what the shell shows");
    }

    #[test]
    fn the_strip_says_nothing_and_a_held_a_opens_no_menu_while_the_action_row_has_the_ring() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        og.row_focus = Some(0);
        assert_eq!(og.strip_prompts(Page::Operators), Vec::new(), "the strip's A Select and Menu while the row has the ring");
        // Hold A (Menu) and M go to the row, which has no menu: the hidden bar man's menu stays shut
        og.set_pad(vec![Action::Menu]);
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert!(og.item_menu.is_none(), "the bar man's item menu opened under the row's ring");
        // A click on the page takes the ring off the row
        og.row_focus = Some(0);
        let at = centre(&lay::ops(FRAME).grid);
        for pressed in [true, false] {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }], Page::Operators);
        }
        assert_eq!(og.row_focus, None, "a click left the ring on the row");
    }

    // ------------------------------------------------------------------ OPERATORS: the list kit and favourites

    /// The centre of grid card `n` (the grid unscrolled) in the test frame
    fn card_centre(n: usize) -> egui::Pos2 {
        let l = lay::ops(FRAME);
        let r = l.card_rect(n, 0.0);
        egui::pos2(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn double_click_adds_to_the_selected_team_and_swaps_when_full() {
        let (_d, mut og) = many(12);
        og.target = 2;
        og.card_double_click(0);
        assert_eq!(surnames(&og, 2), ["M0"], "on the selected team");
        // A man already on the roster stays where he is
        og.card_double_click(0);
        assert_eq!((og.members(), surnames(&og, 2).len()), (1, 1));
        og.fill_roster(og.roster_total());
        assert_eq!(og.members(), og.roster_total());
        let k = (0..og.ops.len()).find(|k| rp::on_roster(&og.plan, &og.ops[*k]).is_none()).unwrap();
        og.card_double_click(k);
        assert_eq!(og.swap, Some(k), "a full roster asks who leaves");
        assert_eq!(og.of.zone, focus::OpsZone::Bar);
    }

    #[test]
    fn double_click_on_a_roster_member_removes_him() {
        let (_d, mut og) = many(6);
        og.fill_roster(3);
        let m = rp::team_members(&og.plan, 0)[0];
        let who = OpsGear::surname(&og.plan.members[m].name);
        og.member_double_click(m);
        assert_eq!(og.members(), 2);
        assert_eq!(og.note, Some(format!("{who} left the roster")));
    }

    #[test]
    fn the_menu_adds_to_a_named_team_by_mouse_and_pad() {
        let (_d, mut og) = many(10);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        // The pad: hold A (Menu) on the focused card, down to "Add to Red", A
        og.of.zone = focus::OpsZone::Grid;
        og.of.card = 0;
        pad_frame(&mut og, &ctx, vec![Action::Menu], Page::Operators);
        assert_eq!(og.card_menu.map(|m| m.op), Some(og.shown_cards()[0]), "the menu opens on the focused card");
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down)], Page::Operators);
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert!(og.card_menu.is_none());
        assert_eq!(surnames(&og, 1), ["M0"], "Add to Red");
        // The mouse: a right-click on a card opens it; a click on "Add to Green" picks it
        press_at(&mut og, &ctx, card_centre(2), egui::PointerButton::Secondary, Page::Operators, vec![]);
        let menu = og.card_menu.expect("a right-click opens the card's menu");
        assert_eq!(menu.op, og.shown_cards()[2]);
        let u = lay::unit(FRAME);
        let row = widgets::menu_row(menu.at, og.card_menu_width(u), 2, u);
        click_at(&mut og, &ctx, row.center(), Page::Operators);
        assert_eq!(surnames(&og, 2), ["M2"], "Add to Green");
        // Add to favorites, by the menu
        press_at(&mut og, &ctx, card_centre(3), egui::PointerButton::Secondary, Page::Operators, vec![]);
        let menu = og.card_menu.expect("open");
        let rows = og.card_menu_rows(menu.op);
        let fav = rows.iter().position(|(item, _)| item.label == "Add to favorites").expect("its item");
        let at = widgets::menu_row(menu.at, og.card_menu_width(u), fav, u).center();
        click_at(&mut og, &ctx, at, Page::Operators);
        assert!(og.favs.has_operator(&og.ops[og.shown_cards()[3]].actor), "starred");
        assert!(og.card_menu_rows(menu.op).iter().any(|(item, _)| item.label == "Remove from favorites"));
    }

    #[test]
    fn the_scroll_bar_and_wheel_move_the_grid() {
        let (_d, mut og) = many(60);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let l = lay::ops(FRAME);
        let max = l.rows_height(og.shown_cards().len()) - l.grid.h;
        assert!(max > 0.0, "the cards run past the grid");
        let over = egui::pos2(l.grid.x + 20.0, l.grid.y + 20.0);
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(over)], Page::Operators);
        for _ in 0..8 {
            show_frame(&mut og, &ctx, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -120.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }], Page::Operators);
        }
        assert!(og.scroll > 0.0, "the wheel scrolled");
        // The wheel's glide spent with the pointer off the grid, the grid back at its top
        let away = egui::pos2(l.dossier.panel.x + 40.0, l.dossier.panel.y + 40.0);
        for _ in 0..30 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(away)], Page::Operators);
        }
        og.scroll = 0.0;
        // A drag of the bar's thumb beside the grid, to the bar's foot, runs the grid to its end
        let bar = l.scroll_bar;
        let u = lay::unit(FRAME);
        let thumb = widgets::thumb_rect(Rect::from_min_size(Pos2::new(bar.x, bar.y), egui::vec2(bar.w, bar.h)), l.grid.h, l.rows_height(og.shown_cards().len()), 0.0, u);
        let top = thumb.center();
        let foot = egui::pos2(bar.x + bar.w / 2.0, bar.bottom() - 1.0);
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(top)], Page::Operators);
        show_frame(&mut og, &ctx, vec![button(top, true)], Page::Operators);
        for k in 1..=6 {
            let at = egui::pos2(top.x, top.y + (foot.y - top.y) * k as f32 / 6.0);
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(at)], Page::Operators);
        }
        show_frame(&mut og, &ctx, vec![button(foot, false)], Page::Operators);
        assert!(og.scroll > max * 0.9, "the drag ran the grid to its end: {} of {max}", og.scroll);
        assert!(bar.x >= l.grid.right(), "the bar is beside the grid");
    }

    #[test]
    fn card_faces_share_one_head_size() {
        let (_d, mut og) = many(2);
        // Two headshots whose heads are of different sizes and places in their pictures
        og.fits.insert("small".to_string(), Some(([40, 30, 80, 90], 160, 240)));
        og.fits.insert("big".to_string(), Some(([60, 40, 180, 200], 256, 384)));
        let card = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(146.0, 216.0));
        for (name, b, w) in [("small", [40u32, 30, 80, 90], 160u32), ("Big", [60, 40, 180, 200], 256)] {
            let (dest, uv) = og.card_face(name, card).expect("a fit");
            let head = (b[2] - b[0]) as f32 / (uv.width() * w as f32) * dest.width();
            assert!((head - 0.85 * card.width()).abs() < 0.5, "{name}: the head is {head} of {}", card.width());
            assert!(dest.top() >= card.top() && dest.bottom() <= card.bottom() + 0.01);
        }
        assert!(og.card_face("unknown", card).is_none(), "no fit: the picture whole");
    }

    #[test]
    fn f1_and_l3_open_the_roster_help_and_b_closes_it() {
        for a in [Action::Help, Action::L3] {
            let (_d, mut og) = many(3);
            let ctx = egui::Context::default();
            show_frame(&mut og, &ctx, vec![], Page::Operators);
            pad_frame(&mut og, &ctx, vec![a], Page::Operators);
            assert!(og.help.is_some(), "{a:?} opens the help");
            assert!(og.overlay_open());
            assert_eq!(pad_frame(&mut og, &ctx, vec![Action::Back], Page::Operators), Out::Stay, "B closes it, not the page");
            assert!(og.help.is_none());
        }
    }

    #[test]
    fn play_refused_says_the_games_status_prompt() {
        let (_d, mut og) = many(3);
        og.header.mission = "Mansion".to_string();
        assert_eq!(og.why_not_play(), "Add operators to the roster first", "the launcher's words with no string table");
        og.tables.strings.insert("PMRW_STATUS_PROMPT".to_string(), "You must add at least one operative".to_string());
        og.tables.strings.insert("PMTW_STATUS_PROMPT".to_string(), "Every operative needs a team".to_string());
        assert_eq!(og.why_not_play(), "You must add at least one operative");
        og.fill_roster(1);
        og.plan.members[0].team = -1;
        assert_eq!(og.why_not_play(), "Every operative needs a team");
    }

    #[test]
    fn country_and_favourites_controls_filter_the_cards() {
        let (_d, mut og) = many(4);
        og.ops[1].nationality = "Spanish".to_string();
        og.ops[3].nationality = "spanish".to_string();
        og.set_country(Some("Spanish".to_string()));
        assert_eq!(og.shown_cards(), [1, 3]);
        og.set_country(None);
        let dir = tempfile::tempdir().unwrap();
        og.set_favourites_file(Some(dir.path().join("f.txt")));
        og.toggle_favourite(2);
        og.favs_only = true;
        assert_eq!(og.shown_cards(), [2]);
        assert!(favourites::load(&dir.path().join("f.txt")).has_operator("M2.act"), "a star is saved at once");
    }

    // ------------------------------------------------------------------ drag and drop, and the pad's pick-up

    /// A left press on `from`, the pointer moved to `to` in steps (`before_release` sent at the end), then released
    fn drag(og: &mut OpsGear, ctx: &egui::Context, from: egui::Pos2, to: egui::Pos2, before_release: Vec<Event>) {
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(og, ctx, vec![Event::PointerMoved(from)], Page::Operators);
        show_frame(og, ctx, vec![button(from, true)], Page::Operators);
        for k in 1..=8 {
            show_frame(og, ctx, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))], Page::Operators);
        }
        show_frame(og, ctx, before_release, Page::Operators);
        show_frame(og, ctx, vec![button(to, false)], Page::Operators);
        show_frame(og, ctx, vec![], Page::Operators);
    }

    #[test]
    fn dragging_a_card_onto_green_adds_him_and_a_face_onto_the_grid_removes_him() {
        let (_d, mut og) = many(10);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let to = strip_slot(&og, 2, 0);
        drag(&mut og, &ctx, card_centre(0), to, vec![]);
        assert_eq!(surnames(&og, 2), ["M0"], "the card's man joins GREEN");
        assert!(og.drag.is_none());
        // His face back onto the grid takes him off
        let at = strip_slot(&og, 2, 0);
        drag(&mut og, &ctx, at, card_centre(5), vec![]);
        assert_eq!(og.members(), 0);
    }

    #[test]
    fn esc_cancels_a_drag_and_changes_nothing() {
        let (_d, mut og) = many(10);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let from = card_centre(0);
        let to = strip_slot(&og, 2, 0);
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(from)], Page::Operators);
        show_frame(&mut og, &ctx, vec![button(from, true)], Page::Operators);
        for k in 1..=8 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))], Page::Operators);
        }
        assert_eq!(og.drag, Some(dnd::Payload::Operator(0)), "the card is being dragged");
        show_frame(&mut og, &ctx, tap(Key::Escape), Page::Operators);
        assert!(og.drag.is_none(), "Esc cancels");
        show_frame(&mut og, &ctx, vec![button(to, false)], Page::Operators);
        assert_eq!(og.members(), 0, "the release adds nobody");
        // A right click cancels as well
        drag(&mut og, &ctx, from, to, vec![Event::PointerButton { pos: to, button: egui::PointerButton::Secondary, pressed: true, modifiers: Modifiers::NONE }]);
        assert_eq!(og.members(), 0);
        // A full team's box refuses and the note says why (a man's place there would swap him in)
        og.fill_roster(2);
        for k in 2..6 {
            og.target = 2;
            og.card_double_click(k);
        }
        assert_eq!(surnames(&og, 2).len(), 4);
        let before = og.plan.members.clone();
        let name = og.strip_layout(FRAME).names[2];
        let to = egui::pos2(name.x + name.w / 2.0, name.y + name.h / 2.0);
        drag(&mut og, &ctx, card_centre(8), to, vec![]);
        assert_eq!(og.plan.members.len(), before.len());
        assert!(og.note.as_deref().is_some_and(|n| n.ends_with("is full")), "{:?}", og.note);
    }

    #[test]
    fn pad_pick_up_moves_a_man_and_b_cancels() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        assert_eq!((surnames(&og, 0), surnames(&og, 1)), (vec!["ABLE".to_string(), "BAKER".to_string()], vec!["COLE".to_string()]));
        // A picks Able up, right moves him past Baker, A puts him down
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert!(og.of.carry.is_some(), "A picks the man up");
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Operators);
        assert_eq!(surnames(&og, 0), ["BAKER", "ABLE"]);
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert!(og.of.carry.is_none());
        assert_eq!(surnames(&og, 0), ["BAKER", "ABLE"], "put down where he was moved");
        // Baker up, down to RED, then B: all as it was
        og.of.cell = focus::cell_at(0, 0, og.team_size);
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Down)], Page::Operators);
        assert_eq!(surnames(&og, 1), ["COLE", "BAKER"], "down moves him to the next team");
        assert_eq!(pad_frame(&mut og, &ctx, vec![Action::Back], Page::Operators), Out::Stay, "B cancels, it does not leave");
        assert!(og.of.carry.is_none());
        assert_eq!((surnames(&og, 0), surnames(&og, 1)), (vec!["BAKER".to_string(), "ABLE".to_string()], vec!["COLE".to_string()]));
    }

    #[test]
    fn a_tab_change_cancels_a_pad_pick_up() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Operators);
        assert_eq!(surnames(&og, 0), ["BAKER", "ABLE"]);
        assert_eq!(pad_frame(&mut og, &ctx, vec![Action::RB], Page::Operators), Out::Tab(Page::Gear));
        assert!(og.of.carry.is_none(), "the tab change dropped the pick-up");
        assert_eq!(surnames(&og, 0), ["ABLE", "BAKER"], "and put him back");
        // Drawn on another page, a pick-up still held is let go the same way
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        pad_frame(&mut og, &ctx, vec![Action::Move(Dir::Right)], Page::Operators);
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        assert!(og.of.carry.is_none());
        assert_eq!(surnames(&og, 0), ["ABLE", "BAKER"]);
    }

    // ------------------------------------------------------------------ the group review's fixes

    #[test]
    fn a_pending_auto_is_dropped_when_the_roster_or_the_pick_changes() {
        let (_d, mut og) = many(12);
        // A plan's men put on the roster: the proposal is gone, B takes off nobody
        og.run_auto(None, false);
        assert!(og.auto_pending());
        og.load_roster(vec![]);
        og.load_roster(og.plan.members.clone());
        assert!(!og.auto_pending(), "a new roster drops it");
        let n = og.members();
        og.auto_undo();
        assert_eq!(og.members(), n, "B takes nobody off");
        // The team size, the mission and the pick leaving drop it too
        for change in 0..3 {
            og.plan.members.clear();
            og.set_team_size(4);
            og.run_auto(None, false);
            assert!(og.auto_pending());
            match change {
                0 => og.set_team_size(5),
                1 => og.set_auto_source(Vec::new(), None, Some(("OTHER".to_string(), crate::mission::Difficulty::Easy))),
                _ => og.leave_pick_roster(),
            }
            assert!(!og.auto_pending(), "change {change}");
        }
        // PLAY drops it
        let ctx = egui::Context::default();
        og.run_auto(None, false);
        let header = Header { mission: "M".to_string(), ..Header::default() };
        og.set_pad(vec![Action::Start]);
        assert_eq!(show_with(&mut og, &ctx, vec![], Page::Operators, &header), Out::Play);
        assert!(!og.auto_pending(), "PLAY keeps the squad and drops the proposal");
    }

    #[test]
    fn lone_wolf_and_max_operatives_cap_auto_and_adds_at_any_size() {
        for size in [4, 6] {
            // LONE WOLF: one man at any size
            let (_d, mut og) = many(30);
            og.set_team_size(size);
            og.set_auto_source(Vec::new(), Some(1), None);
            assert_eq!(og.roster_total(), 1, "size {size}");
            og.run_auto(None, true);
            assert_eq!(og.members(), 1, "size {size}");
            // A level whose MaxOperatives says three: three in all, AUTO and the dossier's ADD alike
            let (_d, mut og) = many(30);
            og.set_team_size(size);
            og.set_auto_source(Vec::new(), Some(3), None);
            og.run_auto(None, true);
            assert_eq!(og.members(), 3, "size {size}");
            og.plan.members.truncate(2);
            og.ops_primary(20);
            assert_eq!(og.members(), 3);
            og.ops_primary(21);
            assert_eq!(og.members(), 3, "size {size}: the fourth is not added");
            assert_eq!(og.swap, Some(21), "size {size}: a full roster asks who leaves");
        }
        // No cap: the size's own
        let (_d, mut og) = many(30);
        og.set_team_size(6);
        og.set_auto_source(Vec::new(), None, None);
        assert_eq!(og.roster_total(), 24);
    }

    #[test]
    fn auto_says_when_the_objectives_cannot_be_read() {
        let (_d, mut og) = many(6);
        og.set_auto_source(Vec::new(), None, Some(("NO_SUCH_MISSION".to_string(), crate::mission::Difficulty::Easy)));
        og.run_auto(None, true);
        assert!(og.note.as_deref().is_some_and(|n| n.contains("objectives could not be read")), "{:?}", og.note);
    }

    #[test]
    fn auto_and_its_key_wait_while_a_man_is_picked_up() {
        let (_d, mut og, ctx) = on_strip(Page::Operators, 0);
        og.ops.extend((0..6).map(|k| Operative { name: format!("Z{k}, X"), actor: format!("Z{k}.act"), specialty: "ASSAULT".to_string(), ..Operative::default() }));
        pad_frame(&mut og, &ctx, vec![Action::Confirm], Page::Operators);
        assert!(og.of.carry.is_some());
        let n = og.members();
        pad_frame(&mut og, &ctx, vec![Action::Auto], Page::Operators);
        assert_eq!((og.members(), og.auto_pending()), (n, false), "AUTO waits");
        assert!(og.of.carry.is_some());
    }

    #[test]
    fn a_double_click_on_a_bar_face_removes_him_and_clicks_nothing_else() {
        let (_d, mut og) = many(6);
        // One man on BLUE: once he is gone his place is empty, where a click would put the selected man
        og.fill_roster(1);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        og.sel = Some(5);
        let at = strip_slot(&og, 0, 0);
        let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let who = surnames(&og, 0)[0].clone();
        double_click(&mut og, &ctx, at, Page::Operators, button);
        assert_eq!(og.members(), 0, "removed");
        assert!(!surnames(&og, 0).contains(&who));
        assert!(rp::on_roster(&og.plan, &og.ops[5]).is_none(), "the click did not put the selected man in the place he left");
    }

    #[test]
    fn the_x_on_a_strip_face_takes_every_click() {
        // However many frames the pointer has rested on it before the button goes down, and however long it is held
        for (rest, held) in [(1, 1), (2, 1), (1, 2), (2, 2), (3, 1), (3, 3)] {
            let (_d, mut og) = many(6);
            og.fill_roster(3);
            let ctx = egui::Context::default();
            show_frame(&mut og, &ctx, vec![], Page::Operators);
            let (men, who) = (og.members(), surnames(&og, 0)[0].clone());
            let slot = og.strip_layout([1280.0, 800.0]).slots[0][0];
            let at = egui::pos2(slot.right() - 4.0, slot.y + 4.0);
            let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let face = strip_slot(&og, 0, 0);
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(face)], Page::Operators);
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(at)], Page::Operators);
            for _ in 0..rest {
                show_frame(&mut og, &ctx, vec![], Page::Operators);
            }
            show_frame(&mut og, &ctx, vec![button(true)], Page::Operators);
            for _ in 0..held {
                show_frame(&mut og, &ctx, vec![], Page::Operators);
            }
            show_frame(&mut og, &ctx, vec![button(false)], Page::Operators);
            assert_eq!(og.members(), men - 1, "{rest} frames of rest, {held} held: the click was lost");
            assert!(!surnames(&og, 0).contains(&who));
        }
    }

    /// Two clicks at `at` close together in time: a double-click
    fn double_click(og: &mut OpsGear, ctx: &egui::Context, at: egui::Pos2, page: Page, button: impl Fn(bool) -> Event) {
        let timed = |og: &mut OpsGear, events: Vec<Event>, t: f64| {
            let input = egui::RawInput { events, focused: true, time: Some(t), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
            ctx.run_ui(input, |ui| {
                og.show(ui, Header::default(), page);
            });
        };
        timed(og, vec![Event::PointerMoved(at)], 1.0);
        timed(og, vec![button(true)], 1.02);
        timed(og, vec![button(false)], 1.05);
        timed(og, vec![button(true)], 1.10);
        timed(og, vec![button(false)], 1.13);
        timed(og, vec![], 1.2);
    }

    #[test]
    fn a_real_double_click_on_a_card_adds_him() {
        let (_d, mut og) = many(6);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        og.target = 1;
        let at = card_centre(2);
        double_click(&mut og, &ctx, at, Page::Operators, |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        assert_eq!(surnames(&og, 1), ["M2"]);
    }

    #[test]
    fn a_right_click_that_cancels_a_drag_opens_no_menu() {
        let (_d, mut og) = many(10);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        let from = card_centre(0);
        let to = card_centre(1);
        let ev = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(from)], Page::Operators);
        show_frame(&mut og, &ctx, vec![ev(from, egui::PointerButton::Primary, true)], Page::Operators);
        for k in 1..=8 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))], Page::Operators);
        }
        assert!(og.drag.is_some());
        show_frame(&mut og, &ctx, vec![ev(to, egui::PointerButton::Secondary, true)], Page::Operators);
        show_frame(&mut og, &ctx, vec![ev(to, egui::PointerButton::Secondary, false)], Page::Operators);
        show_frame(&mut og, &ctx, vec![ev(to, egui::PointerButton::Primary, false)], Page::Operators);
        assert!(og.drag.is_none() && og.card_menu.is_none(), "the cancel opened no menu");
    }

    /// `drag` on GEAR
    fn gear_drag(og: &mut OpsGear, ctx: &egui::Context, from: egui::Pos2, to: egui::Pos2, before_release: Vec<Event>) {
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(og, ctx, vec![Event::PointerMoved(from)], Page::Gear);
        show_frame(og, ctx, vec![button(from, true)], Page::Gear);
        for k in 1..=8 {
            show_frame(og, ctx, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 8.0))], Page::Gear);
        }
        show_frame(og, ctx, before_release, Page::Gear);
        show_frame(og, ctx, vec![button(to, false)], Page::Gear);
        show_frame(og, ctx, vec![], Page::Gear);
    }

    #[test]
    fn a_face_dragged_on_gear_takes_its_new_place_in_the_team_and_is_never_removed_there() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        let me = og.member;
        let t = (0..TEAMS).find(|t| roster_model::bar(&og.plan)[*t].len() >= 2).expect("a team of two or more");
        let men = roster_model::bar(&og.plan)[t].clone();
        let (from, to) = (strip_slot(&og, t, 1), strip_slot(&og, t, 0));
        gear_drag(&mut og, &ctx, from, to, vec![]);
        assert_eq!(roster_model::bar(&og.plan)[t][..2], [men[1], men[0]], "the second man leads now");
        assert_eq!(og.member, me, "the man kitted stays");
        // Let go over the weapons, where OPERATORS has its grid: nothing changes, and he is still on the team
        let before = og.plan.members.clone();
        let first = strip_slot(&og, t, 0);
        gear_drag(&mut og, &ctx, first, card_centre(5), vec![]);
        assert_eq!(og.plan.members, before);
    }

    #[test]
    fn dragging_a_gear_slot_onto_a_face_gives_it_and_a_lost_pointer_ends_the_drag() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        let me = og.member;
        let mine = og.plan.members[me].weapons[0].clone();
        let bar = roster_model::bar(&og.plan);
        let (t, p, other) = (0..TEAMS).find_map(|t| bar[t].iter().position(|m| *m != me).map(|p| (t, p, bar[t][p]))).unwrap();
        og.plan.members[other].weapons[0] = "none.wpn".to_string();
        let slot = lay::gear(FRAME).slots[0];
        let from = egui::pos2(slot.x + slot.w / 2.0, slot.y + slot.h / 2.0);
        let to = strip_slot(&og, t, p);
        gear_drag(&mut og, &ctx, from, to, vec![]);
        assert!(og.drag.is_none());
        assert_eq!(og.plan.members[other].weapons[0], mine, "the PRIMARY slot dropped on his face gives him the weapon");
        assert_eq!(og.member, me, "the man kitted stays");
        // The pointer leaving the window ends a GEAR drag, as on OPERATORS
        og.plan.members[other].weapons[0] = "none.wpn".to_string();
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(from)], Page::Gear);
        show_frame(&mut og, &ctx, vec![button(from, true)], Page::Gear);
        for k in 1..=8 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(from + egui::vec2(0.0, 40.0 * k as f32))], Page::Gear);
        }
        assert!(matches!(og.drag, Some(dnd::Payload::Slot { slot: 0, .. })), "the slot is being dragged");
        show_frame(&mut og, &ctx, vec![Event::PointerGone], Page::Gear);
        assert!(og.drag.is_none(), "the pointer left the window: the drag ends");
        show_frame(&mut og, &ctx, vec![button(to, false)], Page::Gear);
        assert_eq!(og.plan.members[other].weapons[0], "none.wpn", "nothing given");
        // A GEAR drag is let go on OPERATORS
        og.drag = Some(dnd::Payload::Kit(0));
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        assert!(og.drag.is_none());
    }

    #[test]
    fn a_roster_refresh_ends_a_gear_drag_and_the_kit_popover() {
        let (_d, mut og, ctx) = on_strip(Page::Gear, 0);
        og.start_gear_drag(dnd::Payload::Item { slot: 0, file: "pw_a.wpn".to_string() });
        og.open_kit_pop(1);
        // The plan list's refresh drops the roster while the tile is held
        og.plan.members.clear();
        show_frame(&mut og, &ctx, vec![], Page::Gear);
        assert!(og.drag.is_none() && og.kit_pop.is_none(), "the drag and the popover went with the roster");
        // A drop applied all the same does nothing out of range
        og.do_gear_drop(dnd::Effect::Equip { slot: 0, file: "pw_a.wpn".to_string() });
        og.do_gear_drop(dnd::Effect::CopyKit { from: 5, to: 0 });
        og.do_gear_drop(dnd::Effect::Give { men: vec![3], slot: 0, file: "pw_a.wpn".to_string() });
        // Another roster in its place: a header drag of the old man ends too
        let (_d2, mut og, ctx) = on_strip(Page::Gear, 0);
        og.start_gear_drag(dnd::Payload::Loadout(0));
        og.end_gear_holds_on_a_new_roster();
        assert!(og.drag.is_some(), "the same roster: the drag goes on");
        og.plan.members.swap(0, 2);
        og.end_gear_holds_on_a_new_roster();
        assert!(og.drag.is_none(), "another man in his place: the drag ends");
        show_frame(&mut og, &ctx, vec![], Page::Gear);
    }

    #[test]
    fn a_drag_released_over_nothing_or_outside_the_window_changes_nothing() {
        let (_d, mut og) = many(10);
        let ctx = egui::Context::default();
        show_frame(&mut og, &ctx, vec![], Page::Operators);
        // Over nothing: the header's empty middle
        drag(&mut og, &ctx, card_centre(0), egui::pos2(640.0, 20.0), vec![]);
        assert_eq!(og.members(), 0);
        assert!(og.drag.is_none());
        // Out of the window: the pointer leaves, then the button is let go
        let from = card_centre(0);
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(from)], Page::Operators);
        show_frame(&mut og, &ctx, vec![button(from, true)], Page::Operators);
        for k in 1..=8 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(from + egui::vec2(0.0, 60.0 * k as f32))], Page::Operators);
        }
        assert!(og.drag.is_some());
        show_frame(&mut og, &ctx, vec![Event::PointerGone], Page::Operators);
        assert!(og.drag.is_none(), "the pointer left the window: the drag ends");
        show_frame(&mut og, &ctx, vec![button(egui::pos2(640.0, 790.0), false)], Page::Operators);
        assert_eq!(og.members(), 0);
        // And the window losing the focus ends one
        show_frame(&mut og, &ctx, vec![Event::PointerMoved(from)], Page::Operators);
        show_frame(&mut og, &ctx, vec![button(from, true)], Page::Operators);
        for k in 1..=8 {
            show_frame(&mut og, &ctx, vec![Event::PointerMoved(from + egui::vec2(0.0, 60.0 * k as f32))], Page::Operators);
        }
        assert!(og.drag.is_some());
        show_frame(&mut og, &ctx, vec![Event::WindowFocused(false)], Page::Operators);
        assert!(og.drag.is_none(), "focus lost: the drag ends");
    }

    #[test]
    fn a_face_dropped_on_favorites_stars_him() {
        let (_d, mut og) = many(6);
        og.fill_roster(2);
        let m = rp::team_members(&og.plan, 0)[0];
        let names: [String; TEAMS] = std::array::from_fn(|t| og.team_word(t));
        let k = rp::operative_of(&og.ops, &og.plan.members[m]).unwrap();
        assert_eq!(dnd::rule(&dnd::Payload::Face { member: m }, &dnd::Target::Favourites, &og.plan, &og.ops, 4, 8, &names), dnd::Drop::Does(dnd::Effect::Star { op: k }, dnd::STAR));
    }

    #[test]
    fn a_star_over_a_held_favourites_file_says_it_replaced_it() {
        let (_d, mut og) = many(3);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f.txt");
        std::fs::write(&file, "rr-launcher-favourites 9\noperator Future.act\n").unwrap();
        og.set_favourites_file(Some(file.clone()));
        og.toggle_favourite(1);
        assert!(og.note.as_deref().is_some_and(|n| n.contains("replaced")), "{:?}", og.note);
        assert!(favourites::load(&file).has_operator("M1.act"));
        // A star after that says nothing of it
        og.toggle_favourite(2);
        assert!(og.note.as_deref().is_some_and(|n| !n.contains("replaced")));
    }

    #[test]
    fn card_names_shrink_to_fit_at_1280_and_ellipsis_only_below_floor() {
        let (_d, og) = bare(&[("Chavez, Domingo", "ASSAULT"), ("Beckenbauer, Karl", "SNIPER"), ("Wolfschlegelsteinhausen, Hans", "RECON")]);
        let ctx = egui::Context::default();
        let size = [1280.0, 720.0];
        frame_sized(&ctx, size, vec![], |ui| {
            let u = lay::unit(size);
            let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u, origin: egui::Vec2::ZERO };
            let l = lay::ops(size);
            let parts = lay::card_parts(l.card_rect(0, 0.0), l.card_u);
            let name_r = cx.rect(&parts.name);
            let room = name_r.width() - 16.0 * u;

            let (short_sz, short_text) = og.card_name(&cx, name_r, "Chavez, Domingo");
            assert_eq!(short_sz, lay::CARD_NAME_SIZE, "a short surname keeps the card's normal size");
            assert_eq!(short_text, "CHAVEZ");
            assert!(og.text_w(&cx, short_sz, &short_text) <= room + 0.01);

            let (becken_sz, becken_text) = og.card_name(&cx, name_r, "Beckenbauer, Karl");
            assert!(becken_sz < lay::CARD_NAME_SIZE && becken_sz >= lay::CARD_NAME_FLOOR, "BECKENBAUER shrinks to fit: {becken_sz}");
            assert_eq!(becken_text, "BECKENBAUER", "BECKENBAUER is not cut");
            assert!(og.text_w(&cx, becken_sz, &becken_text) <= room + 0.01);

            let (long_sz, long_text) = og.card_name(&cx, name_r, "Wolfschlegelsteinhausen, Hans");
            assert_eq!(long_sz, lay::CARD_NAME_FLOOR, "a very long surname stops at the readable floor");
            assert!(long_text.ends_with(".."), "a surname cut at the floor takes an ellipsis: {long_text}");
            assert!(long_text.len() > 2 && og.text_w(&cx, long_sz, &long_text) <= room + 0.01);
        });
    }
}
