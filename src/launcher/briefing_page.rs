//! The launcher's BRIEFING tab: the mission's briefs (BRIEFING) and its intel (INTEL), with the mission photos, the
//! globe, weather and forecast, the heading, the brief's or entry's text and OBJECTIVES, in `briefing_layout`'s
//! places; the flow's header (PLAY) above it and the roster strip under it.
//!
//! The pure parts first (what the page keeps, its keys, its picture cycles), then the page on the launcher.

use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::super::bitmap_text::Typeface;
use super::super::briefing::{self, Briefing, Cycle, Selection, HELP_FILES};
use super::super::briefing_layout::{self as bl, SubPage};
use super::super::draw::{Cx, Ink};
use super::super::flow::{self, Screen};
use super::super::focus::{Action, Dir};
use super::super::input;
use super::super::ops_gear::{self, Out, Page};
use super::super::ops_layout as lay;
use super::super::prompts::{self, Glyphs};
use super::super::tokens::{ACCENT, BG, BODY, DIM, HOVER, LINE, PANEL, RADIUS, SELECTED, TEXT};
use super::super::voice_player::{Player, Sink};
use super::super::widgets::{self, HelpOverlay, WellPicture};
use crate::datapath::DataPath;
use crate::mission::Difficulty;
use crate::shell::brief_pages::{stem, Pic, CATEGORIES, FADE, TICK};

/// INTEL's categories
const CATS: usize = CATEGORIES.len();

/// Which list the pad's and the keys' Up and Down move in: the left list (the briefs on BRIEFING, the categories on
/// INTEL) or INTEL's entries
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    List,
    Entries,
}

/// What the frame asks of the voice: the brief picked (its voice from the start), X, or the voice stopped
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Select,
    Toggle,
    Stop,
}

/// The page's own state, kept while the launcher runs
#[derive(Default)]
pub struct State {
    pub sub: Option<SubPage>,
    pub sel: Selection,
    pub zone: Zone,
    /// INTEL: the first entry the entry rows show
    pub first: usize,
    /// The globe, weather and forecast steps (slots 1 to 3) and the mission photos' (slot 0), each on its own tick
    pub strip: Cycle,
    pub photos: Cycle,
    /// INTEL's entry picture: the one shown and the one it fades in over
    pub entry_pic: Pic,
    /// How far the text is scrolled, in points
    pub scroll: f32,
    pub help: Option<HelpOverlay>,
    /// The advisor's voice, and what this frame asked of it
    pub voice: Player<Box<dyn Sink>>,
    pub cue: Option<Cue>,
    /// The mission and difficulty the briefing shown is for
    pub loaded: Option<(String, Difficulty)>,
    /// The pictures read, by bitmap name (None: not there), and the intel texts read, by file
    pub wells: HashMap<String, Option<Rc<WellPicture>>>,
    pub texts: HashMap<String, String>,
    /// Where the last frame drew the chips, the left list's rows, the entry rows, the filmstrip's frames and NEXT
    pub chips: Vec<Rect>,
    pub rows: Vec<Rect>,
    pub entries: Vec<Rect>,
    pub film: Vec<Rect>,
    pub next: Option<Rect>,
    /// The voice control on the title line, when drawn
    pub voice_rect: Option<Rect>,
    /// The action row's help item, when drawn
    pub help_rect: Option<Rect>,
    /// Whether the last frame drew the photo well's caption
    pub caption_shown: bool,
    /// The wheel over INTEL's entries not yet a whole row
    pub entry_wheel: f32,
}

impl State {
    pub fn sub(&self) -> SubPage {
        self.sub.unwrap_or(SubPage::Briefing)
    }

    /// The briefing shown is another one (`same_mission`: only the difficulty changed): the first show comes again, the
    /// category is kept only for the same mission, the pictures start their cycles again
    pub fn reload(&mut self, key: (String, Difficulty)) {
        let same = self.loaded.as_ref().is_some_and(|(m, _)| *m == key.0);
        self.sel.reload(same);
        if !same {
            self.sub = None;
        }
        self.loaded = Some(key);
        self.voice.leave();
        self.cue = None;
        self.zone = Zone::List;
        self.first = 0;
        self.strip = Cycle::default();
        self.photos = Cycle::default();
        self.entry_pic = Pic::default();
        self.scroll = 0.0;
        self.help = None;
        self.wells.clear();
        self.texts.clear();
    }

    /// The game's files changed under the page: its pictures and texts are read again
    pub fn forget_files(&mut self) {
        self.wells.clear();
        self.texts.clear();
        self.help = None;
    }

    /// A new planning session (the flow entered anew): BRIEFING first, its first show again, INTEL from PEOPLE
    pub fn new_session(&mut self) {
        self.sel = Selection::default();
        self.sub = None;
        self.zone = Zone::List;
        self.first = 0;
        self.scroll = 0.0;
        self.help = None;
        self.voice.leave();
        self.cue = None;
    }

    /// The frame's press `a` on the page (`window` entry rows shown on INTEL, `now` in seconds): what it asks of the
    /// launcher. Help (F1, L3) and the scroll are the launcher's, which has the files and the text's size
    pub fn act(&mut self, b: &Briefing, a: Action, window: usize, now: f32) -> Out {
        match a {
            Action::LT => self.set_sub(b, SubPage::Briefing, now),
            Action::RT => self.set_sub(b, SubPage::Intel, now),
            Action::LB | Action::RB => {
                let to = Page::Briefing.step_live(if a == Action::LB { -1 } else { 1 });
                if to != Page::Briefing {
                    return Out::Tab(to);
                }
            }
            Action::Confirm => return Out::Tab(Page::Operators),
            Action::Start => return Out::Play,
            Action::Back => return Out::Back,
            Action::Watch => return Out::Watch,
            Action::X if self.sub() == SubPage::Briefing => self.cue = Some(Cue::Toggle),
            Action::Options => return Out::Options,
            Action::Move(d) => self.moved(b, d, window, now),
            _ => {}
        }
        Out::Stay
    }

    /// LT / RT, Z / C, a chip: the sub-page `s`. INTEL keeps its category, even one with no entries (greyed, empty)
    pub fn set_sub(&mut self, b: &Briefing, s: SubPage, now: f32) {
        if self.sub() == s {
            return;
        }
        self.sub = Some(s);
        // No voice on INTEL
        if s == SubPage::Intel {
            self.cue = Some(Cue::Stop);
        }
        self.zone = Zone::List;
        self.scroll = 0.0;
        self.entry_shown(b, now);
    }

    fn moved(&mut self, b: &Briefing, d: Dir, window: usize, now: f32) {
        match (self.sub(), self.zone, d) {
            (SubPage::Briefing, _, Dir::Up) => self.pick_brief(b, self.sel.brief.saturating_sub(1), false),
            (SubPage::Briefing, _, Dir::Down) => self.pick_brief(b, self.sel.brief + 1, false),
            (SubPage::Briefing, _, Dir::Left | Dir::Right) => {
                let n = b.pictures.len();
                if n > 0 {
                    let at = self.photos.idx[0] % n;
                    let k = if d == Dir::Left { (at + n - 1) % n } else { (at + 1) % n };
                    self.pick_photo(b, k, now);
                }
            }
            // The categories: Up and Down pass those with no entries
            (SubPage::Intel, Zone::List, Dir::Up | Dir::Down) => {
                let at = self.sel.category;
                let next = if d == Dir::Up { (0..at).rev().find(|c| cat_len(b, *c) > 0) } else { (at + 1..CATS).find(|c| cat_len(b, *c) > 0) };
                if let Some(c) = next {
                    self.pick_category(b, c, now);
                }
            }
            (SubPage::Intel, Zone::List, Dir::Right) => {
                if cat_len(b, self.sel.category) > 0 {
                    self.zone = Zone::Entries;
                }
            }
            (SubPage::Intel, Zone::Entries, Dir::Left) => self.zone = Zone::List,
            (SubPage::Intel, Zone::Entries, Dir::Up) => self.pick_entry(b, self.sel.entry.saturating_sub(1), window, now),
            (SubPage::Intel, Zone::Entries, Dir::Down) => self.pick_entry(b, self.sel.entry + 1, window, now),
            _ => {}
        }
    }

    /// Brief `k` (kept inside the list) shown; its voice starts when it is another brief, or always (`again`: a click,
    /// which picks the brief shown again)
    pub fn pick_brief(&mut self, b: &Briefing, k: usize, again: bool) {
        let k = k.min(b.briefs.len().saturating_sub(1));
        if k != self.sel.brief {
            self.scroll = 0.0;
        }
        if k != self.sel.brief || again {
            self.cue = Some(Cue::Select);
        }
        self.sel.brief = k;
        self.zone = Zone::List;
    }

    /// Category `c` chosen (one with no entries cannot be): its first entry shown
    pub fn pick_category(&mut self, b: &Briefing, c: usize, now: f32) {
        if self.sel.choose_category(b, c) {
            self.zone = Zone::List;
            self.first = 0;
            self.scroll = 0.0;
            self.entry_shown(b, now);
        }
    }

    /// Entry `k` of the category (kept inside it) shown, the rows following it
    pub fn pick_entry(&mut self, b: &Briefing, k: usize, window: usize, now: f32) {
        let n = cat_len(b, self.sel.category);
        if n == 0 {
            return;
        }
        let k = k.min(n - 1);
        if k != self.sel.entry {
            self.scroll = 0.0;
        }
        self.sel.entry = k;
        self.zone = Zone::Entries;
        self.first = follow(self.first, k, window);
        self.entry_shown(b, now);
    }

    /// INTEL's picture is the entry's: a new one fades in over the one before from `now`
    fn entry_shown(&mut self, b: &Briefing, now: f32) {
        if self.sub() != SubPage::Intel {
            return;
        }
        let name = b.intel.cats.get(self.sel.category).and_then(|c| c.get(self.sel.entry)).map(|e| stem(&e.bitmap)).filter(|s| !s.is_empty());
        if self.entry_pic.cur != name {
            self.entry_pic.prev = self.entry_pic.cur.take();
            self.entry_pic.cur = name;
            self.entry_pic.since = now;
        }
    }

    /// The pictures step when due (`now` in seconds): the photos on their tick, the globe, weather and forecast on theirs
    pub fn tick(&mut self, b: &Briefing, now: f32) {
        self.photos.tick(now, [b.pictures.len(), 0, 0, 0]);
        show(&mut self.photos, 0, &b.pictures);
        self.strip.tick(now, [0, b.recon.len(), b.weather.len(), b.forecast.len()]);
        for (slot, list) in [(1, &b.recon), (2, &b.weather), (3, &b.forecast)] {
            show(&mut self.strip, slot, list);
        }
        self.entry_shown(b, now);
    }

    /// Mission photo `k` shown (a filmstrip click or the pad's pick): its tick starts again from `now`
    pub fn pick_photo(&mut self, b: &Briefing, k: usize, now: f32) {
        if k >= b.pictures.len() {
            return;
        }
        self.photos.idx[0] = k;
        self.photos.pics[0].since = now;
        self.photos.next = now + TICK;
        show(&mut self.photos, 0, &b.pictures);
    }
}

/// The picture of `slot` is its list's at the slot's place: one that changed fades in over the one before
fn show(c: &mut Cycle, slot: usize, list: &[String]) {
    let name = list.get(c.idx[slot]).cloned();
    let pic = &mut c.pics[slot];
    if pic.cur != name {
        pic.prev = pic.cur.take();
        pic.cur = name;
    }
}

/// How many entries category `c` has
fn cat_len(b: &Briefing, c: usize) -> usize {
    b.intel.cats.get(c).map_or(0, Vec::len)
}

/// How far a picture shown since `since` has faded in at `now` (1: whole)
fn faded(since: f32, now: f32) -> f32 {
    ((now - since) / FADE).clamp(0.0, 1.0)
}

/// OBJECTIVES' rows: each objective wrapped by `wrap`, at most `most` rows, the last one shown cut with an ellipsis when
/// there are more
pub fn objective_rows(objectives: &[String], most: usize, mut wrap: impl FnMut(&str) -> Vec<String>) -> Vec<String> {
    let all: Vec<String> = objectives.iter().flat_map(|o| {
        let w = wrap(o);
        if w.is_empty() { vec![String::new()] } else { w }
    }).collect();
    let mut rows: Vec<String> = all.iter().take(most).cloned().collect();
    if all.len() > most {
        if let Some(last) = rows.last_mut() {
            last.push('\u{2026}');
        }
    }
    rows
}

/// The first entry the rows show so that entry `at` is among the `window` shown, moving the window as little as
/// possible from `first`
pub fn follow(first: usize, at: usize, window: usize) -> usize {
    if window == 0 || at < first {
        at
    } else if at >= first + window {
        at + 1 - window
    } else {
        first
    }
}

// The page's sizes, at u = 1: the words in the game's font (the heading and the title, a row's name, the role and the
// count, the NEW tag), the body sizes (the text, OBJECTIVES' rows, the place line), the text's line, a row's inset,
// the chosen row's foot, the brief row's portrait, OBJECTIVES' header place
const BIG_TEXT: u32 = 22;
const NAME_TEXT: u32 = 16;
const SMALL_TEXT: u32 = 12;
const TAG_TEXT: u32 = 10;
const BODY_TEXT: f32 = 17.0;
const LIST_TEXT: f32 = 16.0;
const CAPTION_TEXT: f32 = 14.0;
const TEXT_LINE: f32 = 29.0;
const PAD: f32 = 8.0;
const NAME_GAP: f32 = 16.0;
const FOOT: f32 = 4.0;
const PORTRAIT: [f32; 2] = [64.0, 65.0];
const OBJ_HEAD_Y: f32 = 20.0;
const OBJ_HEAD_H: f32 = 30.0;
const OBJ_ROWS_Y: f32 = 50.0;
/// The caption's shade over the photo
const CAPTION_SHADE: u8 = 170;
/// The page's own words (the game's string table has none for these)
const SUB_WORD: &str = "Briefing / intel";
const SCROLL_WORD: &str = "Scroll";
const HELP_WORD: &str = "Help";
const NEXT_WORD: &str = "NEXT: OPERATORS";
const NEW_WORD: &str = "NEW";
const VOICE_PLAYING: &str = "VOICE PLAYING";
const STOP_VOICE: &str = "Stop voice";
const PLAY_VOICE: &str = "Play voice";
/// The game's words and colours the page uses
const TITLES: [&str; 2] = ["PMBW_TITLE", "PMIW_TITLE"];
const OBJECTIVES_KEYS: [&str; 2] = ["PMBW_OBJECTIVES", "PMIW_OBJECTIVES"];
const ADVISOR_COLOUR: &str = "RSC_PMI_ADVISOR_TITLE";
const OBJECTIVES_COLOUR: &str = "RSC_PMB_OBJECTIVES_TEXT_HIGHLIGHTED";
const NEW_COLOUR: &str = "RSC_PMI_CATEGORIES_TEXT_NEW";

impl super::Launcher {
    /// The data path the briefing shown reads its files from: the campaign pack's in a campaign mission's flow
    fn briefing_dp(&mut self) -> DataPath {
        match self.campaign_session.as_ref().map(|s| s.pack.clone()) {
            Some(pack) => self.campaign_dp(&pack),
            None => self.dp.clone(),
        }
    }

    /// The briefing the tab shows, read once for its mission and difficulty: a campaign mission's own (with the intel
    /// of the campaign's earlier missions), else the picked mission's
    fn briefing_now(&mut self) -> Option<Briefing> {
        let (key, b) = match self.campaign_session.clone() {
            Some(s) => {
                let key = (format!("{}/{}", s.pack, s.mission), s.level());
                if self.briefing.as_ref().map(|(k, _)| k) != Some(&key) {
                    let brf = self.campaign_packs.iter().flat_map(|(_, cs)| cs).filter(|c| c.pack == s.pack && c.folder.eq_ignore_ascii_case(&s.folder))
                        .find_map(|c| c.missions.iter().find(|m| m.file.eq_ignore_ascii_case(&s.mission)).map(|m| m.brf.clone()));
                    let stem_of = |n: &str| std::path::Path::new(n).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    let brf = brf.map(|b| stem_of(&b)).unwrap_or_else(|| s.stem());
                    let earlier = crate::gamedata::campaign_list(&self.root, &s.pack)
                        .and_then(|p| std::fs::read(p).ok())
                        .map(|t| super::super::campaign::earlier_intel(&String::from_utf8_lossy(&t), &s.mission))
                        .unwrap_or_default();
                    let dp = self.campaign_dp(&s.pack);
                    let b = briefing::load(&dp, &self.strings, &brf, s.level(), &earlier);
                    self.briefing = Some((key.clone(), b));
                }
                (key, self.briefing.as_ref().and_then(|(_, b)| b.clone()))
            }
            None => {
                let id = self.picked.clone()?;
                let mut b = self.briefing_of(&id);
                // A course's name is shown whole
                if let (Some(b), super::super::catalog::Mode::Training) = (b.as_mut(), self.mode) {
                    b.op_name = b.keys_text[0].clone();
                }
                ((id, self.difficulty), b)
            }
        };
        if self.bpage.loaded.as_ref() != Some(&key) {
            self.bpage.reload(key);
        }
        b
    }

    /// A picture of the briefing as a well, read once (None: not there)
    fn briefing_well(&mut self, name: &str) -> Option<Rc<WellPicture>> {
        if name.is_empty() {
            return None;
        }
        if !self.bpage.wells.contains_key(name) {
            let dp = self.briefing_dp();
            let w = briefing::picture_rgba(&dp, name).map(|(w, h, px)| Rc::new(WellPicture::new(name, egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px))));
            self.bpage.wells.insert(name.to_string(), w);
        }
        self.bpage.wells.get(name).cloned().flatten()
    }

    /// An intel entry's text, read once
    fn intel_entry_text(&mut self, file: &str) -> String {
        if !self.bpage.texts.contains_key(file) {
            let dp = self.briefing_dp();
            self.bpage.texts.insert(file.to_string(), briefing::intel_text(&dp, file));
        }
        self.bpage.texts.get(file).cloned().unwrap_or_default()
    }

    /// The BRIEFING tab: its keys, pad and mouse, then where they lead
    pub(super) fn briefing_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let now = ctx.input(|i| i.time) as f32;
        let mut acts = pad;
        if !ops_gear::typing(ctx) {
            acts.extend(ctx.input(|i| input::key_actions(&i.events)));
        }
        // A headless picture of INTEL
        let proof_intel = self.state_proof.as_deref() == Some("intel");
        if proof_intel {
            self.state_proof = None;
        }
        let b = self.briefing_now().unwrap_or_default();
        if proof_intel {
            self.bpage.set_sub(&b, SubPage::Intel, now);
            // The picture shows a category with entries
            if let Some(c) = (0..CATS).find(|c| cat_len(&b, *c) > 0).filter(|_| cat_len(&b, self.bpage.sel.category) == 0) {
                self.bpage.pick_category(&b, c, now);
            }
        }
        // The first show plays the brief it picks
        if !self.bpage.sel.seen && self.bpage.sub() == SubPage::Briefing {
            self.bpage.sel.first_show(&b);
            self.bpage.cue = Some(Cue::Select);
        }
        let size = ctx.content_rect().size();
        let size = [size.x, size.y];
        let window = bl::layout(size, SubPage::Intel, 0, CATS, usize::MAX >> 1, 0, 0.0, 0).entries.len();

        // The help over the page has the frame's presses while it is up; the page takes the rest
        let mut out = Out::Stay;
        let mut help_acts = Vec::new();
        let mut scroll_acts = Vec::new();
        if self.bpage.help.is_none() {
            (acts, out) = self.gear().watch_acts(ctx, acts);
        }
        for a in acts {
            if self.bpage.help.is_some() {
                help_acts.push(a);
                continue;
            }
            match a {
                Action::Scroll(_) => scroll_acts.push(a),
                Action::Help | Action::L3 => self.open_briefing_help(),
                a => {
                    // Up with nothing above it on the page goes to the header's Watch toggle
                    let at = |p: &State| (p.sel.brief, p.sel.category, p.sel.entry, p.zone);
                    let was = at(&self.bpage);
                    let o = self.bpage.act(&b, a, window, now);
                    if a == Action::Move(Dir::Up) && at(&self.bpage) == was {
                        self.gear().watch_ring = true;
                    }
                    if o != Out::Stay {
                        out = o;
                    }
                }
            }
        }
        self.bpage.tick(&b, now);

        self.flow_prep();
        self.plan_ask_wait();
        self.plan_ask_proof();
        // The strip's note line is the help line of the brief or category picked (a notice of the launcher's first)
        let help_line = b.help_line(usize::from(self.bpage.sub() == SubPage::Intel), &self.bpage.sel);
        if let Some(og) = self.opsgear.as_mut().filter(|og| og.header.last.is_none() && !help_line.is_empty()) {
            og.header.last = Some(help_line);
        }
        let addons = crate::portable::addons_of(&self.rr);
        let set = self.prompt_set();
        let face = self.face.take().unwrap_or_else(|| Typeface::new(self.dp.clone()));
        let mut glyphs = self.glyphs.take().unwrap_or_else(|| Glyphs::new(&addons));
        let drawn = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG))
            .show_inside(root, |ui| {
                let rect = ui.max_rect();
                let cx = Cx { ctx: ctx.clone(), p: ui.painter().clone(), u: lay::unit(size), origin: rect.min.to_vec2() };
                let ink = Ink { cx: &cx, face: &face };
                self.briefing_draw(ui, &ink, &mut glyphs, set, size, &b, scroll_acts, &help_acts, now)
            })
            .inner;
        self.face = Some(face);
        self.glyphs = Some(glyphs);
        if out == Out::Stay {
            out = drawn;
        }
        // The voice: what the frame asked, then whether it has ended; leaving the page stops it
        let audio = b.briefs.get(self.bpage.sel.brief).and_then(|v| v.audio.clone());
        match self.bpage.cue.take() {
            Some(Cue::Select) => self.bpage.voice.select(audio.as_deref()),
            Some(Cue::Toggle) => self.bpage.voice.toggle(audio.as_deref()),
            Some(Cue::Stop) => self.bpage.voice.leave(),
            None => {}
        }
        self.bpage.voice.poll();
        // A step on may stop for "Start from a plan?": the page stays, its voice plays on
        if matches!(out, Out::Tab(p) if self.ask_plan(p)) {
            out = Out::Stay;
        }
        if out != Out::Stay || self.running.is_some() {
            self.bpage.voice.leave();
        }
        // The pictures change on time: wake for the next one and while one fades
        ctx.request_repaint_after(std::time::Duration::from_millis(super::mission_page::REPAINT_MS));
        match out {
            Out::Stay => {}
            // The MISSION tab of a campaign mission's flow is the CAMPAIGN page, left as Back leaves the flow
            Out::Tab(Page::Mission) if self.campaign_session.is_some() => {
                let b = flow::leave(self.screen, Screen::Campaign, self.dirty());
                self.apply(b);
            }
            Out::Tab(p) => self.go(Screen::Flow(p)),
            Out::Play => self.play_squad(ctx),
            Out::Home => self.leave_for(Screen::Home),
            Out::Back => self.go_back(),
            Out::Options => self.open_options(flow::FIRST_GROUP),
            Out::Watch => self.observe = !self.observe,
        }
    }

    /// F1 / L3: the sub-page's help file in the help window
    fn open_briefing_help(&mut self) {
        let k = usize::from(self.bpage.sub() == SubPage::Intel);
        let dp = self.briefing_dp();
        let mut h = HelpOverlay::open(&dp, HELP_FILES[k]);
        h.title = self.word(TITLES[k]);
        self.bpage.help = Some(h);
    }

    #[allow(clippy::too_many_arguments)]
    fn briefing_draw(&mut self, ui: &mut egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, size: [f32; 2], b: &Briefing, mut scroll_acts: Vec<Action>, help_acts: &[Action], now: f32) -> Out {
        let cx = ink.cx;
        let u = cx.u;
        let mut out = Out::Stay;
        let sub = self.bpage.sub();
        let page = usize::from(sub == SubPage::Intel);
        let modal = self.bpage.help.is_some();

        // ---- the header
        let header_out = self.opsgear.as_ref().expect("made by flow_prep").draw_header(ui, ink, g, set, Page::Briefing);
        if header_out != Out::Stay && !modal {
            out = header_out;
        }

        // ---- the text, wrapped to its measure, then the layout that knows its height
        let cat = self.bpage.sel.category;
        let entry = b.intel.cats.get(cat).and_then(|c| c.get(self.bpage.sel.entry)).cloned();
        let text = match sub {
            SubPage::Briefing => b.briefs.get(self.bpage.sel.brief).map(|v| v.text.clone()).unwrap_or_default(),
            SubPage::Intel => entry.as_ref().map(|e| self.intel_entry_text(&e.text)).unwrap_or_default(),
        };
        let entries_n = cat_len(b, cat);
        let probe = bl::layout(size, sub, b.briefs.len(), CATS, entries_n, b.pictures.len(), 0.0, b.objectives.len());
        let obj_w = probe.objectives.w;
        let obj_wrap = |t: &str| ink.body_galley(LIST_TEXT, t, TEXT, obj_w).rows.iter().map(|r| r.row.text()).collect::<Vec<_>>();
        let all_objectives = objective_rows(&b.objectives, usize::MAX, obj_wrap);
        let measure = probe.text.w;
        let rows = briefing::rows_to_limit(&text, |line| {
            let gl = ink.body_galley(BODY_TEXT, line, BODY, measure);
            gl.rows.iter().map(|r| r.row.text()).collect()
        });
        let line = TEXT_LINE * u;
        let text_h = rows.len() as f32 * line;
        let l = bl::layout(size, sub, b.briefs.len(), CATS, entries_n, b.pictures.len(), text_h, all_objectives.len());
        let objectives = objective_rows(&b.objectives, l.objective_rows, obj_wrap);

        // ---- the action row: the sub-page switch and the scroll, NEXT: OPERATORS
        let secondaries = [(Action::Help, HELP_WORD), (Action::LT, SUB_WORD), (Action::Scroll(1.0), SCROLL_WORD)];
        let primary = Some((Action::Confirm, NEXT_WORD, true));
        let row = cx.rect(&l.action);
        let items = widgets::row_items(ink, g, set, row, None, &secondaries, primary);
        self.bpage.next = items.last().map(|it| it.rect);
        self.bpage.help_rect = items.iter().find(|it| it.act == Action::Help).map(|it| it.rect);
        let used = ui.add_enabled_ui(!modal, |ui| widgets::action_row(ink, g, set, ui, egui::Id::new("briefing-actions"), row, None, &secondaries, primary, &[], &mut None)).inner;
        match used {
            Some(Action::LT) => {
                let other = if sub == SubPage::Briefing { SubPage::Intel } else { SubPage::Briefing };
                self.bpage.set_sub(b, other, now);
            }
            Some(Action::Scroll(v)) => scroll_acts.push(Action::Scroll(v)),
            Some(Action::Help) => self.open_briefing_help(),
            Some(Action::Confirm) => out = Out::Tab(Page::Operators),
            _ => {}
        }
        // A click on the action row changed the sub-page: the rest of this frame draws what it was
        let enabled = !modal;

        // ---- the left column: the chips, then the briefs or the categories and entries
        self.bpage.chips.clear();
        for (k, r) in l.chips.iter().enumerate() {
            let r = cx.rect(r);
            self.bpage.chips.push(r);
            let resp = widgets::tab(ink, ui, egui::Id::new(("briefing-chip", k)), r, &self.word(TITLES[k]), None, k == page);
            if resp.clicked() && enabled {
                self.bpage.set_sub(b, if k == 0 { SubPage::Briefing } else { SubPage::Intel }, now);
            }
        }
        if let (Some(c0), Some(c1)) = (self.bpage.chips.first().copied(), self.bpage.chips.get(1).copied()) {
            let key_y = c0.center().y - prompts::KEYCAP_H * u / 2.0;
            let lt_w = prompts::width(ink, g, set, Action::LT, input::binding(Action::LT).label);
            let left = cx.rect(&lay::page_grid(size).left).left();
            prompts::draw(ink, g, set, Pos2::new(left + (c0.left() - left - lt_w) / 2.0, key_y), Action::LT, input::binding(Action::LT).label, false);
            let rt_w = prompts::width(ink, g, set, Action::RT, input::binding(Action::RT).label);
            let right = cx.rect(&lay::page_grid(size).left).right();
            prompts::draw(ink, g, set, Pos2::new(c1.right() + (right - c1.right() - rt_w) / 2.0, key_y), Action::RT, input::binding(Action::RT).label, false);
        }
        self.bpage.rows.clear();
        self.bpage.entries.clear();
        match sub {
            SubPage::Briefing => {
                for (k, (v, r)) in b.briefs.iter().zip(&l.rows).enumerate() {
                    let r = cx.rect(r);
                    self.bpage.rows.push(r);
                    let resp = ui.interact(r, egui::Id::new(("briefing-brief", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let on = k == self.bpage.sel.brief;
                    list_row(ink, r, on, resp.hovered(), on && self.ring_on_page());
                    let side = (PORTRAIT[1] * u).min(r.height() - 2.0 * PAD * u).max(0.0);
                    let pr = Rect::from_min_size(Pos2::new(r.left() + PAD * u, r.center().y - side / 2.0), egui::vec2(side * PORTRAIT[0] / PORTRAIT[1], side));
                    match self.briefing_well(&v.portrait) {
                        Some(w) => widgets::well(ink, &w, pr, None),
                        None => ink.fill(pr, Color32::BLACK),
                    }
                    let x = pr.right() + NAME_GAP * u;
                    let room = (r.right() - PAD * u - x).max(0.0);
                    let name = lay::fit(&v.label.to_uppercase(), room, |t| ink.text_w(NAME_TEXT, t));
                    match &v.role {
                        Some(role) => {
                            let nh = ink.face.height(&cx.ctx, NAME_TEXT, u);
                            let rh = ink.face.height(&cx.ctx, SMALL_TEXT, u);
                            let top = r.center().y - (nh + PAD * u + rh) / 2.0;
                            ink.say(NAME_TEXT, Pos2::new(x, top), Align::Min, &name, TEXT);
                            ink.say(SMALL_TEXT, Pos2::new(x, top + nh + PAD * u), Align::Min, &lay::fit(&role.to_uppercase(), room, |t| ink.text_w(SMALL_TEXT, t)), DIM);
                        }
                        None => ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(x, r.top()), r.max), Align::Min, 0.0, &name, TEXT),
                    }
                    if resp.clicked() && enabled {
                        self.bpage.pick_brief(b, k, true);
                    }
                }
            }
            SubPage::Intel => {
                for (k, r) in l.rows.iter().enumerate() {
                    let r = cx.rect(r);
                    self.bpage.rows.push(r);
                    let n = cat_len(b, k);
                    let on = k == cat && n > 0;
                    // A category with no entries is greyed: no pointer, no click
                    let resp = (n > 0).then(|| ui.interact(r, egui::Id::new(("briefing-cat", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand));
                    let hovered = resp.as_ref().is_some_and(|r| r.hovered());
                    let clicked = resp.is_some_and(|r| r.clicked()) && enabled;
                    list_row(ink, r, on, hovered, on && self.bpage.zone == Zone::List && self.ring_on_page());
                    let word = b.categories.get(k).cloned().unwrap_or_default();
                    ink.say_in(NAME_TEXT, r, Align::Min, NAME_GAP * u, &word.to_uppercase(), if n > 0 { TEXT } else { DIM });
                    ink.say_in(SMALL_TEXT, r, Align::Max, NAME_GAP * u, &n.to_string(), DIM);
                    if clicked {
                        self.bpage.pick_category(b, k, now);
                    }
                }
                let list = b.intel.cats.get(self.bpage.sel.category).cloned().unwrap_or_default();
                let new = b.intel.new.get(self.bpage.sel.category).copied().unwrap_or(0);
                let new_colour = self.gear().colour(NEW_COLOUR);
                let window = l.entries.len();
                // The wheel over the entry rows moves them a row at a time
                if let (Some(top), Some(foot)) = (l.entries.first(), l.entries.last()) {
                    let area = Rect::from_min_max(cx.rect(top).min, cx.rect(foot).max);
                    crate::launcher::mouse::scrolls(ui.ctx(), area, self.bpage.first > 0, self.bpage.first + window < list.len());
                    if ui.rect_contains_pointer(area) {
                        self.bpage.entry_wheel -= ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
                    }
                    let pitch = l.entries.get(1).map_or(top.h, |r| r.y - top.y).max(1.0);
                    let rows = (self.bpage.entry_wheel / pitch).trunc();
                    self.bpage.entry_wheel -= rows * pitch;
                    self.bpage.first = (self.bpage.first as f32 + rows).max(0.0) as usize;
                }
                self.bpage.first = self.bpage.first.min(list.len().saturating_sub(window));
                for (j, r) in l.entries.iter().enumerate() {
                    let k = self.bpage.first + j;
                    let Some(e) = list.get(k) else { break };
                    let r = cx.rect(r);
                    self.bpage.entries.push(r);
                    let resp = ui.interact(r, egui::Id::new(("briefing-entry", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    let on = k == self.bpage.sel.entry;
                    list_row(ink, r, on, resp.hovered(), on && self.bpage.zone == Zone::Entries && self.ring_on_page());
                    let side = r.height() - 2.0 * FOOT * u;
                    let tr = Rect::from_min_size(Pos2::new(r.left() + PAD * u, r.top() + FOOT * u), egui::vec2(side, side));
                    match self.briefing_well(&stem(&e.bitmap)) {
                        Some(w) => widgets::well(ink, &w, tr, None),
                        None => ink.fill(tr, Color32::BLACK),
                    }
                    let tag_w = if k < new { ink.text_w(TAG_TEXT, NEW_WORD) + 2.0 * FOOT * u } else { 0.0 };
                    let x = tr.right() + NAME_GAP * u;
                    let room = (r.right() - PAD * u - tag_w - PAD * u - x).max(0.0);
                    let name = lay::fit(&self.word(&e.header).to_uppercase(), room, |t| ink.text_w(NAME_TEXT, t));
                    ink.say_in(NAME_TEXT, Rect::from_min_max(Pos2::new(x, r.top()), r.max), Align::Min, 0.0, &name, if k < new { new_colour } else { TEXT });
                    if k < new {
                        let th = ink.face.height(&cx.ctx, TAG_TEXT, u) + FOOT * u;
                        let tag = Rect::from_min_size(Pos2::new(r.right() - PAD * u - tag_w, r.center().y - th / 2.0), egui::vec2(tag_w, th));
                        ink.round(tag, super::super::tokens::TAG_RADIUS, new_colour);
                        ink.say_in(TAG_TEXT, tag, Align::Center, 0.0, NEW_WORD, BG);
                    }
                    if resp.clicked() && enabled {
                        self.bpage.pick_entry(b, k, window, now);
                    }
                }
            }
        }

        // ---- the middle: the photo well (with its filmstrip and caption), the globe, weather and forecast
        let well = cx.rect(&l.well);
        let (cur, prev, since) = match sub {
            SubPage::Briefing => {
                let p = &self.bpage.photos.pics[0];
                (p.cur.clone(), p.prev.clone(), p.since)
            }
            SubPage::Intel => (self.bpage.entry_pic.cur.clone(), self.bpage.entry_pic.prev.clone(), self.bpage.entry_pic.since),
        };
        let shown = self.faded_well(ink, well, cur.as_deref(), prev.as_deref(), since, now);
        let count = match sub {
            SubPage::Briefing => b.pictures.len(),
            SubPage::Intel => usize::from(shown),
        };
        // The caption only over a picture: an empty well stays black with no words
        self.bpage.caption_shown = shown && count > 0;
        if shown && count > 0 {
            let at = if sub == SubPage::Briefing { self.bpage.photos.idx[0].min(count - 1) + 1 } else { 1 };
            let cap = cx.rect(&l.caption);
            cx.p.rect_filled(cap, 0.0, Color32::from_black_alpha(CAPTION_SHADE));
            let gl = ink.body_galley(CAPTION_TEXT, &format!("Picture {at} of {count}"), BODY, f32::INFINITY);
            let s = gl.size();
            cx.p.galley(cap.center() - s / 2.0, gl, BODY);
        }
        self.bpage.film.clear();
        if sub == SubPage::Briefing {
            for (k, f) in l.filmstrip.iter().enumerate() {
                let fr = cx.rect(f);
                self.bpage.film.push(fr);
                let resp = ui.interact(fr, egui::Id::new(("briefing-film", k)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                match b.pictures.get(k).and_then(|n| self.briefing_well(n)) {
                    Some(w) => widgets::well(ink, &w, fr, None),
                    None => ink.fill(fr, Color32::BLACK),
                }
                let lit = self.bpage.photos.idx[0] == k;
                cx.p.rect_stroke(fr, 0.0, Stroke::new(u.max(1.0), if lit { TEXT } else if resp.hovered() { HOVER } else { LINE }), StrokeKind::Inside);
                if resp.clicked() && enabled {
                    self.bpage.pick_photo(b, k, now);
                }
            }
        }
        for (slot, r) in l.strip.iter().enumerate() {
            let p = self.bpage.strip.pics[slot + 1].clone();
            self.faded_well(ink, cx.rect(r), p.cur.as_deref(), p.prev.as_deref(), p.since, now);
        }

        // ---- the right column: the heading, the place line, the rule, the title, the text, OBJECTIVES
        let heading = cx.rect(&l.heading);
        ink.say_in(BIG_TEXT, heading, Align::Min, 0.0, &lay::fit(&b.op_name.to_uppercase(), heading.width(), |t| ink.text_w(BIG_TEXT, t)), TEXT);
        let when = [&b.keys_text[2], &b.keys_text[3]].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        let place = [b.keys_text[1].clone(), when].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
        // The map and its game at the line's right end, DIM (briefing-1-advisors.png: "Mansion · Rainbow Six")
        let place_r = cx.rect(&l.place_line);
        let names = self.picked.as_deref().and_then(|p| self.mission(p)).map(|m| super::super::names::map_and_game(&super::super::names::level_name(&m.id, &m.title, &self.strings, None))).unwrap_or_default();
        let names_w = if names.is_empty() { 0.0 } else { ink.body_galley(LIST_TEXT, &names, DIM, f32::INFINITY).size().x };
        let names_w = if names_w < place_r.width() / 2.0 { names_w } else { 0.0 };
        if names_w > 0.0 {
            body_mid(ink, Rect::from_min_max(Pos2::new(place_r.right() - names_w, place_r.top()), place_r.max), LIST_TEXT, &names, DIM);
        }
        let place_room = Rect::from_min_max(place_r.min, Pos2::new(place_r.right() - names_w - if names_w > 0.0 { 24.0 * u } else { 0.0 }, place_r.bottom()));
        body_mid(ink, place_room, LIST_TEXT, &place, BODY);
        ink.fill(cx.rect(&l.rule), LINE);
        let title = cx.rect(&l.title);
        match sub {
            SubPage::Briefing => {
                if let Some(v) = b.briefs.get(self.bpage.sel.brief) {
                    let colour = self.gear().colour(ADVISOR_COLOUR);
                    ink.say_in(BIG_TEXT, title, Align::Min, 0.0, &lay::fit(&v.title.to_uppercase(), title.width(), |t| ink.text_w(BIG_TEXT, t)), colour);
                }
                self.draw_voice(ui, ink, g, set, cx.rect(&l.voice), b, enabled);
            }
            SubPage::Intel => {
                if let Some(e) = &entry {
                    let name = self.word(&e.header).to_uppercase();
                    ink.say_in(BIG_TEXT, title, Align::Min, 0.0, &lay::fit(&name, title.width(), |t| ink.text_w(BIG_TEXT, t)), TEXT);
                    let word = b.categories.get(cat).cloned().unwrap_or_default().to_uppercase();
                    ink.say_in(SMALL_TEXT, cx.rect(&l.voice), Align::Max, 0.0, &word, DIM);
                }
            }
        }
        let tr = cx.rect(&l.text);
        let mut top = self.bpage.scroll;
        if let Some(bar) = &l.scrollbar {
            let acts = if modal { Vec::new() } else { scroll_acts };
            widgets::scrollbar(ink, ui, egui::Id::new("briefing-text-bar"), tr, cx.rect(bar), tr.height(), text_h, &mut top, &acts);
        } else {
            top = 0.0;
        }
        self.bpage.scroll = top;
        let clip = cx.p.with_clip_rect(tr);
        let font = ink.body_font(BODY_TEXT);
        for (k, t) in rows.iter().enumerate() {
            let y = tr.top() + k as f32 * line - top;
            if y + line < tr.top() || y > tr.bottom() {
                continue;
            }
            let gl = cx.p.layout_no_wrap(t.clone(), font.clone(), BODY);
            let h = gl.size().y;
            clip.galley(Pos2::new(tr.left(), y + (line - h) / 2.0), gl, BODY);
        }
        let obj = cx.rect(&l.objectives);
        cx.p.hline(obj.x_range(), obj.top(), Stroke::new(u.max(1.0), LINE));
        let head = Rect::from_min_size(Pos2::new(obj.left(), obj.top() + OBJ_HEAD_Y * u), egui::vec2(obj.width(), OBJ_HEAD_H * u));
        let colour = self.gear().colour(OBJECTIVES_COLOUR);
        ink.say_in(NAME_TEXT, head, Align::Min, 0.0, &self.word(OBJECTIVES_KEYS[page]), colour);
        for (k, o) in objectives.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(obj.left(), obj.top() + (OBJ_ROWS_Y + k as f32 * TEXT_LINE) * u), egui::vec2(obj.width(), TEXT_LINE * u));
            body_mid(ink, r, LIST_TEXT, o, TEXT);
        }

        // ---- the roster strip
        let _ = self.opsgear.as_mut().expect("made by flow_prep").draw_strip(ui, cx, size, Page::Briefing);

        // ---- over the page: the help
        if let Some(mut h) = self.bpage.help.take() {
            if h.show(ink, g, set, ui, help_acts) {
                self.bpage.help = Some(h);
            }
        }
        out
    }

    /// The voice control at the title line's right end, for a brief with a voice: VOICE PLAYING and X Stop voice while
    /// it plays, X Play voice when stopped; a click is X
    #[allow(clippy::too_many_arguments)]
    fn draw_voice(&mut self, ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, r: Rect, b: &Briefing, enabled: bool) {
        let u = ink.cx.u;
        self.bpage.voice_rect = None;
        if b.briefs.get(self.bpage.sel.brief).is_none_or(|v| v.audio.is_none()) || !self.bpage.voice.available() {
            return;
        }
        let playing = self.bpage.voice.playing();
        let label = if playing { STOP_VOICE } else { PLAY_VOICE };
        let key = input::binding(Action::X).label;
        let lw = ink.body_galley(LIST_TEXT, label, BODY, f32::INFINITY).size().x;
        let kw = prompts::width(ink, g, set, Action::X, key);
        let gap = if kw > 0.0 { PAD * u } else { 0.0 };
        let control = Rect::from_min_max(Pos2::new(r.right() - lw - gap - kw, r.top()), r.max);
        prompts::draw(ink, g, set, Pos2::new(control.left(), r.center().y - prompts::KEYCAP_H * u / 2.0), Action::X, key, false);
        body_mid(ink, Rect::from_min_max(Pos2::new(control.left() + kw + gap, r.top()), r.max), LIST_TEXT, label, BODY);
        if playing {
            let at = Rect::from_min_max(r.min, Pos2::new(control.left() - NAME_GAP * u, r.bottom()));
            ink.say_in(SMALL_TEXT, at, Align::Max, 0.0, VOICE_PLAYING, ACCENT);
        }
        let resp = ui.interact(control, egui::Id::new("briefing-voice"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.hovered() {
            ink.cx.p.rect_stroke(control, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Outside);
        }
        if resp.clicked() && enabled {
            self.bpage.cue = Some(Cue::Toggle);
        }
        self.bpage.voice_rect = Some(control);
    }

    /// A game picture in a black well, fading in over the one before (`prev`) since `since`; whether a picture shows
    fn faded_well(&mut self, ink: &Ink, r: Rect, cur: Option<&str>, prev: Option<&str>, since: f32, now: f32) -> bool {
        ink.fill(r, Color32::BLACK);
        let alpha = faded(since, now);
        if alpha < 1.0 {
            if let Some(w) = prev.and_then(|n| self.briefing_well(n)) {
                widgets::well_faded(ink, &w, r, None, 1.0);
            }
        }
        match cur.and_then(|n| self.briefing_well(n)) {
            Some(w) => {
                widgets::well_faded(ink, &w, r, None, alpha);
                true
            }
            None => false,
        }
    }
}

/// A row the player picks from: SELECTED with an ACCENT foot when chosen, PANEL else, an outline under the mouse, the
/// ring when it has the focus
fn list_row(ink: &Ink, r: Rect, on: bool, hovered: bool, ring: bool) {
    let u = ink.cx.u;
    ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
    if on {
        ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - FOOT * u), r.max), ACCENT);
    } else if hovered {
        ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
    }
    if ring {
        ink.ring(r);
    }
}

/// A line of body text in `r`, centred up and down, cut at its right edge
fn body_mid(ink: &Ink, r: Rect, size: f32, text: &str, colour: Color32) {
    let h = ink.body_galley(size, text, colour, f32::INFINITY).size().y;
    ink.body(Rect::from_min_max(Pos2::new(r.left(), r.center().y - h / 2.0), r.max), size, 1, text, colour);
}

#[cfg(test)]
mod tests {
    use super::super::super::briefing::BriefView;
    use super::super::super::flow::Screen;
    use super::super::Launcher;
    use super::*;
    use super::super::super::voice_player::fake::{Fake, Log};
    use crate::shell::brief_pages::{Entry, Intel, TICK};
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    fn entry(h: &str) -> Entry {
        Entry { header: h.into(), text: format!("{h}.txt"), bitmap: format!("{h}.bmp") }
    }

    /// A mission's shape: CONTROL, Ann Ward, MISSION ORDERS; three photos, one globe, two weather maps, one forecast;
    /// PEOPLE 2, ORGANIZATIONS 1, NEWSWIRE none, MISCELLANEOUS 1
    fn sample() -> Briefing {
        let brief = |l: &str| BriefView { label: l.into(), text: format!("{l} text"), ..Default::default() };
        Briefing {
            keys_text: ["M09 Paper Lantern".into(), "Port Vale".into(), "01.02.03".into(), "0900".into()],
            op_name: "Paper Lantern".into(),
            pictures: vec!["p0".into(), "p1".into(), "p2".into()],
            briefs: vec![brief("CONTROL"), brief("Ann Ward"), brief("MISSION ORDERS")],
            recon: vec!["g".into()],
            weather: vec!["w0".into(), "w1".into()],
            forecast: vec!["f".into()],
            objectives: vec!["Free the guests".into()],
            intel: Intel { cats: [vec![entry("P0"), entry("P1")], vec![entry("O0")], vec![], vec![entry("M0")]], new: [1, 0, 0, 0] },
            help: ["DISPLAY %s BRIEFING".into(), "DISPLAY %s INTEL".into()],
            categories: ["PEOPLE".into(), "ORGANIZATIONS".into(), "NEWSWIRE".into(), "MISCELLANEOUS".into()],
        }
    }

    fn launcher(dir: &Path) -> Launcher {
        let mut l = Launcher::new_in(dir.join("no-such-rr"), None, dir, Some(dir.join("scratch")));
        l.picked = Some("TST".into());
        l.briefing = Some((("TST".into(), l.difficulty), Some(sample())));
        l
    }

    fn step_with(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    fn step(l: &mut Launcher, ctx: &egui::Context, pad: Vec<Action>) {
        step_with(l, ctx, Vec::new(), pad);
    }

    fn key(k: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    fn tap(l: &mut Launcher, ctx: &egui::Context, k: egui::Key) {
        step_with(l, ctx, vec![key(k, true)], vec![]);
        step_with(l, ctx, vec![key(k, false)], vec![]);
    }

    fn click(l: &mut Launcher, ctx: &egui::Context, at: egui::Pos2) {
        let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        step_with(l, ctx, vec![egui::Event::PointerMoved(at)], vec![]);
        step_with(l, ctx, vec![b(true)], vec![]);
        step_with(l, ctx, vec![b(false)], vec![]);
    }

    #[test]
    fn the_briefing_shows_the_prompts_the_option_names() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = launcher(dir.path());
        l.options.prompts = "playstation";
        l.go(Screen::Flow(Page::Briefing));
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        let read = l.glyphs.as_ref().unwrap().sets_read();
        assert!(read.contains(&prompts::Set::PlayStation) && !read.contains(&prompts::Set::Keys), "{read:?}");
    }

    /// The launcher on the BRIEFING tab of the mission TST, drawn once
    fn on_briefing(dir: &Path, ctx: &egui::Context) -> Launcher {
        let mut l = launcher(dir);
        l.go(Screen::Flow(Page::Briefing));
        step(&mut l, ctx, vec![]);
        step(&mut l, ctx, vec![]);
        assert_eq!(l.screen, Screen::Flow(Page::Briefing));
        l
    }

    #[test]
    fn lt_rt_and_z_c_switch_sub_pages_and_lb_rb_switch_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx);
        assert_eq!(l.bpage.sub(), SubPage::Briefing, "BRIEFING first");
        step(&mut l, &ctx, vec![Action::RT]);
        assert_eq!(l.bpage.sub(), SubPage::Intel, "RT");
        step(&mut l, &ctx, vec![Action::LT]);
        assert_eq!(l.bpage.sub(), SubPage::Briefing, "LT");
        tap(&mut l, &ctx, egui::Key::C);
        assert_eq!(l.bpage.sub(), SubPage::Intel, "C");
        tap(&mut l, &ctx, egui::Key::Z);
        assert_eq!(l.bpage.sub(), SubPage::Briefing, "Z");
        let intel = l.bpage.chips[1].center();
        click(&mut l, &ctx, intel);
        assert_eq!(l.bpage.sub(), SubPage::Intel, "a click on the INTEL chip");
        let briefing = l.bpage.chips[0].center();
        click(&mut l, &ctx, briefing);
        assert_eq!(l.bpage.sub(), SubPage::Briefing, "a click on the BRIEFING chip");
        // LB / RB (Q / E) are the flow's tabs
        step(&mut l, &ctx, vec![Action::RB]);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "RB");
        let mut l = on_briefing(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::Q);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "Q");
        assert!(Page::Briefing.live(), "the tab is live: the shoulders stop on it");
        assert_eq!(Page::Mission.step_live(1), Page::Briefing);
    }

    #[test]
    fn selection_follows_focus_by_pad_keys_and_click() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx);
        assert!(l.bpage.sel.seen, "the first show is done");
        assert_eq!(l.bpage.sel.brief, 0, "CONTROL first");
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.brief, 1, "pad Down");
        tap(&mut l, &ctx, egui::Key::ArrowDown);
        assert_eq!(l.bpage.sel.brief, 2, "Down arrow");
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.brief, 2, "the last stays");
        step(&mut l, &ctx, vec![Action::Move(Dir::Up)]);
        assert_eq!(l.bpage.sel.brief, 1, "pad Up");
        let first = l.bpage.rows[0].center();
        click(&mut l, &ctx, first);
        assert_eq!(l.bpage.sel.brief, 0, "a click");
        // INTEL: the categories, Right to the entries, Left back
        step(&mut l, &ctx, vec![Action::RT]);
        assert_eq!((l.bpage.sel.category, l.bpage.zone), (0, Zone::List), "PEOPLE first");
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.category, 1);
        step(&mut l, &ctx, vec![Action::Move(Dir::Up), Action::Move(Dir::Right)]);
        assert_eq!((l.bpage.sel.category, l.bpage.zone, l.bpage.sel.entry), (0, Zone::Entries, 0));
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.entry, 1, "pad Down on the entries");
        tap(&mut l, &ctx, egui::Key::ArrowUp);
        assert_eq!(l.bpage.sel.entry, 0, "Up arrow");
        let second = l.bpage.entries[1].center();
        click(&mut l, &ctx, second);
        assert_eq!(l.bpage.sel.entry, 1, "a click on an entry");
        tap(&mut l, &ctx, egui::Key::ArrowLeft);
        assert_eq!(l.bpage.zone, Zone::List, "Left back to the categories");
        let misc = l.bpage.rows[3].center();
        click(&mut l, &ctx, misc);
        assert_eq!((l.bpage.sel.category, l.bpage.sel.entry), (3, 0), "a click on a category picks its first entry");
    }

    #[test]
    fn a_greyed_category_takes_no_focus_and_no_click() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::RT, Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.category, 1);
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.category, 3, "Down passes NEWSWIRE, which has none");
        step(&mut l, &ctx, vec![Action::Move(Dir::Up)]);
        assert_eq!(l.bpage.sel.category, 1, "Up passes it too");
        let newswire = l.bpage.rows[2].center();
        click(&mut l, &ctx, newswire);
        assert_eq!(l.bpage.sel.category, 1, "a click on it does nothing");
    }

    #[test]
    fn f1_and_l3_open_the_pages_help_file() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        for (f, t) in [("PMBriefingHelp1.txt", "brief help"), ("PMIntelHelp1.txt", "intel help")] {
            let p = dir.path().join("data/text/interface/english").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        let mut l = on_briefing(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::F1);
        assert_eq!(l.bpage.help.as_ref().map(|h| h.lines.clone()), Some(vec!["brief help".to_string()]), "F1 on BRIEFING");
        // The help has the keys while it is up
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.brief, 0, "the page under the help takes no press");
        step(&mut l, &ctx, vec![Action::Back]);
        assert!(l.bpage.help.is_none(), "B closes it");
        assert_eq!(l.screen, Screen::Flow(Page::Briefing), "and stays on the page");
        step(&mut l, &ctx, vec![Action::RT]);
        step(&mut l, &ctx, vec![Action::L3]);
        assert_eq!(l.bpage.help.as_ref().map(|h| h.lines.clone()), Some(vec!["intel help".to_string()]), "L3 on INTEL");
        tap(&mut l, &ctx, egui::Key::Escape);
        assert!(l.bpage.help.is_none(), "Esc closes it");
        assert_eq!(l.screen, Screen::Flow(Page::Briefing));
    }

    #[test]
    fn next_goes_to_operators_and_back_goes_to_mission() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::Confirm]);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "A");
        let mut l = on_briefing(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::Enter);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "Enter");
        let mut l = on_briefing(dir.path(), &ctx);
        let next = l.bpage.next.expect("NEXT drawn").center();
        click(&mut l, &ctx, next);
        assert_eq!(l.screen, Screen::Flow(Page::Operators), "a click on NEXT");
        let mut l = on_briefing(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::Back]);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "B");
        let mut l = on_briefing(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::Escape);
        assert_eq!(l.screen, Screen::Flow(Page::Mission), "Esc");
        // OPERATORS' Back comes here now the tab is live
        let mut l = on_briefing(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::Confirm]);
        l.go_back();
        assert_eq!(l.screen, Screen::Flow(Page::Briefing), "Back from OPERATORS");
    }

    #[test]
    fn the_cycle_steps_every_5_seconds() {
        let b = sample();
        let mut s = State::default();
        s.tick(&b, 0.0);
        // Each list starts at 1 and steps before use: of three photos the third first, of two weather maps the first
        assert_eq!((s.photos.idx[0], s.strip.idx[1], s.strip.idx[2], s.strip.idx[3]), (2, 0, 0, 0));
        s.tick(&b, TICK - 0.1);
        assert_eq!((s.photos.idx[0], s.strip.idx[2]), (2, 0), "nothing before the tick");
        s.tick(&b, TICK);
        assert_eq!((s.photos.idx[0], s.strip.idx[2]), (0, 1), "every 5 seconds");
        assert_eq!(s.photos.pics[0].cur.as_deref(), Some("p0"));
        assert_eq!(s.photos.pics[0].prev.as_deref(), Some("p2"), "it fades in over the one before");
        // A filmstrip pick at 7 s shows that photo and starts its tick again: the next photo at 12 s, the weather at 10 s
        s.pick_photo(&b, 1, 7.0);
        assert_eq!(s.photos.idx[0], 1);
        s.tick(&b, 2.0 * TICK);
        assert_eq!((s.photos.idx[0], s.strip.idx[2]), (1, 0));
        s.tick(&b, 7.0 + TICK);
        assert_eq!(s.photos.idx[0], 2);
        // No photos: nothing steps and nothing shows
        let mut s = State::default();
        let none = Briefing::default();
        s.tick(&none, 0.0);
        assert_eq!(s.photos.pics[0].cur, None);
    }

    #[test]
    fn the_entry_window_follows_focus() {
        assert_eq!(follow(0, 3, 6), 0, "inside: it stays");
        assert_eq!(follow(0, 6, 6), 1, "one past the foot: one down");
        assert_eq!(follow(4, 2, 6), 2, "above the top: up to it");
        assert_eq!(follow(5, 9, 0), 9, "no room: the entry itself");
    }

    #[test]
    fn the_briefing_is_read_again_for_another_difficulty() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        assert!(l.briefing_of("TST").is_some(), "held for its difficulty");
        l.difficulty = if l.difficulty == Difficulty::Hard { Difficulty::Easy } else { Difficulty::Hard };
        assert_eq!(l.briefing_of("TST"), None, "another difficulty reads the files again (none here)");
    }

    #[test]
    fn a_new_entry_fades_its_picture_in() {
        let b = sample();
        let mut s = State { sub: Some(SubPage::Intel), ..State::default() };
        s.tick(&b, 0.0);
        assert_eq!(s.entry_pic.cur.as_deref(), Some("P0"));
        s.zone = Zone::Entries;
        s.act(&b, Action::Move(Dir::Down), 6, 3.0);
        assert_eq!((s.entry_pic.cur.as_deref(), s.entry_pic.prev.as_deref(), s.entry_pic.since), (Some("P1"), Some("P0"), 3.0));
    }

    /// A launcher on BRIEFING whose briefs have voices (CONTROL's, Ann Ward's, none for MISSION ORDERS), played on a
    /// stand-in device
    fn voiced(dir: &Path, ctx: &egui::Context) -> (Launcher, Rc<RefCell<Log>>) {
        let mut l = launcher(dir);
        let mut b = sample();
        b.briefs[0].audio = Some(PathBuf::from("na.wav"));
        b.briefs[1].audio = Some(PathBuf::from("jc.wav"));
        l.briefing = Some((("TST".into(), l.difficulty), Some(b)));
        let log = Rc::new(RefCell::new(Log::default()));
        l.bpage.voice = Player::new(Box::new(Fake(log.clone())), Box::new(|| 1.0));
        l.go(Screen::Flow(Page::Briefing));
        step(&mut l, ctx, vec![]);
        step(&mut l, ctx, vec![]);
        (l, log)
    }

    fn played(log: &Rc<RefCell<Log>>) -> Vec<String> {
        log.borrow().plays.iter().map(|(p, _)| p.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_voice_follows_the_brief_picked_and_x_toggles_it() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, log) = voiced(dir.path(), &ctx);
        assert_eq!(played(&log), ["na.wav"], "the first show plays brief 1's voice");
        assert!(l.bpage.voice.playing());
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(played(&log), ["na.wav", "jc.wav"], "a pick plays its brief's voice");
        let row = l.bpage.rows[1].center();
        click(&mut l, &ctx, row);
        assert_eq!(played(&log).len(), 3, "a click on the brief shown plays it again");
        step(&mut l, &ctx, vec![Action::X]);
        assert!(!l.bpage.voice.playing(), "X stops it");
        tap(&mut l, &ctx, egui::Key::R);
        assert!(l.bpage.voice.playing(), "R plays it again");
        assert_eq!(played(&log).len(), 4);
        let control = l.bpage.voice_rect.expect("the voice control is drawn").center();
        click(&mut l, &ctx, control);
        assert!(!l.bpage.voice.playing(), "a click on the voice control stops it");
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert!(!l.bpage.voice.playing(), "MISSION ORDERS has no voice: the old one stopped, nothing plays");
        assert_eq!(played(&log).len(), 4);
    }

    #[test]
    fn leaving_the_page_stops_the_voice_every_time() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        for (what, pad) in [("RB", Action::RB), ("LB", Action::LB), ("B", Action::Back), ("PLAY", Action::Start), ("NEXT", Action::Confirm), ("INTEL", Action::RT)] {
            let (mut l, log) = voiced(dir.path(), &ctx);
            assert!(l.bpage.voice.playing(), "{what}: it plays first");
            step(&mut l, &ctx, vec![pad]);
            step(&mut l, &ctx, vec![]);
            assert!(!l.bpage.voice.playing() && !log.borrow().sounding, "{what} stops the voice");
        }
        // The window hidden while rr runs
        let (mut l, log) = voiced(dir.path(), &ctx);
        let (_tx, rx) = std::sync::mpsc::channel();
        l.running = Some(rx);
        step(&mut l, &ctx, vec![]);
        assert!(!log.borrow().sounding, "a game running stops the voice");
        // OPTIONS (O)
        let (mut l, log) = voiced(dir.path(), &ctx);
        tap(&mut l, &ctx, egui::Key::O);
        assert!(!log.borrow().sounding, "OPTIONS stops the voice");
        // The HOME crumb's way out (`Out::Home` leaves for HOME)
        let (mut l, log) = voiced(dir.path(), &ctx);
        l.leave_for(Screen::Home);
        step(&mut l, &ctx, vec![]);
        assert!(!log.borrow().sounding, "HOME stops the voice");
        // A campaign mission's flow: B and LB leave it for the CAMPAIGN page
        for (what, pad) in [("campaign B", Action::Back), ("campaign LB", Action::LB)] {
            let (mut l, log) = voiced(dir.path(), &ctx);
            let s = super::super::super::campaign::Session { pack: "P".into(), folder: "camp0000".into(), mission: "m01.mis".into(), roster: Vec::new(), difficulty: 1, kits: Vec::new() };
            let mut b = sample();
            b.briefs[0].audio = Some(PathBuf::from("na.wav"));
            l.briefing = Some((("P/m01.mis".into(), s.level()), Some(b)));
            l.campaign_session = Some(s);
            l.bpage.sel.seen = false;
            step(&mut l, &ctx, vec![]);
            assert!(log.borrow().sounding, "{what}: it plays first");
            step(&mut l, &ctx, vec![pad]);
            step(&mut l, &ctx, vec![]);
            assert!(!log.borrow().sounding, "{what} stops the voice");
        }
    }

    fn step_sized(l: &mut Launcher, ctx: &egui::Context, size: [f32; 2], events: Vec<egui::Event>, pad: Vec<Action>) {
        let input = egui::RawInput { events, focused: true, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1]))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| l.frame(ui, Some(pad.clone())));
    }

    /// The launcher on BRIEFING with this briefing
    fn on_briefing_with(dir: &Path, ctx: &egui::Context, b: Option<Briefing>) -> Launcher {
        let mut l = launcher(dir);
        l.briefing = Some((("TST".into(), l.difficulty), b));
        l.go(Screen::Flow(Page::Briefing));
        step(&mut l, ctx, vec![]);
        step(&mut l, ctx, vec![]);
        l
    }

    #[test]
    fn the_wheel_reaches_intel_entries_past_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut b = sample();
        b.intel.cats[0] = (0..9).map(|k| entry(&format!("P{k}"))).collect();
        let mut l = on_briefing_with(dir.path(), &ctx, Some(b));
        step(&mut l, &ctx, vec![Action::RT]);
        let window = l.bpage.entries.len();
        assert!(window < 9, "the rows show {window} of 9");
        let over = l.bpage.entries[0].center();
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -600.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        step_with(&mut l, &ctx, vec![egui::Event::PointerMoved(over), wheel], vec![]);
        for _ in 0..30 {
            step(&mut l, &ctx, vec![]);
        }
        assert_eq!(l.bpage.first, 9 - window, "the wheel scrolled to the last entry");
        let last = *l.bpage.entries.last().unwrap();
        click(&mut l, &ctx, last.center());
        assert_eq!(l.bpage.sel.entry, 8, "the mouse reaches the last entry");
    }

    #[test]
    fn intel_keeps_its_category_when_it_has_no_entries() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut b = sample();
        b.intel.cats = [vec![], vec![entry("O0")], vec![], vec![]];
        let mut l = on_briefing_with(dir.path(), &ctx, Some(b));
        step(&mut l, &ctx, vec![Action::RT]);
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.bpage.sel.category, l.bpage.zone), (0, Zone::List), "PEOPLE stays, empty");
        assert_eq!(l.bpage.entry_pic.cur, None, "no entry: an empty well");
        for _ in 0..3 {
            step(&mut l, &ctx, vec![]);
        }
        assert_eq!((l.bpage.sel.category, l.bpage.sub()), (0, SubPage::Intel), "nothing moves it on later frames");
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.category, 1, "Down reaches the next category with entries");
    }

    #[test]
    fn a_new_flow_entry_shows_brief_one_again_and_plays_it() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, log) = voiced(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        step(&mut l, &ctx, vec![Action::RT]);
        assert_eq!(played(&log).len(), 2);
        l.go(Screen::Home);
        step(&mut l, &ctx, vec![]);
        l.go(Screen::Flow(Page::Briefing));
        step(&mut l, &ctx, vec![]);
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.bpage.sel.brief, l.bpage.sub()), (0, SubPage::Briefing), "a new planning session: brief 1 on BRIEFING");
        assert_eq!(played(&log), ["na.wav", "jc.wav", "na.wav"], "and its voice");
        // A trip to OPTIONS and back is the same session
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        l.open_options(flow::FIRST_GROUP);
        step(&mut l, &ctx, vec![]);
        l.go_back();
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.bpage.sel.brief, 1, "OPTIONS and back keeps the pick");
    }

    #[test]
    fn the_help_line_names_the_brief_or_category_and_a_click_opens_help() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut l = on_briefing(dir.path(), &ctx);
        let line = |l: &Launcher| l.opsgear.as_ref().unwrap().header.last.clone();
        assert_eq!(line(&l).as_deref(), Some("DISPLAY CONTROL BRIEFING"));
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(line(&l).as_deref(), Some("DISPLAY Ann Ward BRIEFING"), "the button's own words");
        step(&mut l, &ctx, vec![Action::RT]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(line(&l).as_deref(), Some("DISPLAY PEOPLE INTEL"));
        let help = l.bpage.help_rect.expect("the action row names the help").center();
        click(&mut l, &ctx, help);
        assert!(l.bpage.help.is_some(), "a click opens the help");
    }

    #[test]
    fn an_empty_briefing_draws_and_takes_every_press_at_720_and_4k() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let missing = Briefing { pictures: vec!["nothere".into()], briefs: vec![BriefView { label: "X".into(), portrait: "nothere".into(), ..Default::default() }], ..Default::default() };
        for (what, b) in [("no .brf", None), ("nothing in it", Some(Briefing::default())), ("missing pictures", Some(missing))] {
            for size in [[1280.0, 720.0], [3840.0, 2160.0]] {
                let mut l = on_briefing_with(dir.path(), &ctx, b.clone());
                let presses = [Action::Move(Dir::Down), Action::Move(Dir::Up), Action::Move(Dir::Left), Action::Move(Dir::Right), Action::X, Action::RT, Action::Move(Dir::Down), Action::Move(Dir::Right), Action::Move(Dir::Down), Action::Move(Dir::Left), Action::LT];
                for a in presses {
                    step_sized(&mut l, &ctx, size, vec![], vec![a]);
                }
                for at in [egui::pos2(size[0] / 2.0, size[1] / 3.0), egui::pos2(size[0] / 8.0, size[1] / 4.0)] {
                    let b = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
                    step_sized(&mut l, &ctx, size, vec![egui::Event::PointerMoved(at), b(true)], vec![]);
                    step_sized(&mut l, &ctx, size, vec![b(false)], vec![]);
                }
                assert_eq!(l.screen, Screen::Flow(Page::Briefing), "{what} at {size:?}");
                assert!(!l.bpage.caption_shown, "no picture: no caption, {what} at {size:?}");
                if what != "missing pictures" {
                    assert!(l.bpage.film.is_empty(), "no photos: no filmstrip, {what} at {size:?}");
                }
            }
        }
    }

    #[test]
    fn a_new_difficulty_or_mission_reads_the_briefing_again() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, log) = voiced(dir.path(), &ctx);
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        step(&mut l, &ctx, vec![Action::RT, Action::Move(Dir::Down), Action::Move(Dir::Down)]);
        assert_eq!(l.bpage.sel.category, 3);
        step(&mut l, &ctx, vec![Action::LT]);
        // Another difficulty: brief 1 and its voice again, the category kept
        let mut b = sample();
        b.briefs[0].audio = Some(PathBuf::from("na.wav"));
        l.difficulty = if l.difficulty == Difficulty::Hard { Difficulty::Easy } else { Difficulty::Hard };
        l.briefing = Some((("TST".into(), l.difficulty), Some(b.clone())));
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.bpage.sel.brief, l.bpage.sel.category), (0, 3));
        assert_eq!(played(&log).last().map(String::as_str), Some("na.wav"));
        assert_eq!(played(&log).len(), 3);
        // Another mission, read on INTEL: PEOPLE and BRIEFING again
        step(&mut l, &ctx, vec![Action::RT]);
        l.picked = Some("TS2".into());
        l.briefing = Some((("TS2".into(), l.difficulty), Some(b)));
        step(&mut l, &ctx, vec![]);
        assert_eq!((l.bpage.sel.brief, l.bpage.sel.category, l.bpage.sub()), (0, 0, SubPage::Briefing));
        assert!(log.borrow().sounding, "its first brief speaks");
    }

    #[test]
    fn objectives_wrap_and_the_last_row_shown_is_cut() {
        let objs = vec!["one two".to_string(), "three".to_string(), "four".to_string()];
        let wrap = |t: &str| t.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(objective_rows(&objs, 9, wrap), ["one", "two", "three", "four"], "each wrapped to the column");
        assert_eq!(objective_rows(&objs, 3, wrap), ["one", "two", "three\u{2026}"], "the last row shown says there is more");
        assert_eq!(objective_rows(&objs, 0, wrap), Vec::<String>::new());
    }

    #[test]
    fn no_device_or_no_volume_hides_the_voice_control() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let (mut l, log) = voiced(dir.path(), &ctx);
        assert!(l.bpage.voice_rect.is_some(), "a device and a volume: offered");
        log.borrow_mut().no_device = true;
        step(&mut l, &ctx, vec![Action::Move(Dir::Down)]);
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.bpage.voice_rect, None, "no device: no control");
        let (mut l, _log) = voiced(dir.path(), &ctx);
        let log = Rc::new(RefCell::new(Log::default()));
        l.bpage.voice = Player::new(Box::new(Fake(log)), Box::new(|| 0.0));
        step(&mut l, &ctx, vec![]);
        assert_eq!(l.bpage.voice_rect, None, "SHELL SOUND at 0: no control, no VOICE PLAYING");
    }
}
