//! The CAMPAIGN screen of the single player menu: the GAME list (the packs), the CAMPAIGN list (the
//! campaigns saved for the pack), the MISSIONS list (the missions a campaign has reached), the
//! buttons that start, make, branch and delete campaigns, and the name box a new campaign or a
//! branch is named in. Its buttons, lists and name box come from the menus file; the few places
//! this file sets itself (pictures, labels, the name box's text) are named at their constants.

use std::path::{Path, PathBuf};

use crate::campaign_save::{self as save, Campaign, RosterEntry, SaveFile, SaveRoots};

use super::content::{self, DIFFICULTIES};
use super::{contains, rect_of, Draw, Effect, Kind, Shell, Widget, GRID, PLANNING_PAGES};

pub const SCREEN: &str = "campaign";
/// What the prompt over this screen is for: DELETE's question, and the notice of a taken name
pub(super) const DELETE: &str = "camp_delete";
pub(super) const TAKEN: &str = "camp_taken";

// The buttons, the name box and the lists, by the ids the menus file gives them
const RESUME: i64 = 0;
const NEW: i64 = 1;
const DELETE_CAMPAIGN: i64 = 2;
const BRANCH: i64 = 3;
const PRACTICE: i64 = 4;
const VIEW_RESULTS: i64 = 5;
const LONE_WOLF: i64 = 6;
const TERRORIST_HUNT: i64 = 7;
const RADIO: std::ops::RangeInclusive<i64> = 8..=10;
pub(super) const ENTER: i64 = 11;
const CANCEL: i64 = 12;
const MAIN_MENU: i64 = 13;
const OPTIONS: i64 = 14;
const NAME_BOX: i64 = 15;
const GAME_LIST: i64 = 16;
const CAMPAIGN_LIST: i64 = 17;
const MISSIONS_LIST: i64 = 18;

/// The pictures the screen paints under its widgets (places: the notes' item 1)
const BACKGROUND: &str = "mm_bg";
const GAME_FRAME: (&str, f32, f32) = ("shell_single_game_list", 25.0, 61.0);
const CAMPAIGN_FRAME: (&str, f32, f32) = ("shell_single_camp_list", 177.0, 61.0);
const IMAGE_BOX: (&str, f32, f32) = ("sp_image_box", 395.0, 197.0);
const NAME_DIALOGUE: (&str, f32, f32) = ("shell_single_newcamp_dialogue", 184.0, 86.0);

/// The title's top left, and its shadow's (a pixel right and down)
const TITLE_AT: (f32, f32) = (27.0, 20.0);
const TITLE_SHADOW: (f32, f32) = (28.0, 21.0);
/// The title's letter gap (IMPACT24_A's set to 10 while it is drawn), and the headers' (2)
const TITLE_GAP: usize = 10;
const HEADER_GAP: usize = 2;
/// Where the headers are centred: GAME, CAMPAIGN, MISSIONS
const GAME_HEADER: (f32, f32) = (98.0, 73.0);
const CAMPAIGN_HEADER: (f32, f32) = (281.0, 73.0);
const MISSIONS_HEADER: (f32, f32) = (281.0, 195.0);
/// The CAMPAIGN NAME label's top left
const NAME_LABEL: (f32, f32) = (195.0, 90.0);
/// The name box: where its text starts from its top left, the width its text has, and how often the
/// caret flips (milliseconds)
const NAME_TEXT_AT: (f32, f32) = (3.0, 1.0);
const NAME_TEXT_WIDTH: f32 = 172.0;
const CARET_FLIP_MS: f32 = 250.0;
/// How long one of a mission's pictures shows before the next, on a page that takes turns with them
const PICTURE_MS: f32 = 5000.0;

/// The pictures of a box on a page that places what it paints: `back` comes up over `front`,
/// which the campaign page fades. None is the widget's own bitmap
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures {
    /// The picked mission's briefing pictures, and which comes next
    names: Vec<String>,
    next: usize,
    front: Option<String>,
    back: Option<String>,
    /// When `back` came up, and when the next one does
    changed: f32,
    due: f32,
}

impl Pictures {
    /// These names take turns, the first at the next step
    pub(super) fn load(&mut self, names: Vec<String>, now: f32) {
        (self.names, self.next, self.due) = (names, 0, now);
    }

    /// The first turn is a whole turn's time from now
    pub(super) fn wait(&mut self, now: f32) {
        self.due = now + PICTURE_MS / 1000.0;
    }

    /// A pick on CUSTOM MISSION: these names take turns, one up at once (the second when there are
    /// two or more); the next turn stays due when it was
    pub(super) fn pick(&mut self, names: Vec<String>, now: f32) {
        let due = self.due;
        (self.names, self.next, self.due) = (names, 1, now);
        self.advance(now);
        self.due = due;
    }

    /// The next of the pictures when its time has come
    pub(super) fn advance(&mut self, now: f32) {
        if self.names.is_empty() || now < self.due {
            return;
        }
        self.front = self.back.take().or_else(|| Some("blank_picture".to_string()));
        self.back = Some(self.names[self.next % self.names.len()].clone());
        (self.next, self.changed, self.due) = (self.next + 1, now, now + PICTURE_MS / 1000.0);
    }

    /// The picture that has come up last
    pub(super) fn shown(&self) -> Option<&str> {
        self.back.as_deref()
    }
}

/// The pictures a briefing file (`brf`, its name in text/briefing) lists, those the game has
pub(super) fn briefing_pictures(assets: &super::assets::Assets, brf: &str) -> Vec<String> {
    let text = assets.dp.find(&format!("text/briefing/{brf}")).and_then(|p| std::fs::read(p).ok());
    let listed = text.and_then(|b| super::brief_pages::parse_brf(&String::from_utf8_lossy(&b))).map(|b| b.pictures).unwrap_or_default();
    listed.iter().map(|n| super::brief_pages::stem(n)).filter(|n| assets.bitmap_path(n).is_some()).collect()
}

/// What the name box is for: a new campaign (the difficulty is chosen here) or a branch (the
/// source campaign's difficulty is kept)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Naming {
    pub branch: bool,
    pub name: String,
}

/// The campaign being played, for the planning pages and the way back
#[derive(Clone, Debug)]
pub struct CampPlay {
    pub pack: String,
    pub roots: SaveRoots,
    pub campaign: Campaign,
    /// The mission file (`cl01.mis`)
    pub mission: String,
    /// The mission's save as it was read: its header and roster, whose places the saves of the
    /// action's start and of the next mission are made over
    pub file: Option<SaveFile>,
    /// PRACTICE: the mission outside the campaign, nothing saved
    pub practice: bool,
    /// LONE WOLF and TERRORIST HUNT: the mission file played, outside the campaign as PRACTICE is
    pub one_shot: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CampScreen {
    pub packs: Vec<String>,
    pub pack: usize,
    pub campaigns: Vec<Campaign>,
    pub camp: usize,
    /// The pack's campaign missions: mission file and briefing file, in the list's order
    pub list: Vec<(String, String)>,
    /// The MISSIONS rows: the name shown and the place in `list`, sorted by the name
    pub rows: Vec<(String, usize)>,
    pub row: usize,
    pub naming: Option<Naming>,
    /// The difficulty a new campaign is made at: 0 recruit, 1 veteran, 2 elite
    pub difficulty: u32,
    pub pictures: Pictures,
    /// The pack's one-shot mission files (lower case): those mission.lst has a record of and the data a file of
    pub one_shots: Vec<String>,
}

/// What the selected MISSIONS row lets the buttons do: the one rule, `campaign_save::rights`
pub use crate::campaign_save::Rights;

impl CampScreen {
    pub fn selected_campaign(&self) -> Option<&Campaign> {
        self.campaigns.get(self.camp)
    }

    /// The place in `list` of the selected row's mission
    pub fn selected_mission(&self) -> Option<usize> {
        self.rows.get(self.row).map(|(_, at)| *at)
    }

    /// What the selected row lets the buttons do (`campaign_save::rights`). The engine has no setting
    /// that turns PRACTICE off, so it is never off
    pub fn rights(&self) -> Rights {
        save::rights(self.row, self.rows.len(), self.list.len(), false)
    }
}

/// How a campaign's mission is entered
enum Entry {
    Campaign,
    /// Outside the campaign: nothing saved
    Practice,
    /// LONE WOLF and TERRORIST HUNT: outside the campaign too, on the mission file `file` and for `men` men
    OneShot { file: String, men: usize },
}

/// The roster a new campaign starts with: one entry for each place of the roster as built (actor files,
/// then each reserve's eight copies), healthy, not fatigued and not available. Also the count of the
/// actor files.
pub(crate) fn initial_roster(slots: &[super::roster_page::Slot], actors: usize) -> (Vec<RosterEntry>, u32) {
    // carry_b: 1 is what the actor loader gives the byte
    let entry = |s: &super::roster_page::Slot| RosterEntry { name: s.file.clone(), health: save::HEALTHY, wound: 0, carry_a: 0, fatigued: false, carry_b: 1, went_last: false, available: false };
    (slots.iter().map(entry).collect(), actors as u32)
}

/// The difficulty a screen opens at, and a new campaign opens at: VETERAN
pub(crate) const VETERAN: u32 = 1;

/// The three question windows NEW turns on again: HQ's plan, going on to the action, the action's start
pub(crate) const NEW_TURNS_ON: [&str; 3] = ["prompt_default_plan", "prompt_execute", "start_prompt"];
/// The size of a difficulty radio button, whose picture is a 13 pixel box at its left and whose label
/// starts 19 pixels in
const RADIO_SIZE: (i32, i32) = (133, 16);
const RADIO_LABEL_AT: f32 = 19.0;
/// The box's own size: opt_radio_btn is 13 x 52, four frames of 13 x 13 (used when the picture is missing)
const RADIO_BOX: f32 = 13.0;

/// The menus file gives the radios no size: the screen's tables do
pub(super) fn fit_menus(menus: &mut super::Menus) {
    let Some(screen) = menus.screens.get_mut(SCREEN) else { return };
    for w in screen.widgets.iter_mut().filter(|w| w.kind.is_button() && RADIO.contains(&w.id)) {
        (w.w, w.h) = RADIO_SIZE;
    }
}

impl Shell {
    pub(super) fn camp_user_dir(&self) -> Option<PathBuf> {
        self.camp_dir.clone().or_else(|| crate::gamedata::user_data_dir_for(|n| std::env::var_os(n)))
    }

    fn camp_roots(&self) -> Option<SaveRoots> {
        let pack = self.camp.as_ref().and_then(|c| c.packs.get(c.pack))?;
        Some(SaveRoots::for_pack(&self.assets.dp.root, pack, &self.camp_user_dir()?))
    }

    fn camp_word(&self, key: &str) -> String {
        let key = self.menus.screen(SCREEN).and_then(|s| s.texts.get(key)).map_or(key.to_string(), |k| k.clone());
        self.tables.text(&key)
    }

    /// Whether the page's file places what it paints: a page of a game without packs, which also
    /// takes turns with a mission's pictures and keeps its campaign buttons shown in name entry
    pub(super) fn camp_placed(&self) -> bool {
        self.menus.screen(SCREEN).is_some_and(|s| !s.places.is_empty())
    }

    /// The file's place for `role`, else `else_at`
    fn camp_place(&self, role: &str, else_at: (f32, f32)) -> (f32, f32) {
        self.menus.screen(SCREEN).and_then(|s| s.places.get(role)).map_or(else_at, |&[x, y]| (x as f32, y as f32))
    }

    /// The picked mission's pictures, to take turns from the next paint on
    fn camp_load_pictures(&mut self) {
        if !self.camp_placed() {
            return;
        }
        let brf = self.camp.as_ref().and_then(|c| c.list.get(c.selected_mission()?)).map(|(_, b)| b.clone());
        let mut names = brf.map(|b| briefing_pictures(&self.assets, &b)).unwrap_or_default();
        if names.is_empty() {
            names.push("empty_picture".to_string());
        }
        let now = self.time;
        if let Some(c) = self.camp.as_mut() {
            c.pictures.load(names, now);
        }
    }

    /// The next of the pictures when its time has come; none in name entry
    pub(super) fn camp_tick(&mut self) {
        if self.screen != SCREEN {
            return;
        }
        let now = self.time;
        if let Some(c) = self.camp.as_mut().filter(|c| c.naming.is_none()) {
            c.pictures.advance(now);
        }
    }

    /// One of the box's two pictures in its widget's place: the front one, or the back one fading
    /// in over the widget's time
    pub(super) fn draw_camp_picture(&self, out: &mut Vec<Draw>, w: &Widget, name: &str) {
        if let Some(p) = self.camp.as_ref().map(|c| &c.pictures) {
            self.draw_pictures(out, w, name, p);
        }
    }

    pub(super) fn draw_pictures(&self, out: &mut Vec<Draw>, w: &Widget, name: &str, p: &Pictures) {
        let (shown, alpha) = match w.fade_ms.filter(|ms| *ms > 0) {
            Some(ms) => (&p.back, ((self.time - p.changed) * 1000.0 / ms as f32).clamp(0.0, 1.0)),
            None => (&p.front, 1.0),
        };
        // nothing has come up yet: the back one has not faded in
        let alpha = if w.fade_ms.is_some() && p.back.is_none() { 0.0 } else { alpha };
        let name = shown.as_deref().unwrap_or(name);
        out.push(Draw::Bitmap { name: name.to_string(), frame: 0, frames: 1, x: w.x as f32, y: w.y as f32, src: None, size: None, alpha });
    }

    /// Opening the screen: the packs, the pack the settings name (or the one being played, coming
    /// back from its planning), and that pack's campaigns
    pub(super) fn camp_enter(&mut self) {
        let packs = self.campaign_names();
        // The campaign being played, or the one a game was started from (`camp_back`: pack and folder)
        let back = self.camp_back.take().or_else(|| self.camp_play.as_ref().map(|p| (p.pack.clone(), p.campaign.record.folder.clone())));
        let current = back.as_ref().map(|b| b.0.clone()).unwrap_or_else(|| crate::gamedata::current_campaign(&self.assets.dp.root));
        let pack = packs.iter().position(|p| p.eq_ignore_ascii_case(&current)).unwrap_or(0);
        let empty = packs.is_empty();
        self.camp = Some(CampScreen { packs, difficulty: VETERAN, ..CampScreen::default() });
        if !empty {
            self.camp_switch_pack(pack, back.map(|b| b.1));
        }
    }

    /// The GAME list's choice: that pack's mods are searched from now on, its mission list is read, and its campaigns
    fn camp_switch_pack(&mut self, pack: usize, select: Option<String>) {
        let Some(name) = self.camp.as_ref().and_then(|c| c.packs.get(pack).cloned()) else { return };
        self.enter_campaign(&name);
        // The pack's own list, whatever listed mod the search path puts before it
        let text = crate::gamedata::campaign_list(&self.assets.dp.root, &name).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let list = content::campaign_missions(&text);
        // LONE WOLF and TERRORIST HUNT play the file of the row's name with their type
        let one_shots: Vec<String> = list.iter().flat_map(|(m, _)| ["lwf", "tht"].map(|ext| Path::new(m).with_extension(ext).to_string_lossy().to_lowercase()))
            .filter(|f| super::content::record_brief(&text, f).is_some() && self.assets.dp.find(&format!("mission/{f}")).is_some()).collect();
        if let Some(c) = self.camp.as_mut() {
            c.pack = pack;
            c.list = list;
            c.one_shots = one_shots;
        }
        self.camp_load_campaigns(select.as_deref());
    }

    /// The pack's campaigns again, with the one whose folder is `select` (else the last) picked. With
    /// none, the screen is in name entry.
    pub(super) fn camp_load_campaigns(&mut self, select: Option<&str>) {
        let campaigns = self.camp_roots().map(|r| save::list_campaigns(&r)).unwrap_or_default();
        let Some(c) = self.camp.as_mut() else { return };
        c.camp = select.and_then(|f| campaigns.iter().position(|k| k.record.folder.eq_ignore_ascii_case(f))).or(campaigns.len().checked_sub(1)).unwrap_or(0);
        let none = campaigns.is_empty();
        c.campaigns = campaigns;
        self.camp_load_missions(None);
        if none {
            self.camp_open_naming(false);
        } else if let Some(c) = self.camp.as_mut() {
            c.naming = None;
        }
        self.camp_refocus();
    }

    /// The MISSIONS rows of the selected campaign: one for each mission it has reached, by the name
    /// the briefing gives it, the last row picked (or the row of `mission`)
    fn camp_load_missions(&mut self, mission: Option<usize>) {
        let (Some(roots), Some(c)) = (self.camp_roots(), self.camp.as_ref()) else { return };
        let files: Vec<String> = c.list.iter().map(|(m, _)| m.clone()).collect();
        let reached = c.selected_campaign().map(|k| save::reached_missions(&roots, k, &files)).unwrap_or_default();
        let list = c.list.clone();
        let mut rows: Vec<(String, usize)> = reached.into_iter().map(|at| (self.camp_mission_name(&list[at].1), at)).collect();
        rows.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        // Such a page lists a title with a colon as its first word and what follows the colon
        if self.camp_placed() {
            for (title, _) in &mut rows {
                if let Some((head, tail)) = title.split_once(':') {
                    *title = format!("{}{tail}", head.split(' ').next().unwrap_or(head));
                }
            }
        }
        if let Some(c) = self.camp.as_mut() {
            c.row = mission.and_then(|m| rows.iter().position(|(_, at)| *at == m)).or(rows.len().checked_sub(1)).unwrap_or(0);
            c.rows = rows;
        }
        self.camp_load_pictures();
    }

    /// The name a mission has in the list: its briefing's first key, as the game's texts say it
    fn camp_mission_name(&self, brf: &str) -> String {
        let text = self.assets.dp.find(&format!("text/briefing/{brf}")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        match text.as_deref().and_then(content::briefing_name_key) {
            Some(key) => self.tables.text(&key),
            None => brf.to_string(),
        }
    }

    /// The picture of the selected mission's briefing, for the preview box
    pub(super) fn camp_preview(&self) -> Option<String> {
        let c = self.camp.as_ref()?;
        let (_, brf) = c.list.get(c.selected_mission()?)?;
        let text = std::fs::read(self.assets.dp.find(&format!("text/briefing/{brf}"))?).ok()?;
        let p = content::briefing_picture(&String::from_utf8_lossy(&text))?;
        self.assets.bitmap_path(&p).is_some().then_some(p)
    }

    /// The focus after a list or the state changed: kept when its widget still takes it, else a default
    fn camp_refocus(&mut self) {
        if self.screen != SCREEN || self.focus.is_some_and(|f| self.focusable().iter().any(|(i, _)| *i == f)) {
            return;
        }
        self.focus = self.default_focus();
    }

    fn camp_open_naming(&mut self, branch: bool) {
        let source = self.camp.as_ref().and_then(|c| c.selected_campaign().map(|k| k.record.difficulty));
        if let Some(c) = self.camp.as_mut() {
            // A branch keeps the source's difficulty; a new campaign opens at VETERAN
            c.difficulty = if branch { source.unwrap_or(c.difficulty) } else { VETERAN };
            c.naming = Some(Naming { branch, name: String::new() });
        }
        self.camp_refocus();
    }

    // ------------------------------------------------------------------ what the widgets are

    /// A widget of this screen, not of a window over it
    fn camp_own(&self, w: &Widget) -> bool {
        self.screen == SCREEN && self.options.is_none() && self.menus.screen(SCREEN).is_some_and(|s| s.widgets.contains(w))
    }

    pub(super) fn camp_visible(&self, w: &Widget) -> bool {
        if !self.camp_own(w) {
            return true;
        }
        let Some(c) = self.camp.as_ref() else { return true };
        let naming = c.naming.as_ref();
        match (w.kind, w.id) {
            // A page that places what it paints keeps its campaign buttons shown in name entry, dark;
            // Black Ops's never offers LONE WOLF and TERRORIST HUNT
            (Kind::TextButton | Kind::Button, RESUME..=TERRORIST_HUNT) if self.camp_placed() => true,
            (Kind::TextButton | Kind::Button, LONE_WOLF | TERRORIST_HUNT) => false,
            (Kind::TextButton | Kind::Button, RESUME..=TERRORIST_HUNT) => naming.is_none(),
            (Kind::TextButton | Kind::Button, id) if RADIO.contains(&id) => naming.is_some(),
            (Kind::TextButton | Kind::Button, ENTER | CANCEL) => naming.is_some(),
            (Kind::EditBox, _) => naming.is_some(),
            (Kind::List, CAMPAIGN_LIST | MISSIONS_LIST) => naming.is_none(),
            (Kind::Bitmap, _) => naming.is_none(),
            _ => true,
        }
    }

    pub(super) fn camp_disabled(&self, w: &Widget) -> bool {
        if !self.camp_own(w) || !w.kind.is_button() {
            return false;
        }
        let Some(c) = self.camp.as_ref() else { return false };
        let rights = c.rights();
        if w.id <= TERRORIST_HUNT && c.naming.is_some() && self.camp_placed() {
            return true;
        }
        match w.id {
            // A branch keeps the source's difficulty: the radio is shown and dark
            id if RADIO.contains(&id) => c.naming.as_ref().is_some_and(|n| n.branch),
            DELETE_CAMPAIGN => c.campaigns.is_empty(),
            RESUME => !rights.resume,
            BRANCH | VIEW_RESULTS => !rights.older,
            PRACTICE => !rights.practice,
            LONE_WOLF | TERRORIST_HUNT => !rights.lone_wolf_hunt || self.camp_one_shot(w.id).is_none(),
            _ => false,
        }
    }

    /// The difficulty button that is the one chosen
    pub(super) fn camp_checked(&self, w: &Widget) -> bool {
        self.camp_own(w) && RADIO.contains(&w.id) && self.camp.as_ref().is_some_and(|c| c.difficulty as i64 == w.id - RADIO.start())
    }

    pub fn camp_typing(&self) -> bool {
        self.screen == SCREEN && self.options.is_none() && self.prompt.is_none() && self.camp.as_ref().is_some_and(|c| c.naming.is_some())
    }

    pub(super) fn camp_typed(&mut self, ch: char) {
        if let Some(n) = self.camp.as_mut().and_then(|c| c.naming.as_mut()) {
            if !ch.is_control() && n.name.chars().count() < save::NAME_LIMIT {
                n.name.push(ch);
            }
        }
    }

    pub(super) fn camp_backspace(&mut self) {
        if let Some(n) = self.camp.as_mut().and_then(|c| c.naming.as_mut()) {
            n.name.pop();
        }
    }

    /// Back (Escape, the pad's B): name entry is left like CANCEL; the list state goes to the main menu
    pub(super) fn camp_back(&mut self) -> bool {
        if self.camp.as_ref().is_some_and(|c| c.naming.is_some()) {
            self.effects.push(Effect::Sound("I_Select.wav".to_string()));
            self.camp_action(CANCEL);
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ the lists

    pub(super) fn camp_rows(&self, id: i64) -> Vec<String> {
        let Some(c) = self.camp.as_ref() else { return Vec::new() };
        match id {
            GAME_LIST => c.packs.clone(),
            CAMPAIGN_LIST => {
                let words = [self.camp_word("recruit"), self.camp_word("veteran"), self.camp_word("elite")];
                c.campaigns.iter().map(|k| save::list_row(k, [&words[0], &words[1], &words[2]])).collect()
            }
            MISSIONS_LIST => c.rows.iter().map(|(n, _)| n.clone()).collect(),
            _ => Vec::new(),
        }
    }

    pub(super) fn camp_pick(&self, id: i64) -> usize {
        match (self.camp.as_ref(), id) {
            (Some(c), GAME_LIST) => c.pack,
            (Some(c), CAMPAIGN_LIST) => c.camp,
            (Some(c), MISSIONS_LIST) => c.row,
            _ => 0,
        }
    }

    pub(super) fn camp_pick_row(&mut self, id: i64, at: usize) {
        match id {
            GAME_LIST => {
                if self.camp.as_ref().is_some_and(|c| c.pack != at && at < c.packs.len()) {
                    self.camp_switch_pack(at, None);
                }
            }
            CAMPAIGN_LIST => {
                if let Some(c) = self.camp.as_mut().filter(|c| at < c.campaigns.len()) {
                    c.camp = at;
                    self.camp_load_missions(None);
                }
            }
            MISSIONS_LIST => {
                if let Some(c) = self.camp.as_mut().filter(|c| at < c.rows.len()) {
                    c.row = at;
                    self.camp_load_pictures();
                }
            }
            _ => {}
        }
        self.camp_refocus();
    }

    // ------------------------------------------------------------------ the buttons

    /// The file LONE WOLF or TERRORIST HUNT (button `id`) plays for the selected row, and how many men it takes
    fn camp_one_shot_of(&self, id: i64) -> (&'static str, usize) {
        if id == LONE_WOLF { ("lwf", 1) } else { ("tht", super::roster_page::MOST_ON_ROSTER) }
    }

    fn camp_one_shot(&self, id: i64) -> Option<String> {
        let c = self.camp.as_ref()?;
        let (file, _) = c.list.get(c.selected_mission()?)?;
        let one = Path::new(file).with_extension(self.camp_one_shot_of(id).0).to_string_lossy().to_lowercase();
        c.one_shots.contains(&one).then_some(one)
    }

    /// LONE WOLF and TERRORIST HUNT: the row's file of that type, outside the campaign as PRACTICE is, for one man
    /// or for eight
    fn camp_play_one_shot(&mut self, id: i64) {
        let men = self.camp_one_shot_of(id).1;
        let (Some(file), Some(c)) = (self.camp_one_shot(id), self.camp.as_ref()) else { return };
        let (Some(k), Some(at)) = (c.selected_campaign().cloned(), c.selected_mission()) else { return };
        if c.rights().lone_wolf_hunt {
            self.camp_enter_mission(k, at, Entry::OneShot { file, men }, None);
        }
    }

    /// RETRY PLAN after a one-shot: the button's way again, on the row whose file it is
    pub(super) fn camp_one_shot_again(&mut self, file: &str) {
        let Some((stem, ext)) = file.rsplit_once('.') else { return };
        let Some(c) = self.camp.as_ref() else { return };
        let of = |at: usize| c.list.get(at).is_some_and(|(m, _)| Path::new(m).file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(stem)));
        let Some(row) = c.rows.iter().position(|(_, at)| of(*at)) else { return };
        let id = if ext.eq_ignore_ascii_case("lwf") { LONE_WOLF } else { TERRORIST_HUNT };
        self.camp_pick_row(MISSIONS_LIST, row);
        self.camp_play_one_shot(id);
    }

    /// The briefing of the mission called `name`: for a one-shot from the campaign page by the mission list that
    /// gave its button, else by the data path's
    pub(super) fn brief_of(&self, name: &str) -> Option<PathBuf> {
        let lst = self.camp_play.as_ref().filter(|p| p.one_shot.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(name)))
            .and_then(|p| crate::gamedata::campaign_list(&self.assets.dp.root, &p.pack));
        super::content::brief_file_in(&self.assets.dp, name, lst.as_deref())
    }

    pub(super) fn camp_action(&mut self, id: i64) {
        match id {
            RESUME => self.camp_resume(),
            NEW => self.camp_open_naming(false),
            DELETE_CAMPAIGN => {
                if self.camp.as_ref().is_some_and(|c| !c.campaigns.is_empty()) {
                    self.show_prompt("prompt", "SPM_PROMPT_TEXT", DELETE, false);
                }
            }
            BRANCH => self.camp_open_naming(true),
            // PRACTICE, LONE WOLF and TERRORIST HUNT first delete the milestone plan
            PRACTICE => {
                self.forget_milestone();
                self.camp_practice()
            }
            VIEW_RESULTS => self.camp_view_results(),
            LONE_WOLF | TERRORIST_HUNT => {
                self.forget_milestone();
                self.camp_play_one_shot(id)
            }
            id if RADIO.contains(&id) => {
                if let Some(c) = self.camp.as_mut() {
                    c.difficulty = (id - RADIO.start()) as u32;
                }
            }
            ENTER => self.camp_enter_name(),
            CANCEL => {
                // with no campaign to go back to, such a page goes to the main menu
                if self.camp_placed() && self.camp.as_ref().is_some_and(|c| c.campaigns.is_empty()) {
                    return self.goto("main_menu");
                }
                if let Some(c) = self.camp.as_mut() {
                    c.naming = None;
                }
                self.camp_refocus();
            }
            MAIN_MENU => self.goto("main_menu"),
            OPTIONS => self.open_options(),
            _ => {}
        }
    }

    /// ENTER in name entry: a name with no letter and no digit does nothing; a name a campaign has
    /// already (compared in capitals) shows the notice; else the campaign is made
    fn camp_enter_name(&mut self) {
        let Some((naming, taken)) = self.camp.as_ref().and_then(|c| Some((c.naming.clone()?, save::name_taken(&c.campaigns, &c.naming.as_ref()?.name)))) else { return };
        if !save::name_ok(&naming.name) {
            return;
        }
        if taken {
            self.show_prompt("prompt", "SPM_STATUS_TEXT", TAKEN, false);
            return;
        }
        if naming.branch {
            self.camp_branch(&naming.name);
        } else {
            self.camp_new(&naming.name);
        }
    }

    fn camp_failed(&mut self, e: save::SaveError) {
        self.message = Some(e.to_string());
    }

    /// NEW: the campaign's file and folder, mission 0's save (everyone healthy, nobody available),
    /// the three question windows turned on again, and mission 0's planning
    fn camp_new(&mut self, name: &str) {
        let (Some(roots), Some(c)) = (self.camp_roots(), self.camp.as_ref()) else { return };
        let Some((first, _)) = c.list.first().cloned() else {
            self.message = Some("NO MISSION LIST".to_string());
            return;
        };
        let (slots, actors) = super::roster_page::slots(&self.assets.dp);
        let (roster, actors) = initial_roster(&slots, actors);
        // The campaign is listed only once mission 0's save is written
        let made = save::new_campaign_starting(&roots, name, c.difficulty, &first, |cmp| SaveFile {
            mission: first.to_ascii_uppercase(),
            campaign_file: cmp.to_string(),
            roster_second: actors,
            roster,
            results: None,
        });
        let made = match made {
            Ok(m) => m,
            Err(e) => return self.camp_failed(e),
        };
        for cvar in NEW_TURNS_ON {
            if self.cvars.contains_key(cvar) {
                self.cvars.insert(cvar.to_string(), super::Cvar::Bool(true));
            }
            self.effects.push(Effect::Cvar(format!("{cvar} 1")));
        }
        self.camp_load_campaigns(Some(&made.record.folder));
        if let Some(c) = self.camp.as_mut() {
            c.naming = None;
        }
        self.camp_start(made, 0);
    }

    /// BRANCH: a new campaign holding the saves of the missions up to the selected one; the screen
    /// stays, on the new campaign
    fn camp_branch(&mut self, name: &str) {
        let (Some(roots), Some(c)) = (self.camp_roots(), self.camp.as_ref()) else { return };
        let (Some(source), Some(at)) = (c.selected_campaign().cloned(), c.selected_mission()) else { return };
        let files: Vec<String> = c.list.iter().take(at + 1).map(|(m, _)| m.clone()).collect();
        match save::branch_campaign(&roots, &source, name, &files) {
            Ok((made, _)) => {
                self.camp_load_campaigns(Some(&made.record.folder));
                self.camp_load_missions(Some(at));
                if let Some(c) = self.camp.as_mut() {
                    c.naming = None;
                }
                self.camp_refocus();
            }
            Err(e) => self.camp_failed(e),
        }
    }

    /// The delete question answered YES: the campaign's files and folder go, the lists are read again,
    /// and with none left the screen falls into name entry
    pub(super) fn camp_delete(&mut self) {
        let (Some(roots), Some(k)) = (self.camp_roots(), self.camp.as_ref().and_then(|c| c.selected_campaign().cloned())) else { return };
        match save::delete_campaign(&roots, &k) {
            Ok(save::Deleted::StillInInstall) => self.message = Some("THE INSTALL'S OWN CAMPAIGN CANNOT BE DELETED".to_string()),
            Ok(save::Deleted::Gone) => {}
            Err(e) => self.camp_failed(e),
        }
        self.camp_load_campaigns(None);
    }

    /// RESUME: the selected (newest) mission, at the campaign's difficulty, into planning
    fn camp_resume(&mut self) {
        let Some(c) = self.camp.as_ref() else { return };
        let (Some(k), Some(at)) = (c.selected_campaign().cloned(), c.selected_mission()) else { return };
        if c.rights().resume {
            self.camp_start(k, at);
        }
    }

    /// VIEW RESULTS: the results the selected row's mission's save holds, in the results window over this screen.
    /// The row's number is the mission list's index. A save with no results, or none, shows nothing.
    fn camp_view_results(&mut self) {
        let Some(c) = self.camp.as_ref() else { return };
        let (Some(k), Some((file, _)), Some(roots), Some(pack)) = (c.selected_campaign().cloned(), c.list.get(c.row).cloned(), self.camp_roots(), c.packs.get(c.pack).cloned()) else { return };
        let Some(record) = save::read_sav(&roots, &k, &file).ok().and_then(|f| f.results).and_then(|r| save::Results::parse(&r).ok()) else { return };
        let stem = Path::new(&file).file_stem().map_or_else(|| file.clone(), |s| s.to_string_lossy().into_owned());
        let (mission, location, date) = self.briefing(&stem, false).unwrap_or_default();
        let outcome = if record.aborted { super::debrief::Outcome::Aborted } else if record.won { super::debrief::Outcome::Success } else { super::debrief::Outcome::Failure };
        let d = super::debrief::Debrief {
            outcome,
            picture: None,
            objectives: record.objectives.iter().map(|o| super::debrief::Objective {
                failed: o.state == OBJECTIVE_FAILED,
                reason: (!o.reason.is_empty()).then(|| o.reason.clone()),
                additional: o.kind == OBJECTIVE_ADDITIONAL,
                ..super::debrief::Objective::new(o.text.clone(), Some(o.state == OBJECTIVE_MET))
            }).collect(),
            mission,
            location,
            date,
            elapsed: crate::results::elapsed_text(record.elapsed.max(0.0) as u16),
            team: record.members.iter().map(|m| super::debrief::Operative {
                name: super::roster_page::plan_name(&m.name),
                health: [super::debrief::Health::Whole, super::debrief::Health::Wounded, super::debrief::Health::Incapacitated, super::debrief::Health::Dead][m.health.min(3) as usize],
                fatigued: m.fatigued,
                team: m.team,
                kills: m.kills,
                hit_percent: m.hit_percent.round() as u32,
                hit_ratio: m.hit_percent,
                fired: m.fired,
                taken: m.taken,
                wounds: m.wounds,
                ..Default::default()
            }).collect(),
            in_game: false,
            shown: true,
            seed: 0,
        };
        self.camp_back = Some((pack, k.record.folder.clone()));
        self.results_view = Some(record.won);
        self.results_row = Some(c.row);
        self.results_difficulty = k.record.difficulty as usize;
        if self.open_debrief(d) {
            if let Some(d) = self.debrief.as_mut() {
                d.shown = true;
            }
            self.log_results();
        } else {
            self.results_view = None;
        }
    }

    /// CONTINUE over the campaign screen: the window closes and the screen shows again
    pub(super) fn camp_close_results(&mut self) {
        let row = self.results_row.take();
        self.results_view = None;
        self.debrief = None;
        self.goto(SCREEN);
        if let Some(at) = row {
            self.camp_load_missions(Some(at));
        }
    }

    /// PRACTICE: the selected mission outside the campaign: everyone healthy and available, nothing
    /// loaded from the campaign's saves and nothing saved to them
    fn camp_practice(&mut self) {
        let Some(c) = self.camp.as_ref() else { return };
        let (Some(k), Some(at)) = (c.selected_campaign().cloned(), c.selected_mission()) else { return };
        if c.rights().practice {
            self.camp_enter_mission(k, at, Entry::Practice, None);
        }
    }

    /// Mission `at` of the pack's list for the campaign: its saved roster, then its planning pages
    /// flagged as a campaign's; a mission with no plan goes to the game as it is
    fn camp_start(&mut self, camp: Campaign, at: usize) {
        self.camp_enter_mission(camp, at, Entry::Campaign, None);
    }

    /// `given`: a plan file to go to action from at once, in place of the planning pages (the launcher's squad)
    fn camp_enter_mission(&mut self, camp: Campaign, at: usize, entry: Entry, given: Option<&Path>) {
        let practice = !matches!(entry, Entry::Campaign);
        let (Some(roots), Some(c)) = (self.camp_roots(), self.camp.as_ref()) else { return };
        let (Some((file, _)), Some(pack)) = (c.list.get(at).cloned(), c.packs.get(c.pack).cloned()) else { return };
        let mut saved = None;
        if !practice {
            let Ok(read) = save::read_sav(&roots, &camp, &file) else {
                eprintln!("PMCOREWIDGET: Couldn't load mission save of {file}");
                return self.goto("main_menu");
            };
            saved = Some(read);
        }
        // A one-shot mission's men start from the kits its record names
        let kits = match &entry {
            Entry::OneShot { file, .. } => crate::gamedata::campaign_list(&self.assets.dp.root, &self.camp.as_ref().and_then(|c| c.packs.get(c.pack).cloned()).unwrap_or_default())
                .and_then(|p| std::fs::read(p).ok()).and_then(|b| super::content::record_kits(&String::from_utf8_lossy(&b), file)),
            _ => None,
        };
        let one_shot = match &entry {
            Entry::OneShot { file, .. } => Some(file.clone()),
            _ => None,
        };
        let (stem, men) = match entry {
            Entry::OneShot { file, men } => (file, men),
            // PRACTICE takes the campaign's eight too
            _ => (Path::new(&file).file_stem().map_or_else(|| file.clone(), |s| s.to_string_lossy().into_owned()), super::roster_page::MOST_ON_ROSTER),
        };
        // The campaign's difficulty is the settings' one, for a campaign mission and for a practice alike; the
        // custom mission screen keeps its own choice. Any value above 1 is HARD.
        let diff = DIFFICULTIES.get(camp.record.difficulty.min(2) as usize).map_or("medium", |d| d.1);
        let difficulty = crate::mission::Difficulty::parse(diff).unwrap_or_default();
        let plan = roots.user.join(&camp.record.folder).join("mileston.pln");
        let (slots, _) = super::roster_page::slots(&self.assets.dp);
        self.camp_saved = saved.as_ref().map(|s| super::roster_page::by_position(&slots, &s.roster));
        self.camp_play = Some(CampPlay { pack, roots, campaign: camp, mission: file, file: saved, practice, one_shot });
        self.planner = None;
        self.roster_ops = std::cell::OnceCell::new();
        let planned = self.enter_planning(&stem, difficulty, (!practice).then_some(plan.as_path()));
        self.roster_limit = men;
        self.record_kits = kits;
        if let Some(given) = given {
            return self.camp_action_from(&stem, difficulty, given);
        }
        if planned {
            return self.goto(PLANNING_PAGES[0]);
        }
        self.effects.push(Effect::Start(vec!["--mission".to_string(), stem, "--difficulty".to_string(), diff.to_string()]));
    }

    /// What a game started from a campaign mission's planning comes back to: the screen on that campaign,
    /// with the mission's file for a campaign mission (a practice has none, so nothing continues from it)
    pub(super) fn camp_return_state(&self) -> String {
        let Some(p) = self.camp_play.as_ref() else { return SCREEN.to_string() };
        if let Some(file) = &p.one_shot {
            return format!("{SCREEN}:one:{}:{}:{file}", p.pack, p.campaign.record.folder);
        }
        let at = format!("{SCREEN}:at:{}:{}", p.pack, p.campaign.record.folder);
        if p.practice { at } else { format!("{at}:{}", p.mission) }
    }

    /// Whether the screen is on the campaign of `pack` whose folder is `folder` (any case)
    pub(super) fn camp_is(&self, pack: &str, folder: &str) -> bool {
        self.camp.as_ref().is_some_and(|c| {
            c.packs.get(c.pack).is_some_and(|p| p.eq_ignore_ascii_case(pack)) && c.selected_campaign().is_some_and(|k| k.record.folder.eq_ignore_ascii_case(folder))
        })
    }

    /// The selected campaign's mission `mission` (a file name) practised, the milestone plan deleted first as PRACTICE
    /// does. The launcher names the mission by its file: whether it can be practised is the rule for its place among
    /// the missions reached in the list's order (the launcher's rows), whatever order the MISSIONS rows' names sort in.
    pub(super) fn camp_practice_of(&mut self, mission: &str) {
        let Some(c) = self.camp.as_ref() else { return };
        let Some(at) = c.list.iter().position(|(m, _)| m.eq_ignore_ascii_case(mission)) else { return };
        let Some(row) = c.rows.iter().position(|(_, a)| *a == at) else { return };
        let mut reached: Vec<usize> = c.rows.iter().map(|(_, a)| *a).collect();
        reached.sort_unstable();
        let place = reached.iter().position(|a| *a == at).unwrap_or(0);
        let ok = save::rights(place, reached.len(), c.list.len(), false).practice;
        let Some(k) = c.selected_campaign().cloned() else { return };
        self.camp_pick_row(MISSIONS_LIST, row);
        if ok {
            self.forget_milestone();
            self.camp_enter_mission(k, at, Entry::Practice, None);
        }
    }

    /// The selected campaign's mission `mission` (a file name) entered as RESUME enters it, then to action from the plan
    /// file `plan` (the launcher's squad) as EXECUTE goes, so the action's start writes the mission's save as ever;
    /// `watch`: started in watch mode, as WATCH MODE ticked on EXECUTE starts it
    pub(super) fn camp_play_from(&mut self, mission: &str, plan: &Path, watch: bool) {
        let Some(c) = self.camp.as_ref() else { return };
        let (Some(k), Some(at)) = (c.selected_campaign().cloned(), c.list.iter().position(|(m, _)| m.eq_ignore_ascii_case(mission))) else { return };
        self.camp_watch = watch;
        self.camp_enter_mission(k, at, Entry::Campaign, Some(plan));
        self.camp_watch = false;
    }

    /// The plan file `given` in place of the one planning loaded, then to action from it; a plan that cannot be read,
    /// or one made for another mission, starts nothing and says why
    fn camp_action_from(&mut self, stem: &str, difficulty: crate::mission::Difficulty, given: &Path) {
        let loaded = crate::plan::planner::Planner::load(stem, difficulty, given).and_then(|p| {
            // The plan names its mission file (its third line): it must be this mission's
            let named = Path::new(&p.plan.mission).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            if named.eq_ignore_ascii_case(stem) { Ok(p) } else { Err(anyhow::anyhow!("{} is a plan of {}, not of {stem}", given.display(), p.plan.mission)) }
        });
        match loaded {
            Ok(loaded) => {
                self.planner = Some(loaded);
                self.plan_worked = None;
                self.plan_replaced();
                // On a planning page, so the game comes back to this campaign mission (`return_state`)
                if self.menus.screen(PLANNING_PAGES[0]).is_some() {
                    self.goto(PLANNING_PAGES[0]);
                }
                self.exec_watch = self.camp_watch;
                self.proceed_to_action();
            }
            Err(e) => self.message = Some(format!("{e:#}")),
        }
    }

    /// The selected campaign's mission `mission` (a file name), planned as RESUME plans it
    pub(super) fn camp_plan(&mut self, mission: &str) {
        let Some(c) = self.camp.as_ref() else { return };
        let (Some(k), Some(at)) = (c.selected_campaign().cloned(), c.list.iter().position(|(m, _)| m.eq_ignore_ascii_case(mission))) else { return };
        self.camp_start(k, at);
    }

    /// CONTINUE on the results of a won campaign mission (`from_shell`: the state the game was started with,
    /// `campaign:at:PACK:FOLDER:MISSION`). The mission's end is applied to the roster (went-last cleared for
    /// everyone and set for the team, each member's fatigue), the mission's save is written again with its
    /// results, each member's wounds, leg wounds and health go into the roster, and the next mission's save is
    /// written; the shell then goes to the next mission's planning. The campaign's last mission goes to the
    /// credits and saves nothing. None when the state is not a campaign mission's, the mission was not won, or
    /// a file is missing.
    pub fn campaign_continue(&self, from_shell: &str) -> Option<String> {
        self.campaign_continue_why(from_shell).ok()
    }

    /// `campaign_continue`, with the reason in words when it saves nothing: every step that can fail says which
    pub fn campaign_continue_why(&self, from_shell: &str) -> Result<String, String> {
        let parts: Vec<&str> = from_shell.split(':').collect();
        let [SCREEN, "at", pack, folder, mission] = parts[..] else { return Err(format!("{from_shell:?} is not a campaign mission's state")) };
        // The results the CONTINUE button closed are kept for this (`continued`)
        let d = self.debrief.as_ref().or(self.continued.as_ref()).ok_or("there are no results to apply")?;
        if d.outcome != super::debrief::Outcome::Success || d.in_game {
            return Err("the mission was not won, or these are a game's status results".to_string());
        }
        let user = self.camp_user_dir().ok_or("no user data folder to save in")?;
        // The last campaign mission won: the credits, nothing saved
        let Some(next) = continue_save(&self.assets.dp.root, &user, pack, folder, mission, d)? else { return Ok("credits:final".to_string()) };
        Ok(format!("{SCREEN}:plan:{pack}:{folder}:{next}"))
    }

    /// The men of the roster who came into the mission `from_shell` names fatigued, by name, as its save
    /// holds them from the action's start. None for a practice, a custom mission or without a save
    pub fn came_tired(&self, from_shell: &str) -> Vec<String> {
        self.came_with(from_shell, |e| e.fatigued)
    }

    /// The same for those who came in with a wound
    pub fn came_wounded(&self, from_shell: &str) -> Vec<String> {
        self.came_with(from_shell, |e| e.wound > 0)
    }

    fn came_with(&self, from_shell: &str, which: impl Fn(&RosterEntry) -> bool) -> Vec<String> {
        let parts: Vec<&str> = from_shell.split(':').collect();
        let [SCREEN, "at", pack, folder, mission] = parts[..] else { return Vec::new() };
        let Some(user) = self.camp_user_dir() else { return Vec::new() };
        let dp = &crate::datapath::DataPath::made_for(&self.assets.dp.root, crate::gamedata::Play::Campaign(pack));
        let roots = SaveRoots::for_pack(&dp.root, pack, &user);
        let Some(campaign) = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder.eq_ignore_ascii_case(folder)) else { return Vec::new() };
        let Ok(file) = save::read_sav(&roots, &campaign, mission) else { return Vec::new() };
        let (slots, _) = super::roster_page::slots(dp);
        let ops = super::roster_page::load(dp);
        slots.iter().zip(&file.roster).filter(|(_, e)| which(e)).filter_map(|(s, _)| super::roster_page::place_name(&ops, s)).collect()
    }

    /// The mission that follows `mission` in `pack`'s campaign list, the one a won mission's CONTINUE goes on
    /// to; none after the campaign's last mission
    pub fn campaign_next(&self, pack: &str, mission: &str) -> Result<Option<String>, String> {
        next_mission(&self.assets.dp.root, pack, mission)
    }

    /// The action starts in a campaign mission: the mission's save is written again with the roster as the
    /// action starts it (the weeks rule and the mission's modifiers applied), and the plan just written is
    /// copied into the campaign's folder. The results the save held stay (a finished campaign's last mission played
    /// again keeps its win until a new one is saved). Whether both were written: when not, the game must not start
    /// (the failure is said)
    pub(super) fn camp_action_start(&mut self, milestone: &Path) -> bool {
        let Some(play) = self.camp_play.clone().filter(|p| !p.practice) else { return true };
        let mods = self.roster_mods.clone().unwrap_or_default();
        if let (Some(file), Some(saved)) = (play.file.as_ref(), self.camp_saved.as_ref()) {
            let (slots, _) = super::roster_page::slots(&self.assets.dp);
            let state = super::roster_page::roster_at_start(self.offered(), &slots, saved, &mods);
            // The save keeps the names it was read with; the state is by place
            let roster = file.roster.iter().zip(state).map(|(was, now)| RosterEntry { name: was.name.clone(), ..now }).collect();
            if let Err(e) = save::write_sav(&play.roots, &play.campaign, &play.mission, &SaveFile { roster, ..file.clone() }) {
                self.message = Some(format!("could not save the campaign mission: {e}"));
                return false;
            }
        }
        let folder = play.roots.user.join(&play.campaign.record.folder);
        if let Err(e) = std::fs::create_dir_all(&folder).and_then(|()| std::fs::copy(milestone, folder.join("mileston.pln")).and_then(|_| crate::plan::orders_file::carry(milestone, &folder.join("mileston.pln")))) {
            self.message = Some(format!("could not keep the plan in the campaign: {e}"));
            return false;
        }
        true
    }

    // ------------------------------------------------------------------ drawing

    /// Whether a widget is one of this screen's difficulty radios
    pub(super) fn camp_radio(&self, w: &Widget) -> bool {
        self.camp_own(w) && w.kind.is_button() && RADIO.contains(&w.id)
    }

    /// A difficulty radio: its picture's frame (dark 3; held down 1; else checked 1, unchecked 0) one line
    /// down in its button, its label 19 in; the label's colour is the dark one (the normal halved), the
    /// held one (pressed), the lit one under the pointer, the checked one (pressed). A focus moved by the pad
    /// or keys leaves the word as it is and outlines it, as the planning screens outline their focused row
    pub(super) fn draw_camp_radio(&self, out: &mut Vec<Draw>, i: usize, w: &Widget, active: bool) {
        let (x, y) = (w.x as f32, w.y as f32);
        let dark = self.disabled(w);
        let held = active && self.pressed == Some(i) && contains(rect_of(w, &self.assets, &self.tables), self.pointer);
        let lit = active && !self.steered && contains(rect_of(w, &self.assets, &self.tables), self.pointer);
        let checked = self.camp_checked(w);
        let frame = if dark { 3 } else if held || checked { 1 } else { 0 };
        if let Some(b) = &w.bitmap {
            let box_h = self.assets.bitmap_size(b).map_or(RADIO_BOX, |(_, h)| (h / w.frames.max(1)) as f32);
            let drop = ((w.h as f32 - box_h) / 2.0).floor();
            out.push(Draw::Bitmap { name: b.clone(), frame, frames: w.frames, x, y: y + drop, src: None, size: None, alpha: 1.0 });
        }
        let font = w.font.as_deref().unwrap_or("IMPACT14_A");
        let colour = if dark {
            self.tables.colour(w.colour_normal.as_deref()).map(|c| c >> 1)
        } else if held {
            self.tables.colour(w.colour_pressed.as_deref())
        } else if lit {
            self.tables.colour(w.colour_highlighted.as_deref())
        } else if checked {
            self.tables.colour(w.colour_pressed.as_deref())
        } else {
            self.tables.colour(w.colour_normal.as_deref())
        };
        let ty = y + ((w.h as f32 - self.assets.text_height(font)) / 2.0).round();
        let text = self.text_of(w);
        self.text(out, font, w.char_gap, &text, x + RADIO_LABEL_AT, ty, colour);
        if active && !dark && self.steered && self.focus == Some(i) {
            let size = [self.assets.text_width(font, w.char_gap, &text), self.assets.text_height(font)];
            out.push(Draw::Outline { rect: [x + RADIO_LABEL_AT, ty, size[0], size[1]], colour: self.tables.colour(Some("RCS_PMK_LIST_TITLE_TEXT")) });
        }
    }

    /// The pictures and the labels, under the widgets
    pub(super) fn draw_camp_under(&self, out: &mut Vec<Draw>) {
        let Some(c) = self.camp.as_ref() else { return };
        let naming = c.naming.is_some();
        let pic = |out: &mut Vec<Draw>, (name, x, y): (&str, f32, f32)| self.bitmap(out, name, 0, 1, x, y);
        let placed = self.camp_placed();
        self.bitmap(out, BACKGROUND, 0, 1, 0.0, 0.0);
        if placed {
            let at = |name: &'static str, role: &str| {
                let (x, y) = self.camp_place(role, (0.0, 0.0));
                (name, x, y)
            };
            pic(out, at("sp_camp_list", "frame"));
            pic(out, if naming { at("sp_newcamp_dialogue", "dialogue") } else { at("sp_image_box", "box") });
        } else {
            pic(out, GAME_FRAME);
            pic(out, CAMPAIGN_FRAME);
            pic(out, if naming { NAME_DIALOGUE } else { IMAGE_BOX });
        }
        let t = &self.tables;
        let title = self.camp_word("single_player");
        // the shadow stands as far from the face on either game's page
        let face = self.camp_place("title", TITLE_AT);
        let shadow = (face.0 + TITLE_SHADOW.0 - TITLE_AT.0, face.1 + TITLE_SHADOW.1 - TITLE_AT.1);
        self.text(out, "IMPACT24_A", Some(TITLE_GAP), &title, shadow.0, shadow.1, t.colour(Some("RSC_SP_TITLE_TWO")));
        self.text(out, "IMPACT24_A", Some(TITLE_GAP), &title, face.0, face.1, t.colour(Some("RSC_SP_TITLE_ONE")));
        let centred = |out: &mut Vec<Draw>, font: &str, gap: Option<usize>, text: &str, at: (f32, f32), colour: &str| {
            let (w, h) = (self.assets.text_width(font, gap, text), self.assets.text_height(font));
            self.text(out, font, gap, text, (at.0 - (w / 2.0).floor()).round(), (at.1 - (h / 2.0).floor()).round(), t.colour(Some(colour)));
        };
        // a game without packs has no GAME list, and no header for one
        if self.menus.screen(SCREEN).is_some_and(|s| s.texts.contains_key("mods")) {
            centred(out, "IMPACT14_A", Some(HEADER_GAP), &self.camp_word("mods"), GAME_HEADER, "RSC_SP_HEADER_ONE");
        }
        centred(out, "IMPACT14_A", Some(HEADER_GAP), &self.camp_word("campaign"), self.camp_place("header", CAMPAIGN_HEADER), "RSC_SP_HEADER_ONE");
        if naming {
            let label = self.camp_place("name_label", NAME_LABEL);
            self.text(out, "OCRB12", None, &self.camp_word("campaign_name"), label.0, label.1, t.colour(Some("RSC_SP_CAMPAIGN_TEXT")));
        } else {
            centred(out, "OCRB12", None, &self.camp_word("missions"), self.camp_place("missions", MISSIONS_HEADER), "RSC_SP_HEADER_TWO");
        }
    }

    /// The name box, over its dialogue, and the haze under a question
    pub(super) fn draw_camp_over(&self, out: &mut Vec<Draw>) {
        let Some(n) = self.camp.as_ref().and_then(|c| c.naming.as_ref()) else { return };
        let Some(w) = self.menus.screen(SCREEN).and_then(|s| s.widgets.iter().find(|w| w.kind == Kind::EditBox && w.id == NAME_BOX)) else { return };
        let (x, y) = (w.x as f32, w.y as f32);
        if let Some(b) = &w.bitmap {
            self.bitmap(out, b, 0, 1, x, y);
        }
        let (font, colour) = ("OCRB12", self.tables.colour(Some("RSC_SP_EDIT_LIST")));
        let (ox, oy) = (x + NAME_TEXT_AT.0, y + NAME_TEXT_AT.1);
        // The text keeps its last characters in view: the part that fits the box's text area
        let mut shown: &str = &n.name;
        while self.assets.text_width(font, None, shown) > NAME_TEXT_WIDTH && !shown.is_empty() {
            let mut it = shown.chars();
            it.next();
            shown = it.as_str();
        }
        out.push(Draw::Clip(Some([ox, y, NAME_TEXT_WIDTH, w.h as f32])));
        self.text(out, font, None, shown, ox, oy, colour);
        // The caret blinks while the box has the keys
        if self.prompt.is_none() && ((self.screen_time * 1000.0 / CARET_FLIP_MS) as u32) % 2 == 0 {
            let cx = ox + self.assets.text_width(font, None, shown);
            out.push(Draw::Fill { rect: [cx, oy + 1.0, 1.0, self.assets.text_height(font)], colour });
        }
        out.push(Draw::Clip(None));
    }

    /// The question over the screen dims the whole display with the haze
    pub(super) fn draw_camp_haze(&self, out: &mut Vec<Draw>) {
        let (hw, hh) = self.assets.bitmap_size("haze").filter(|(a, b)| *a > 0 && *b > 0).unwrap_or((64, 64));
        let mut y = 0.0;
        while y < GRID[1] {
            let mut x = 0.0;
            while x < GRID[0] {
                out.push(Draw::Bitmap { name: "haze".into(), frame: 0, frames: 1, x, y, src: Some([0.0, 0.0, (GRID[0] - x).min(hw as f32), (GRID[1] - y).min(hh as f32)]), size: None, alpha: 1.0 });
                x += hw as f32;
            }
            y += hh as f32;
        }
    }

    pub(super) fn camp_asking(&self) -> bool {
        self.screen == SCREEN && self.prompt.as_ref().is_some_and(|p| p.then == DELETE || p.then == TAKEN)
    }
}

/// What a member of the team brings out of the mission, for the roster and the saved results: the place in
/// the roster of the first entry with his name (none when no entry has it), the wounds and leg wounds that
/// CONTINUE adds, and his health state after the wound tests
struct Outcome {
    place: Option<usize>,
    wounds: u32,
    leg_wounds: u32,
    health: u32,
    member: usize,
}

/// The mission that follows `mission` in `pack`'s campaign list (the install at `root`), the one a won mission's
/// CONTINUE goes on to; none after the campaign's last mission
pub fn next_mission(root: &Path, pack: &str, mission: &str) -> Result<Option<String>, String> {
    let dp = &crate::datapath::DataPath::made_for(root, crate::gamedata::Play::Campaign(pack));
    let lst = crate::gamedata::campaign_list(&dp.root, pack).ok_or_else(|| format!("no mission/mission.lst of {pack}"))?;
    let bytes = std::fs::read(&lst).map_err(|e| format!("cannot read {}: {e}", lst.display()))?;
    let list = content::campaign_missions(&String::from_utf8_lossy(&bytes));
    let at = list.iter().position(|(m, _)| m.eq_ignore_ascii_case(mission)).ok_or_else(|| format!("{mission} is not in {}", lst.display()))?;
    Ok(list.get(at + 1).map(|(m, _)| m.clone()))
}

/// The launcher's CONTINUE save: `continue_save`, only when the mission that follows `mission` in the list now is
/// `next`, the one the results named; else nothing is written
pub fn continue_save_to(root: &Path, user: &Path, pack: &str, folder: &str, mission: &str, d: &super::debrief::Debrief, next: &str) -> Result<(), String> {
    match save_continued(root, user, pack, folder, mission, d, Some(next))? {
        Some(_) => Ok(()),
        None => Err(format!("{mission} is now the campaign's last mission")),
    }
}

/// CONTINUE after the won campaign mission `mission` of `folder` in `pack` (the install at `root`, the player's saves
/// under `user`), from its results `d`: the mission's save keeps the results, each member's wounds, leg wounds and
/// health go into the roster, and the next mission's save is written. Its name, or none at the campaign's end
/// (nothing saved). The reason in words when it saves nothing
pub fn continue_save(root: &Path, user: &Path, pack: &str, folder: &str, mission: &str, d: &super::debrief::Debrief) -> Result<Option<String>, String> {
    save_continued(root, user, pack, folder, mission, d, None)
}

/// `continue_save`; with `expect`, only when the next mission is that one
fn save_continued(root: &Path, user: &Path, pack: &str, folder: &str, mission: &str, d: &super::debrief::Debrief, expect: Option<&str>) -> Result<Option<String>, String> {
    // The pack's own set of mods, as the campaign screen searched it when the mission was planned
    let dp = &crate::datapath::DataPath::made_for(root, crate::gamedata::Play::Campaign(pack));
    let roots = SaveRoots::for_pack(&dp.root, pack, user);
    // The last campaign mission won: nothing saved
    let Some(next) = next_mission(root, pack, mission)? else { return Ok(None) };
    let next = next.as_str();
    if let Some(e) = expect.filter(|e| !e.eq_ignore_ascii_case(next)) {
        return Err(format!("the campaign list now goes on to {next}, not {e}"));
    }
    let campaign = save::list_campaigns(&roots).into_iter().find(|k| k.record.folder.eq_ignore_ascii_case(folder)).ok_or_else(|| format!("no campaign {folder} under {}", roots.user.display()))?;
    let file = save::read_sav(&roots, &campaign, mission).map_err(|e| format!("cannot read the save of {mission}: {e}"))?;
    let (slots, _) = super::roster_page::slots(dp);
    let ops = super::roster_page::load(dp);
    let names: Vec<Option<String>> = slots.iter().map(|s| super::roster_page::place_name(&ops, s)).collect();
    let mut roster = file.roster.clone();
    let outcomes = member_outcomes(&roster, &slots, &ops, &names, d);
    end_of_mission(&mut roster, &outcomes, &d.team.iter().map(|m| m.fatigued).collect::<Vec<_>>());
    let results = results_record(d, &outcomes);
    let own = SaveFile { roster: roster.clone(), results: Some(results.to_bytes()), ..file.clone() };
    for o in &outcomes {
        if let Some(k) = o.place {
            roster[k].add_result(o.health, o.wounds, o.leg_wounds);
        }
    }
    let made = SaveFile { mission: next.to_ascii_uppercase(), roster, results: None, ..file };
    // The next mission's save first: when it cannot be written nothing has changed and the mission is not continued.
    // When the mission's own save then cannot be written, the next one written is taken away again (unless it was
    // there before), so the campaign is as it was.
    let had_next = save::read_sav(&roots, &campaign, next).is_ok();
    save::write_sav(&roots, &campaign, next, &made).map_err(|e| format!("cannot write the save of {next}: {e}"))?;
    if let Err(e) = save::write_sav(&roots, &campaign, mission, &own) {
        if !had_next {
            let _ = save::remove_sav(&roots, &campaign, next);
        }
        return Err(format!("cannot write the save of {mission}: {e}"));
    }
    Ok(Some(next.to_string()))
}


/// Whether a roster place's actor file is the one of a man in the results, with or without its ending
fn same_file(place: &str, actor: &str) -> bool {
    Path::new(place).with_extension("").as_os_str().eq_ignore_ascii_case(Path::new(actor).with_extension(""))
}

/// Each member of the results against the roster: the first entry of his actor file and name, else the first of
/// his name, however each is written, takes him. His wounds are the mission's, one more when the entry already carried a wound; ten
/// make him dead and as many as his actor file's stamina allows make him incapacitated.
fn member_outcomes(roster: &[RosterEntry], slots: &[super::roster_page::Slot], ops: &[super::roster_page::Operative], names: &[Option<String>], d: &super::debrief::Debrief) -> Vec<Outcome> {
    d.team.iter().enumerate().map(|(member, m)| {
        let named = |&k: &usize| names.get(k).and_then(Option::as_deref).is_some_and(|n| crate::sim::squad::same_man(n, &m.name));
        let filed = |&k: &usize| m.actor.as_deref().is_some_and(|a| slots.get(k).is_some_and(|s| !s.reserve && same_file(&s.file, a)));
        let place = (0..roster.len()).find(|k| named(k) && filed(k)).or_else(|| (0..roster.len()).find(named));
        let carried = place.is_some_and(|k| roster[k].wound > 0);
        let wounds = m.wounds + u32::from(carried);
        let mut health = health_state(m.health);
        let limit = place.and_then(|k| slots.get(k)).and_then(|s| ops.iter().find(|o| o.actor.eq_ignore_ascii_case(&s.file))).and_then(|o| o.stats[super::roster_page::STAMINA_AT]);
        if wounds >= crate::gfcm::MOST_WOUNDS {
            health = 3;
        } else if let Some(stamina) = limit {
            if wounds >= crate::gfcm::wound_limit(stamina as i32, true) {
                health = 2;
            }
        }
        Outcome { place, wounds, leg_wounds: m.leg_wounds, health, member }
    }).collect()
}

/// The mission's end in the roster: went-last is cleared for every entry, then set for each member, whose
/// entry takes the fatigue the results rolled
fn end_of_mission(roster: &mut [RosterEntry], outcomes: &[Outcome], fatigued: &[bool]) {
    roster.iter_mut().for_each(|e| e.went_last = false);
    for o in outcomes {
        if let Some(e) = o.place.and_then(|k| roster.get_mut(k)) {
            e.went_last = true;
            e.fatigued = fatigued.get(o.member).copied().unwrap_or(false);
        }
    }
}

/// The mission's results as a save keeps them: each member with his wounds, and every objective, primary and
/// additional, with its state and a failed one's reason
fn results_record(d: &super::debrief::Debrief, outcomes: &[Outcome]) -> save::Results {
    let members = d.team.iter().zip(outcomes).map(|(m, o)| {
        save::ResultMember {
            name: actor_name(&m.name),
            face: m.face.as_ref().map(|f| format!("{f}.bmp")).unwrap_or_default(),
            designation: DESIGNATION.to_string(),
            byte_24: NO_PLAYER_VALUE,
            health: o.health,
            wounds: o.wounds,
            fired: m.fired,
            taken: m.taken,
            hit_percent: m.hit_percent as f32,
            kills: m.kills,
            word_44: 0,
            byte_48: 0,
            byte_49: 0,
            fatigued: m.fatigued,
            team: m.team,
            word_5c: u32::MAX,
        }
    }).collect();
    let objectives = d.objectives.iter().map(|o| {
        let (state, reason) = match (o.met, o.failed) {
            (Some(true), _) => (OBJECTIVE_MET, String::new()),
            (_, true) => (OBJECTIVE_FAILED, o.reason.clone().unwrap_or_default()),
            _ => (OBJECTIVE_OPEN, String::new()),
        };
        save::ResultObjective { reason, text: o.text.clone(), state, kind: if o.additional { OBJECTIVE_ADDITIONAL } else { OBJECTIVE_PRIMARY } }
    }).collect();
    save::Results { won: d.outcome == super::debrief::Outcome::Success, aborted: d.outcome == super::debrief::Outcome::Aborted, elapsed: elapsed_seconds(&d.elapsed), word_8: 0, members, objectives }
}

/// The results' member fields the files show the same in every shipped save: the designation, the byte that is
/// 250 when no network game gives a value; and an objective's states and kinds
const DESIGNATION: &str = "[ No Designation ]";
const NO_PLAYER_VALUE: u8 = 250;
const OBJECTIVE_MET: u32 = 1;
const OBJECTIVE_OPEN: u32 = 0;
const OBJECTIVE_FAILED: u32 = 2;
const OBJECTIVE_PRIMARY: u32 = 1;
const OBJECTIVE_ADDITIONAL: u32 = 2;

/// A plan's name `Last, First` as the actor file writes it, `First Last`
fn actor_name(plan: &str) -> String {
    match plan.split_once(", ") {
        Some((last, first)) => format!("{first} {last}"),
        None => plan.to_string(),
    }
}

/// The seconds of a time as the results show it, `H:MM:SS`
fn elapsed_seconds(text: &str) -> f32 {
    text.split(':').filter_map(|p| p.parse::<f32>().ok()).fold(0.0, |acc, p| acc * 60.0 + p)
}

/// An operative's health in the save: 0 healthy, 1 wounded, 2 incapacitated, 3 dead
fn health_state(h: super::debrief::Health) -> u32 {
    use super::debrief::Health;
    match h {
        Health::Whole => 0,
        Health::Wounded => 1,
        Health::Incapacitated => 2,
        Health::Dead => 3,
    }
}

/// A saved roster applied to the operatives the roster page offers: each operative's saved health,
/// wound, fatigue, whether he went on the last mission and whether he is available. The save is by
/// place in the roster: `roster_page::by_position` has given each entry the file name of its place,
/// and the operative of that file (a reserve's places together) takes the state.
pub fn apply_saved(ops: &mut [super::roster_page::Operative], saved: &[RosterEntry]) {
    for o in ops.iter_mut() {
        let mut mine = saved.iter().filter(|e| e.name.eq_ignore_ascii_case(&o.actor));
        let Some(first) = mine.next() else { continue };
        o.health = first.health.min(3) as u8;
        o.wound = first.wound;
        o.fatigued = first.fatigued;
        o.went_before = first.went_last;
        // A reserve is always offered; another man is while he is available
        o.hidden = !o.reserve && !first.available;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_roster_place_has_the_actor_file_of_the_results() {
        for (place, actor, same) in [("arnavisf.act", "arnavisf.act", true), ("ARNAVISF.ACT", "arnavisf", true), ("arnavisf", "Arnavisf.act", true), ("chavez.act", "chavez2.act", false)] {
            assert_eq!(super::same_file(place, actor), same, "{place} {actor}");
        }
    }
}
