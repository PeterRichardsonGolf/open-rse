//! The planning pages' first two: BRIEFING and INTEL, and the question between INTEL and ROSTER
//! ("Would you like to use HQ's plan for this mission?").
//!
//! BRIEFING reads the mission's `.brf` (its name, place, date and time, its mission pictures, the
//! objective file, the briefs with their picture, text and voice, and the recon, weather and
//! forecast pictures). INTEL reads the mission's `.int` and then `common.int`: four categories
//! (people, organizations, newswire, miscellaneous) of entries, each with a header, a text and a
//! picture. Both draw the details block and the OBJECTIVES box of the mission; the pictures change
//! every five seconds and fade in over a second.
//!
//! What the original's pages do and this does not know yet stays blank or neutral.
//!

use std::path::PathBuf;

use super::debrief::{objective_texts, shown_name};
use super::layout::{Kind, Menus};
use super::{Draw, Effect, Shell, Widget};

/// The string arrays of a `.brf` have room for this many names
pub const MOST: usize = 10;
/// How many briefs get a button
pub const MOST_BUTTONS: usize = 5;
/// The pictures change this often, in seconds, and fade in over a second
pub const TICK: f32 = 5.0;
pub const FADE: f32 = 1.0;
/// Where the brief buttons stand: the first brief (MISSION ORDERS) at the template's place, the
/// others in rows above it from this one, a row apart
const BUTTON_TOP: i32 = 219;
const BUTTON_STEP: i32 = 20;
const FONT: &str = "OCRB10";
const BIG: &str = "IMPACT14_A";
const DETAILS_FONT: &str = "OCRA14_A";
/// The objectives box's empty row under its header: its height is not known, only where the first
/// objective stands under the header, measured on the original's frames (five less than a row of text)
pub(super) const GAP: &str = "GAP";
/// The three details lines' tops (name, location, date and time) and the label's box height
const DETAILS: [f32; 3] = [50.0, 69.0, 88.0];
const DETAILS_X: f32 = 419.0;
const LABEL_H: f32 = 16.0;
/// The OBJECTIVES box and the text box (the pages' two lists without rows of their own)
const OBJECTIVES_ID: i64 = 16;
const TEXT_ID: i64 = 17;
/// The look counts that make a row of the right stick's scroll: ten rows a second with the stick held right down
pub const STICK_ROW: f32 = 125.0;
/// The pictures' places: the middle one, the globe, the weather map, the forecast icon
const SLOTS: [[f32; 2]; 4] = [[187.0, 124.0], [416.0, 124.0], [416.0, 212.0], [547.0, 212.0]];
/// What each shows before it is set, by page
const DEFAULT_ART: [[&str; 4]; 2] = [["empty_picture", "pmw_brf_rcn", "pmw_brf_map", "pmw_brf_sat"], ["empty_picture", "pmw_int_rcn", "pmw_int_map", "pmw_int_sat"]];
/// The portrait's place on BRIEFING
const PORTRAIT: [f32; 2] = [38.0, 76.0];

/// What the question asks and leads to
pub const HQ_PLAN: &str = "hq_plan";
/// The setting behind the question's "disable this dialog" box (the original's PromptForDefaultPlan)
pub const PROMPT_CVAR: &str = "prompt_default_plan";

// ------------------------------------------------------------------ the files

/// One brief of a `.brf`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brief {
    /// Its button's words; empty: the role's name
    pub name: String,
    pub picture: String,
    pub text: String,
    pub audio: String,
}

/// A mission's briefing file
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brf {
    /// The string table keys of the name, the location, the date and the time
    pub keys: [String; 4],
    pub pictures: Vec<String>,
    pub objectives: String,
    pub briefs: Vec<Brief>,
    pub recon: Vec<String>,
    pub weather: Vec<String>,
    pub forecast: Vec<String>,
}

/// The words of a listing file in order, comments (`//` to the end of the line) left out; a quoted
/// word may hold spaces and may be empty
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut cur = String::new();
        let (mut quoted, mut any) = (false, false);
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    quoted = !quoted;
                    any = true;
                }
                '/' if !quoted && chars.peek() == Some(&'/') => break,
                c if c.is_whitespace() && !quoted => {
                    if any {
                        out.push(std::mem::take(&mut cur));
                        any = false;
                    }
                }
                c => {
                    cur.push(c);
                    any = true;
                }
            }
        }
        if any {
            out.push(cur);
        }
    }
    out
}

/// A picture's name as the shell finds it: no folder, no extension
pub fn stem(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match file.rsplit_once('.') {
        Some((s, e)) if e.eq_ignore_ascii_case("bmp") || e.eq_ignore_ascii_case("rsb") => s.to_string(),
        _ => file.to_string(),
    }
}

fn count(it: &mut std::vec::IntoIter<String>) -> usize {
    it.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// `n` names, the first `MOST` kept
fn names(it: &mut std::vec::IntoIter<String>, n: usize) -> Vec<String> {
    let all: Vec<String> = it.take(n).collect();
    all.into_iter().take(MOST).collect()
}

/// A `.brf`: the four keys, the mission pictures, the objective file, the briefs, then the recon,
/// weather and forecast pictures. A string array keeps the first `MOST` names.
pub fn parse_brf(text: &str) -> Option<Brf> {
    let mut it = words(text).into_iter();
    let keys = [it.next()?, it.next()?, it.next()?, it.next()?];
    let n = count(&mut it);
    let pictures = names(&mut it, n);
    let objectives = it.next().unwrap_or_default();
    let n = count(&mut it);
    let mut briefs = Vec::new();
    for _ in 0..n {
        let mut f = || it.next().unwrap_or_default();
        let b = Brief { name: f(), picture: f(), text: f(), audio: f() };
        if briefs.len() < MOST {
            briefs.push(b);
        }
    }
    let n = count(&mut it);
    let recon = names(&mut it, n);
    let n = count(&mut it);
    let weather = names(&mut it, n);
    let n = count(&mut it);
    let forecast = names(&mut it, n);
    Some(Brf { keys, pictures, objectives, briefs, recon, weather, forecast })
}

/// One entry of an intel file
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// The string table key of the header shown in the list
    pub header: String,
    pub text: String,
    pub bitmap: String,
}

/// The four categories' names' keys, in the file's order
pub const CATEGORIES: [&str; 4] = ["PMIW_PEOPLE", "PMIW_ORGANIZATIONS", "PMIW_NEWSWIRE", "PMIW_MISCELLANEOUS"];

/// An intel file's four categories, in order
pub fn parse_int(text: &str) -> Option<[Vec<Entry>; 4]> {
    let w = words(text);
    let mut it = w.into_iter();
    let mut out: [Vec<Entry>; 4] = Default::default();
    for cat in out.iter_mut() {
        let n: usize = it.next()?.trim().parse().ok()?;
        for _ in 0..n {
            let e = Entry { header: it.next()?, text: it.next().unwrap_or_default(), bitmap: it.next().unwrap_or_default() };
            cat.push(e);
        }
    }
    Some(out)
}

/// The intel the page lists
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Intel {
    pub cats: [Vec<Entry>; 4],
    /// How many of each category's first rows are the mission's own (the first file's): drawn in
    /// the "new" colour
    pub new: [usize; 4],
}

impl Intel {
    /// The mission's own file, then `common.int` appended after each category (a custom mission
    /// lists no earlier missions' files)
    pub fn from_texts(own: Option<&str>, common: Option<&str>) -> Intel {
        Intel::from_chain(own, &[], common)
    }

    /// The mission's own file, then the earlier missions' files in the order given, then `common.int`, each appended
    /// after each category; the first file's rows are the new ones
    pub fn from_chain(own: Option<&str>, earlier: &[&str], common: Option<&str>) -> Intel {
        let mut intel = Intel::default();
        if let Some(own) = own.and_then(parse_int) {
            intel.new = [own[0].len(), own[1].len(), own[2].len(), own[3].len()];
            intel.cats = own;
        }
        for more in earlier.iter().copied().chain(common).filter_map(parse_int) {
            for (cat, more) in intel.cats.iter_mut().zip(more) {
                cat.extend(more);
            }
        }
        intel
    }

    /// The files of `mission`: its own `.int`, the earlier campaign missions' from the newest down (empty names left
    /// out), then `common.int`
    pub fn load(dp: &crate::datapath::DataPath, mission: &str, earlier: &[String]) -> Intel {
        let read = |name: &str| {
            let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            dp.find_in(&["text/intel"], &stem, "int").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
        };
        let before: Vec<String> = earlier.iter().rev().filter(|n| !n.is_empty()).filter_map(|n| read(n)).collect();
        let before: Vec<&str> = before.iter().map(String::as_str).collect();
        Intel::from_chain(read(mission).as_deref(), &before, read("common").as_deref())
    }
}

// ------------------------------------------------------------------ what the pages hold

/// One of the pictures: what shows, what it fades in over, and since when
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pic {
    pub cur: Option<String>,
    pub prev: Option<String>,
    pub since: f32,
}

/// A page's four pictures (middle, globe, weather, forecast), the place each is at in its list
/// (they start at 1 and step before use, wrapping), and when they step next
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub pics: [Pic; 4],
    pub idx: [usize; 4],
    pub next: f32,
}

impl Default for View {
    fn default() -> View {
        View { pics: Default::default(), idx: [1; 4], next: 0.0 }
    }
}

/// What the two pages keep for a planning session
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pages {
    pub brf: Option<Brf>,
    pub intel: Intel,
    loaded: bool,
    /// The brief shown, and whether BRIEFING has been shown in this session yet
    pub selected: usize,
    pub seen: bool,
    /// The question has been asked in this session
    pub hq_asked: bool,
    pub views: [View; 2],
    /// INTEL's category and entry
    pub cat: usize,
    pub entry: usize,
    /// The first row of the objectives and of the text shown
    pub obj_top: usize,
    pub text_top: usize,
    /// The right stick's travel not yet come to a row
    stick_rest: f32,
}

/// The brief buttons beyond the first (the toml has the one): the same button in the rows above it
pub fn add_buttons(menus: &mut Menus) {
    let Some(screen) = menus.screens.get_mut("planning_briefing") else { return };
    let Some(template) = screen.widgets.iter().find(|w| w.kind == Kind::TextButton && w.id == 11).cloned() else { return };
    if screen.widgets.iter().any(|w| w.kind == Kind::TextButton && w.id == 12) {
        return;
    }
    for k in 1..MOST_BUTTONS {
        screen.widgets.push(Widget { id: 11 + k as i64, y: BUTTON_TOP + BUTTON_STEP * (k as i32 - 1), ..template.clone() });
    }
}

/// The words a brief's button and the page's title take when the brief has no name of its own, by
/// the brief's place (a sixth brief and later have none)
pub fn role_key(i: usize) -> Option<&'static str> {
    ["PMBW_MISSION_ORDERS", "PMBW_CONTROL", "PMBW_COMMANDER", "PMBW_ADVISOR_1", "PMBW_ADVISOR_2"].get(i).copied()
}

/// What a rectangle's rows do: how many rows from `top` fit whole in `area` high
fn fit(heights: &[f32], top: usize, area: f32) -> usize {
    heights.iter().skip(top).enumerate().take_while(|(k, h)| (*k + 1) as f32 * **h <= area).count()
}

/// The first row such that every row from it on fits (the farthest a box scrolls)
pub(super) fn most_top(heights: &[f32], area: f32) -> usize {
    (0..heights.len()).find(|t| fit(heights, *t, area) == heights.len() - t).unwrap_or(0)
}

impl Shell {
    /// Which of the two pages is the screen: 0 BRIEFING, 1 INTEL
    pub(super) fn brief_screen(&self) -> Option<usize> {
        match self.screen.as_str() {
            "planning_briefing" => Some(0),
            "planning_intel" => Some(1),
            _ => None,
        }
    }

    /// The page in front with nothing over it
    pub(super) fn brief_active(&self) -> bool {
        self.brief_screen().is_some() && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none() && self.plan_win.is_none()
    }

    fn brief_mission(&self) -> Option<(String, crate::mission::Difficulty)> {
        self.planner.as_ref().map(|p| (p.mission.clone(), p.difficulty))
    }

    /// The intel files of the campaign missions before the one planned; none outside a campaign
    fn campaign_earlier_intel(&self) -> Vec<String> {
        let Some(play) = self.camp_play.as_ref() else { return Vec::new() };
        crate::gamedata::campaign_list(&self.assets.dp.root, &play.pack)
            .and_then(|p| std::fs::read(p).ok())
            .map(|t| super::content::earlier_intel(&String::from_utf8_lossy(&t), &play.mission))
            .unwrap_or_default()
    }

    /// The mission's files, read when the pages are first shown
    pub(super) fn brief_load(&mut self) {
        if self.brief.loaded {
            return;
        }
        self.brief.loaded = true;
        let Some((mission, _)) = self.brief_mission() else { return };
        let text = self.brief_of(&mission).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        self.brief.brf = text.as_deref().and_then(parse_brf);
        self.brief.intel = Intel::load(&self.assets.dp, &mission, &self.campaign_earlier_intel());
    }

    /// A page comes up: BRIEFING on its first brief the first time, INTEL on its category
    pub(super) fn brief_shown(&mut self, page: usize) {
        self.brief_load();
        let first = !self.brief.seen;
        if page == 0 {
            if first {
                self.brief.seen = true;
                let n = self.brief.brf.as_ref().map_or(0, |b| b.briefs.len());
                self.brief_select(usize::from(n >= 2), true);
            }
        } else {
            self.intel_choose(self.brief.cat);
        }
        for slot in usize::from(page == 1)..4 {
            self.brief_step(page, slot);
        }
        self.brief.views[page].next = self.time + TICK;
    }

    /// Leaving BRIEFING: its voice stops
    pub(super) fn brief_left(&mut self, from: &str) {
        if from == "planning_briefing" && self.screen != from {
            self.effects.push(Effect::Voice(None));
        }
    }

    /// Choosing brief `i`: the voice stops and the brief's plays (also when it is the one shown); the
    /// brief shown changes, and its text starts at the top
    pub(super) fn brief_select(&mut self, i: usize, force: bool) {
        let Some(brief) = self.brief.brf.as_ref().and_then(|b| b.briefs.get(i)).cloned() else { return };
        self.effects.push(Effect::Voice((!brief.audio.is_empty()).then(|| format!("english/{}", brief.audio))));
        if i == self.brief.selected && !force {
            return;
        }
        self.brief.selected = i;
        self.brief.text_top = 0;
        self.brief.obj_top = 0;
    }

    /// A category of INTEL chosen: its first entry is
    pub(super) fn intel_choose(&mut self, cat: usize) {
        self.brief.cat = cat.min(3);
        self.scroll.retain(|(s, _), _| s != "planning_intel");
        self.intel_pick(0);
    }

    /// An entry chosen: its text from the top, its picture fading in
    pub(super) fn intel_pick(&mut self, n: usize) {
        self.brief.entry = n;
        self.brief.text_top = 0;
        let bitmap = self.brief.intel.cats[self.brief.cat].get(n).map(|e| stem(&e.bitmap));
        match bitmap {
            Some(name) => self.brief_set_pic(1, 0, name),
            None => self.brief.views[1].pics[0] = Pic::default(),
        }
    }

    /// The next picture of a slot in its list (the list's place steps first and wraps), shown when its
    /// file is found
    fn brief_step(&mut self, page: usize, slot: usize) {
        let Some(b) = self.brief.brf.as_ref() else { return };
        let list = match slot {
            0 => &b.pictures,
            1 => &b.recon,
            2 => &b.weather,
            _ => &b.forecast,
        };
        if list.is_empty() {
            return;
        }
        let v = &mut self.brief.views[page];
        v.idx[slot] = (v.idx[slot] + 1) % list.len();
        let name = stem(&list[v.idx[slot]]);
        self.brief_set_pic(page, slot, name);
    }

    fn brief_set_pic(&mut self, page: usize, slot: usize, name: String) {
        if self.assets.bitmap_path(&name).is_none() || self.brief.views[page].pics[slot].cur.as_deref() == Some(name.as_str()) {
            return;
        }
        let time = self.time;
        let pic = &mut self.brief.views[page].pics[slot];
        pic.prev = pic.cur.take();
        pic.cur = Some(name);
        pic.since = time;
    }

    /// Every five seconds the pictures step
    pub(super) fn brief_tick(&mut self) {
        let Some(page) = self.brief_screen() else { return };
        if self.time < self.brief.views[page].next {
            return;
        }
        self.brief.views[page].next = self.time + TICK;
        for slot in usize::from(page == 1)..4 {
            self.brief_step(page, slot);
        }
    }

    // ------------------------------------------------------------------ words, buttons, lists

    /// The label of a brief's button: its name, else its role's
    fn brief_label(&self, i: usize) -> String {
        let Some(b) = self.brief.brf.as_ref().and_then(|b| b.briefs.get(i)) else { return String::new() };
        if !b.name.is_empty() {
            return b.name.clone();
        }
        role_key(i).map(|k| self.tables.text(k)).unwrap_or_default()
    }

    /// The words of the pages' labels and text buttons the toml gives no key for
    pub(super) fn brief_text(&self, w: &Widget) -> Option<String> {
        let page = self.brief_screen()?;
        let t = |k: &str| self.tables.text(k);
        match w.kind {
            Kind::Label => match (w.x, w.y) {
                (248, 430) => Some(t(["PMBW_TITLE", "PMIW_TITLE"][page])),
                // The title is the shown brief's role word by its place, whatever the brief's name
                (37, 44) if page == 0 => Some(role_key(self.brief.selected).map(t).unwrap_or_default()),
                (37, 44) => Some(t("PMIW_CATEGORIES")),
                // The details block is drawn with the page
                (419, 50 | 69 | 88) => Some(String::new()),
                _ => None,
            },
            Kind::TextButton if page == 0 => Some(self.brief_label((w.id - 11).max(0) as usize)),
            Kind::TextButton => CATEGORIES.get((w.id - 11).max(0) as usize).map(|k| t(k)),
            _ => None,
        }
    }

    /// The strips right of the objectives box and of the text box are drawn only when the box scrolls
    /// (b02 and j01 show none, c01 shows the text box's)
    pub(super) fn brief_frame_hidden(&self, w: &Widget) -> bool {
        let Some(page) = self.brief_screen() else { return false };
        let (id, rows) = match (w.x, w.y, w.w, w.h) {
            (384, 42, 20, 70) => (OBJECTIVES_ID, self.row_heights(&self.objective_rows(page))),
            (594, 297, 20, 92) => (TEXT_ID, vec![self.assets.text_height(FONT); self.text_rows(page).len()]),
            _ => return false,
        };
        self.brief_widget(id).is_none_or(|b| most_top(&rows, Self::area_of(b)) == 0)
    }

    /// A brief's button beyond the briefs there are is not drawn
    pub(super) fn brief_visible(&self, w: &Widget) -> bool {
        if self.screen != "planning_briefing" || self.options.is_some() || w.kind != Kind::TextButton || w.id < 11 {
            return true;
        }
        let n = self.brief.brf.as_ref().map_or(0, |b| b.briefs.len().min(MOST_BUTTONS));
        ((w.id - 11) as usize) < n
    }

    /// An INTEL category with no entries is greyed
    pub(super) fn brief_disabled(&self, w: &Widget) -> bool {
        self.screen == "planning_intel" && w.kind == Kind::TextButton && (11..=14).contains(&w.id) && self.brief.intel.cats[(w.id - 11) as usize].is_empty()
    }

    /// The brief or the category shown is the lit button
    pub(super) fn brief_toggled(&self, w: &Widget) -> Option<bool> {
        if w.kind != Kind::TextButton || w.id < 11 {
            return None;
        }
        match self.screen.as_str() {
            "planning_briefing" => Some(self.brief.selected == (w.id - 11) as usize),
            "planning_intel" => Some(self.brief.cat == (w.id - 11) as usize),
            _ => None,
        }
    }

    pub(super) fn brief_action(&mut self, id: i64) {
        match (self.screen.as_str(), id) {
            ("planning_briefing", 11..=15) => self.brief_select((id - 11) as usize, false),
            ("planning_intel", 11..=14) => self.intel_choose((id - 11) as usize),
            _ => {}
        }
    }

    pub(super) fn intel_rows(&self) -> Vec<String> {
        self.brief.intel.cats[self.brief.cat].iter().map(|e| self.tables.text(&e.header)).collect()
    }

    /// The colour of a row of INTEL's entry list: the mission's own rows in the "new" colour until
    /// picked
    pub(super) fn brief_row_colour(&self, widget: usize, n: usize, lit: bool) -> Option<super::Rgb> {
        if self.screen != "planning_intel" || lit || self.widgets().get(widget).is_none_or(|w| w.id != 15) {
            return None;
        }
        (n < self.brief.intel.new[self.brief.cat]).then(|| self.tables.colour(Some("RSC_PMI_CATEGORIES_TEXT_NEW")))
    }

    // ------------------------------------------------------------------ the question

    /// The default plan's file, when the mission names one that exists
    fn hq_file(&self) -> Option<PathBuf> {
        self.hq_default.clone().filter(|p| p.is_file())
    }

    fn prompt_default_wanted(&self) -> bool {
        !matches!(self.cvars.get(PROMPT_CVAR), Some(super::Cvar::Bool(false)))
    }

    /// Going on from INTEL: the question once per planning session, when the setting is on and the
    /// mission names a plan. True when it was asked (the page stays).
    pub(super) fn hq_prompt(&mut self) -> bool {
        if self.brief.hq_asked || !self.prompt_default_wanted() || self.hq_file().is_none() || self.menus.screen("prompt").is_none() {
            return false;
        }
        self.brief.hq_asked = true;
        self.message = None;
        self.show_prompt("prompt", "PMIW_CANCEL_PROMPT", HQ_PLAN, true);
        true
    }

    /// The question answered. The box says whether it asks again. YES loads the mission's default
    /// plan as the plan window's LOAD does, and goes to ROSTER; NO loads nothing and goes to ROSTER.
    pub(super) fn hq_answered(&mut self, yes: bool, ticked: bool) {
        if ticked != !self.prompt_default_wanted() {
            self.cvars.insert(PROMPT_CVAR.to_string(), super::Cvar::Bool(!ticked));
            self.effects.push(Effect::Cvar(format!("{PROMPT_CVAR} {}", u8::from(!ticked))));
        }
        if yes {
            // A file that is not there leaves the page showing
            if let Some(path) = self.hq_file() {
                self.load_plan_file(&path);
            }
        } else {
            self.goto("planning_roster");
        }
    }

    /// The default plan taken, for a state that shows a page beyond the question
    pub(super) fn hq_take(&mut self) {
        if let (Some(path), Some(p)) = (self.hq_file(), self.planner.as_ref()) {
            if let Ok(loaded) = crate::plan::planner::Planner::load(&p.mission, p.difficulty, &path) {
                self.planner = Some(loaded);
                self.plan_worked = None;
                self.plan_replaced();
            }
        }
        self.brief.hq_asked = true;
    }

    // ------------------------------------------------------------------ the boxes

    fn brief_widget(&self, id: i64) -> Option<&Widget> {
        self.menus.screen(&self.screen)?.widgets.iter().find(|w| w.kind == Kind::List && w.id == id)
    }

    /// The objectives box's rows: the header, an empty row, then the objectives wrapped to the box
    fn objective_rows(&self, page: usize) -> Vec<(&'static str, String)> {
        let Some(w) = self.brief_widget(OBJECTIVES_ID) else { return Vec::new() };
        let width = Self::wrap_width(w);
        let mut rows = vec![(BIG, self.tables.text(["PMBW_OBJECTIVES", "PMIW_OBJECTIVES"][page])), (GAP, String::new())];
        if let Some((mission, difficulty)) = self.brief_mission() {
            for goal in objective_texts(&self.assets, &self.tables, &mission, difficulty) {
                rows.extend(self.wrap_lines(FONT, &goal, width).into_iter().map(|l| (FONT, l)));
            }
        }
        rows
    }

    /// The text shown: the brief's, or the entry's, as files of the data path
    fn brief_body(&self, page: usize) -> String {
        let (dir, file) = if page == 0 {
            ("text/briefing/english", self.brief.brf.as_ref().and_then(|b| b.briefs.get(self.brief.selected)).map(|b| b.text.clone()))
        } else {
            ("text/intel/english", self.brief.intel.cats[self.brief.cat].get(self.brief.entry).map(|e| e.text.clone()))
        };
        file.filter(|f| !f.is_empty())
            .and_then(|f| crate::langpath::find_with(&format!("{dir}/{f}"), |r| self.assets.dp.find(r)))
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).trim().to_string())
            .unwrap_or_default()
    }

    /// Text wrapped to a width, its line breaks kept (an empty line stays a gap)
    pub(super) fn wrap_lines(&self, font: &str, text: &str, width: f32) -> Vec<String> {
        self.wrap_first(font, text, width, usize::MAX)
    }

    /// The first `most` rows of `wrap_lines`, wrapping no more of the text than they take
    pub(super) fn wrap_first(&self, font: &str, text: &str, width: f32, most: usize) -> Vec<String> {
        let mut out = Vec::new();
        for line in text.replace('\r', "").split('\n') {
            if out.len() >= most {
                break;
            }
            if line.trim().is_empty() {
                out.push(String::new());
            } else {
                out.extend(self.wrap_to(font, line.trim_end(), width, most - out.len()));
            }
        }
        out.truncate(most);
        out
    }

    pub(super) fn text_rows(&self, page: usize) -> Vec<String> {
        let Some(w) = self.brief_widget(TEXT_ID) else { return Vec::new() };
        let width = Self::wrap_width(w);
        self.wrap_lines(FONT, &self.brief_body(page), width)
    }

    /// How wide a box's text wraps: the box's area less the inset at its left (measured on the
    /// original's INTEL frames, where a line is wrapped before a word that would end past it)
    pub(super) fn wrap_width(w: &Widget) -> f32 {
        w.list_area.first().copied().unwrap_or(w.w as i64) as f32 - w.list_text_inset.first().copied().unwrap_or(0) as f32
    }

    /// The area (height) a box shows rows in
    pub(super) fn area_of(w: &Widget) -> f32 {
        w.list_area.get(1).copied().unwrap_or(w.h as i64) as f32
    }

    fn row_h(&self, font: &str) -> f32 {
        // An empty row has no height of its own
        self.assets.text_height(if font == GAP { FONT } else { font })
    }

    pub(super) fn row_heights(&self, rows: &[(&str, String)]) -> Vec<f32> {
        rows.iter().map(|(f, _)| self.row_h(f)).collect()
    }

    /// Draw a box's rows from `top`, clipped to its area, and its scroll bar when the rows do not all fit
    pub(super) fn draw_rows(&self, out: &mut Vec<Draw>, w: &Widget, rows: &[(&str, String, [u8; 3])], top: usize) {
        let heights: Vec<f32> = rows.iter().map(|(f, _, _)| self.row_h(f)).collect();
        let area = Self::area_of(w);
        let inset = [w.list_text_inset.first().copied().unwrap_or(0) as f32, w.list_text_inset.get(1).copied().unwrap_or(0) as f32];
        let top = top.min(most_top(&heights, area));
        out.push(Draw::Clip(Some([w.x as f32, w.y as f32, w.w as f32, w.h as f32])));
        // Each row at its number from the top times its own height, drawn when all of it fits
        for (k, ((font, text, colour), h)) in rows.iter().zip(&heights).skip(top).take(fit(&heights, top, area)).enumerate() {
            if !text.is_empty() {
                self.text(out, font, None, text, w.x as f32 + inset[0], w.y as f32 + inset[1] + k as f32 * h, *colour);
            }
        }
        out.push(Draw::Clip(None));
        // The bar shows only when the rows do not all fit
        let key = if self.screen == super::plan_pages::EXECUTE { super::scrollbar::Key::ExecObj } else if self.brief_screen().is_none() { super::scrollbar::Key::History } else if w.id == OBJECTIVES_ID { super::scrollbar::Key::BriefObj } else { super::scrollbar::Key::BriefText };
        if let Some(bar) = self.box_bar(key, w, &heights, top) {
            self.draw_scrollbar(out, &bar);
        }
    }

    /// A box's bar from the heights of its rows: the rows past the area are its scroll
    pub(super) fn box_bar(&self, key: super::scrollbar::Key, w: &Widget, heights: &[f32], top: usize) -> Option<super::scrollbar::Spec> {
        let area = Self::area_of(w);
        let max = most_top(heights, area);
        (max > 0).then(|| self.bar_spec(key, w, top, max, fit(heights, top.min(max), area))).flatten()
    }

    /// The bars of the objectives box and the text box of the page in front
    pub(super) fn brief_bars(&self) -> Vec<super::scrollbar::Spec> {
        use super::scrollbar::Key;
        let Some(page) = self.brief_screen().filter(|_| self.brief_active()) else { return Vec::new() };
        let mut bars = Vec::new();
        if let Some(w) = self.brief_widget(OBJECTIVES_ID) {
            let h = self.row_heights(&self.objective_rows(page));
            bars.extend(self.box_bar(Key::BriefObj, w, &h, self.brief.obj_top));
        }
        if let Some(w) = self.brief_widget(TEXT_ID) {
            let h = vec![self.assets.text_height(FONT); self.text_rows(page).len()];
            bars.extend(self.box_bar(Key::BriefText, w, &h, self.brief.text_top));
        }
        bars
    }

    // ------------------------------------------------------------------ the pointer and the wheel

    fn brief_boxes(&self, page: usize) -> [(i64, usize, usize); 2] {
        let (obj, txt) = (self.objective_rows(page), self.text_rows(page));
        [(OBJECTIVES_ID, obj.len(), self.brief.obj_top), (TEXT_ID, txt.len(), self.brief.text_top)]
    }

    /// Scroll a box a row: `by` above 0 up
    fn brief_scroll(&mut self, id: i64, by: f32) {
        let Some(page) = self.brief_screen() else { return };
        let Some(w) = self.brief_widget(id).cloned() else { return };
        let area = Self::area_of(&w);
        let most = if id == OBJECTIVES_ID {
            let rows = self.objective_rows(page);
            most_top(&self.row_heights(&rows), area)
        } else {
            most_top(&vec![self.assets.text_height(FONT); self.text_rows(page).len()], area)
        };
        let top = if id == OBJECTIVES_ID { &mut self.brief.obj_top } else { &mut self.brief.text_top };
        *top = if by > 0.0 { top.saturating_sub(1) } else { (*top + 1).min(most) };
    }

    /// The pad's right stick, in the look's counts (down above 0): it scrolls the page's text boxes a row at a
    /// time. The bumpers stay the pages' own.
    pub fn stick_scroll(&mut self, dy: f32) {
        let exec = self.execute_active();
        if !self.brief_active() && !exec {
            self.brief.stick_rest = 0.0;
            return;
        }
        if dy * self.brief.stick_rest < 0.0 {
            self.brief.stick_rest = 0.0;
        }
        self.brief.stick_rest += dy;
        while self.brief.stick_rest.abs() >= STICK_ROW {
            let by = self.brief.stick_rest.signum();
            self.brief.stick_rest -= by * STICK_ROW;
            if exec {
                self.exec_scroll(-by);
                continue;
            }
            for id in [OBJECTIVES_ID, TEXT_ID] {
                self.brief_scroll(id, -by);
            }
        }
    }

    /// The wheel over a box scrolls it
    pub(super) fn brief_wheel(&mut self, by: f32) -> bool {
        for id in [OBJECTIVES_ID, TEXT_ID] {
            let Some(w) = self.brief_widget(id) else { continue };
            if super::contains([w.x as f32, w.y as f32, w.w as f32, w.h as f32], self.pointer) {
                self.brief_scroll(id, by);
                return true;
            }
        }
        false
    }

    // ------------------------------------------------------------------ drawing

    fn draw_brief_pic(&self, out: &mut Vec<Draw>, page: usize, slot: usize) {
        let [x, y] = SLOTS[slot];
        let pic = &self.brief.views[page].pics[slot];
        let alpha = ((self.time - pic.since) / FADE).clamp(0.0, 1.0);
        let put = |out: &mut Vec<Draw>, name: &str, alpha: f32| out.push(Draw::Bitmap { name: name.to_string(), frame: 0, frames: 1, x, y, src: None, size: None, alpha });
        match (&pic.prev, &pic.cur) {
            (_, None) => {
                // Nothing set: the widget's own art (INTEL's middle one is left empty)
                if slot != 0 || page == 0 {
                    put(out, DEFAULT_ART[page][slot], 1.0);
                }
            }
            (prev, Some(cur)) => {
                put(out, prev.as_deref().unwrap_or(DEFAULT_ART[page][slot]), 1.0);
                put(out, cur, alpha);
            }
        }
    }

    /// The pages' own drawing, over the toml's widgets: the pictures, the details block, the
    /// OBJECTIVES box, the text box, the portrait, and the line of help
    pub(super) fn draw_brief_page(&self, out: &mut Vec<Draw>) {
        let Some(page) = self.brief_screen() else { return };
        let t = &self.tables;
        for slot in 0..4 {
            self.draw_brief_pic(out, page, slot);
        }
        if page == 0 {
            let b = self.brief.brf.as_ref().and_then(|b| b.briefs.get(self.brief.selected));
            if let Some(name) = b.map(|b| stem(&b.picture)).filter(|n| !n.is_empty() && self.assets.bitmap_path(n).is_some()) {
                self.bitmap(out, &name, 0, 1, PORTRAIT[0], PORTRAIT[1]);
            }
        }
        // The mission's name without its first word (a course's whole), its place, its date and time, in capitals
        if let Some(brf) = &self.brief.brf {
            let say = |k: usize| t.text(&brf.keys[k]);
            let lines = [shown_name(&say(0), self.training_play).to_uppercase(), say(1).to_uppercase(), format!("{} {}", say(2), say(3)).trim().to_uppercase()];
            let h = self.assets.text_height(DETAILS_FONT);
            for (line, y) in lines.iter().zip(DETAILS) {
                self.text(out, DETAILS_FONT, Some(1), line, DETAILS_X, y + ((LABEL_H - h) / 2.0).round(), t.colour(Some("RSC_DEFAULT_TEXT")));
            }
        }
        let prefix = ["PMB", "PMI"][page];
        if let Some(w) = self.brief_widget(OBJECTIVES_ID) {
            let rows: Vec<(&str, String, [u8; 3])> = self
                .objective_rows(page)
                .into_iter()
                .enumerate()
                .map(|(n, (f, s))| (f, s, t.colour(Some(&format!("RSC_{prefix}_OBJECTIVES_TEXT{}", if n == 0 { "_HIGHLIGHTED" } else { "" })))))
                .collect();
            self.draw_rows(out, w, &rows, self.brief.obj_top);
        }
        if let Some(w) = self.brief_widget(TEXT_ID) {
            let colour = t.colour(Some(&format!("RSC_{prefix}_DESCRIPTION_TEXT")));
            let rows: Vec<(&str, String, [u8; 3])> = self.text_rows(page).into_iter().map(|s| (FONT, s, colour)).collect();
            self.draw_rows(out, w, &rows, self.brief.text_top);
        }
        self.draw_brief_help(out, page);
    }

    /// The line over the foot of the page: what the bar's button with the focus does
    fn draw_brief_help(&self, out: &mut Vec<Draw>, page: usize) {
        // Nothing until the pointer or a key has moved (the original's frame b02 shows none)
        if self.tip_by.is_none() {
            return;
        }
        let pre = ["PMBW", "PMIW"][page];
        let focused = self.focus.and_then(|f| self.widgets().get(f)).filter(|w| w.kind.is_button()).map(|w| w.id);
        let key = match focused {
            // BRIEFING's left arrow: the words say "return to campaign mode menu"; what a custom
            // mission's says is not known
            Some(0) if page == 0 => return,
            Some(0) => "LEFT",
            Some(1) => "RIGHT",
            Some(5) => "LOAD_SAVE",
            Some(6) => "HELP",
            Some(7) => "SELECTION",
            _ => return,
        };
        let h = self.assets.text_height(FONT);
        let text = self.clipped(FONT, &self.tables.text(&format!("{pre}_{key}")), 585.0);
        self.text(out, FONT, None, &text, 28.0, (400.0 + (15.0 - h) / 2.0).round(), self.tables.colour(Some("RSC_HT_TEXT_NORMAL")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRF: &str = "//---\n// Briefing\n\nMSN_NAME_CL01\nMSN_LOCATION_CL01\nMSN_DATE_CL01\nMSN_TIME_CL01\n\n2\t// bitmaps\n\"cl01_briefing_video01.bmp\"\t// one\n\"cl01_briefing_video02.bmp\"\n\n\"cl01_HRC.hrc\"\t// objectives\n\n3\n\"\" // name\n\"mo_a01_0.bmp\"\n\"mo_CL01_0.txt\"\n\"mo_hrc.wav\"\n\"\"\n\"na_a01_0.bmp\"\n\"na_CL01_0.txt\"\n\"na_CL01_0.wav\"\n\"John Clark\"\n\"jc_a01_0.bmp\"\n\"jc_CL01_0.txt\"\n\"jc_CL01_0.wav\"\n1\n\"cl01_reconsat_01.bmp\"\n3\n\"w1.bmp\"\n\"w2.bmp\"\n\"w3.bmp\"\n1\n\"forecast_daycloudy.bmp\"\n";

    #[test]
    fn a_brf_is_read_in_the_originals_order() {
        let b = parse_brf(BRF).unwrap();
        assert_eq!(b.keys, ["MSN_NAME_CL01", "MSN_LOCATION_CL01", "MSN_DATE_CL01", "MSN_TIME_CL01"]);
        assert_eq!(b.pictures, ["cl01_briefing_video01.bmp", "cl01_briefing_video02.bmp"]);
        assert_eq!(b.objectives, "cl01_HRC.hrc");
        assert_eq!(b.briefs.len(), 3);
        assert_eq!(b.briefs[0], Brief { name: String::new(), picture: "mo_a01_0.bmp".into(), text: "mo_CL01_0.txt".into(), audio: "mo_hrc.wav".into() });
        assert_eq!(b.briefs[2].name, "John Clark");
        assert_eq!((b.recon.len(), b.weather.len(), b.forecast.len()), (1, 3, 1));
        assert_eq!(b.forecast[0], "forecast_daycloudy.bmp");
    }

    #[test]
    fn a_string_array_keeps_ten_names() {
        let mut t = String::from("A\nB\nC\nD\n12\n");
        for k in 0..12 {
            t += &format!("\"p{k}.bmp\"\n");
        }
        t += "\"o.hrc\"\n0\n0\n0\n0\n";
        assert_eq!(parse_brf(&t).unwrap().pictures.len(), MOST);
    }

    #[test]
    fn an_int_has_four_categories_and_the_common_ones_follow_the_missions_own() {
        let own = "0\n1\nINTEL_CL01_O1 \"cl01_o1.txt\" \"cl01_o1.bmp\"\n0\n1\nINTEL_CL01_M1 \"cl01_m1.txt\"\t\"cl01_m1.bmp\"\n";
        let common = "1\nINTEL_COMMON_P1 \"common_p1.txt\" \"common_p1.bmp\"\n1\nINTEL_COMMON_O1 \"common_o1.txt\" \"common_o1.bmp\"\n0\n0\n";
        let i = Intel::from_texts(Some(own), Some(common));
        let heads = |c: usize| i.cats[c].iter().map(|e| e.header.as_str()).collect::<Vec<_>>();
        assert_eq!(heads(0), ["INTEL_COMMON_P1"]);
        assert_eq!(heads(1), ["INTEL_CL01_O1", "INTEL_COMMON_O1"]);
        assert!(i.cats[2].is_empty());
        assert_eq!(heads(3), ["INTEL_CL01_M1"]);
        // The first file's counts say which rows are the mission's own
        assert_eq!(i.new, [0, 1, 0, 1]);
        assert_eq!(i.cats[1][0].text, "cl01_o1.txt");
        assert_eq!(i.cats[1][0].bitmap, "cl01_o1.bmp");
    }

    #[test]
    fn the_earlier_missions_intel_comes_between_the_missions_own_and_the_common() {
        let own = "1\nINTEL_OWN \"own.txt\" \"own.bmp\"\n0\n0\n0\n";
        let e2 = "1\nINTEL_E2 \"e2.txt\" \"e2.bmp\"\n0\n0\n1\nINTEL_E2_M \"m.txt\" \"m.bmp\"\n";
        let e1 = "1\nINTEL_E1 \"e1.txt\" \"e1.bmp\"\n0\n0\n0\n";
        let common = "1\nINTEL_COMMON \"c.txt\" \"c.bmp\"\n0\n0\n0\n";
        let i = Intel::from_chain(Some(own), &[e2, e1], Some(common));
        let heads = |c: usize| i.cats[c].iter().map(|e| e.header.as_str()).collect::<Vec<_>>();
        assert_eq!(heads(0), ["INTEL_OWN", "INTEL_E2", "INTEL_E1", "INTEL_COMMON"]);
        assert_eq!(heads(3), ["INTEL_E2_M"]);
        assert_eq!(i.new, [1, 0, 0, 0]);
        // With no earlier files it is the in-game page's own list
        assert_eq!(Intel::from_chain(Some(own), &[], Some(common)), Intel::from_texts(Some(own), Some(common)));
    }

    #[test]
    fn a_picture_is_named_without_its_extension_or_folder() {
        assert_eq!(stem("cl01_o1.bmp"), "cl01_o1");
        assert_eq!(stem("shell\\briefing\\x.BMP"), "x");
        assert_eq!(stem("plain"), "plain");
    }

    #[test]
    fn a_box_scrolls_by_whole_rows_to_the_last_that_fits() {
        let h = [10.0; 8];
        assert_eq!(fit(&h, 0, 35.0), 3);
        assert_eq!(most_top(&h, 35.0), 5);
        assert_eq!(most_top(&h, 80.0), 0);
        assert_eq!(most_top(&[], 80.0), 0);
        // A row stands at its number from the top times its own height, so a taller first row takes no room
        // from those under it
        assert_eq!(fit(&[20.0, 10.0, 10.0, 10.0], 0, 35.0), 3);
    }
}
