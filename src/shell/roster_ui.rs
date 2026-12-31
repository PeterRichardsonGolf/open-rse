//! The ROSTER and TEAM pages as the shell shows and drives them: the page's lists, buttons, tiles
//! and rows, the pointer, the focus and the keys, and the drawing. What the pages change, and the
//! rules, are in `roster_page.rs`.

use super::kit_page::{self, Catalogue};
use super::brief_pages::most_top;
use super::roster_page::*;
use super::{Dir, Draw, Kind, Spot, Widget};
use crate::plan::Member;

/// The colour keys the pages' text takes
const LIT: &str = "RCS_PMK_LIST_TITLE_TEXT";
const BASE: &str = "RSC_PMR_BASE_EXCELLENT";
const SUMMARY: &str = "RSC_PMR_SUMMARY_TEXT";
const FONT: &str = "OCRB10";
/// The text of the HISTORY and MEDICAL tabs (measured on the original's screens: the
/// grey of the stats' labels), the box they are in, where the medical values start (14 characters
/// in), and how many dashes its rule has
const TEXT: &str = "RSC_PMR_STAT_LABEL_TEXT";
const HISTORY_BOX: i64 = 25;
const MEDICAL_VALUE_X: f32 = 112.0;
/// How wide the history's lines wrap: measured on the original's screen (its longest line is 238 wide, and a word that
/// would make another about 241 wide went to the next line); the exact rule is not known
const HISTORY_WRAP: f32 = 238.0;
pub(crate) const MEDICAL_DASHES: usize = 30;

impl super::Shell {
    /// The roster the planning pages lay out for the plan being made: the setting's, or a larger plan's own
    /// (`roster_page::roster_room_of`)
    pub(super) fn plan_room(&self) -> usize {
        self.planner.as_ref().map_or_else(|| self.roster_add_room(), |p| roster_room_of(&p.plan, self.roster_limit))
    }

    /// The most members ADD fills the roster to: the mission's limit, or four teams of a larger team size
    pub(super) fn roster_add_room(&self) -> usize {
        roster_cap(crate::plan::team_size(), self.roster_limit)
    }

    /// The team size the planning pages show for the plan being made: the setting's, or a larger team of the plan's
    pub(super) fn plan_size(&self) -> usize {
        self.planner.as_ref().map_or_else(crate::plan::team_size, |p| crate::plan::size_for(&p.plan))
    }

    /// The operatives the game offers, read from the actor files when first wanted
    pub(super) fn offered(&self) -> &Vec<Operative> {
        self.roster_ops.get_or_init(|| {
            let mut ops = load(&self.assets.dp);
            start_state(&mut ops, self.camp_saved.as_deref(), self.roster_mods.as_ref());
            ops
        })
    }

    /// The five headings' words, which an operative's speciality in capitals is matched against
    fn headings(&self) -> Vec<String> {
        SPECIALTIES.iter().map(|(k, _)| self.tables.text(k)).collect()
    }

    fn rows(&self) -> Vec<ListRow> {
        list_rows(self.offered(), &self.headings())
    }

    pub(super) fn plan_members(&self) -> &[Member] {
        self.planner.as_ref().map_or(&[], |p| p.plan.members.as_slice())
    }

    /// The ROSTER page, or the TEAM page, in front with nothing over it
    pub(super) fn roster_active(&self) -> bool {
        self.screen == "planning_roster" && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none()
    }

    pub(super) fn team_active(&self) -> bool {
        self.screen == "planning_team" && self.options.is_none() && self.prompt.is_none() && self.choice.is_none() && self.message.is_none()
    }

    pub(super) fn plan_page_active(&self) -> bool {
        self.roster_active() || self.team_active()
    }

    /// The operative the roster page has selected, kept within the list
    fn roster_op(&self) -> Option<&Operative> {
        let ops = self.offered();
        ops.get(self.roster_sel.min(ops.len().saturating_sub(1)))
    }

    /// The member whose portrait tile is picked: REMOVE is on offer for him
    pub(super) fn roster_member(&self) -> Option<usize> {
        self.roster_tile.filter(|n| *n < self.plan_members().len())
    }

    /// The member the team page has picked: in the left list, else in a team's box
    pub fn team_pick(&self) -> Option<usize> {
        let n = self.plan_members().len().min(self.plan_room());
        self.team_left.or(self.team_box).filter(|k| *k < n)
    }

    // ------------------------------------------------------------------ the roster list

    pub(super) fn roster_list_texts(&self) -> Vec<String> {
        let (ops, plan) = (self.offered(), self.planner.as_ref().map(|p| &p.plan));
        self.rows().into_iter().map(|r| match r {
            ListRow::Heading(key) => self.tables.text(key),
            ListRow::Operative(k) => {
                let on = plan.is_some_and(|p| !ops[k].reserve && on_roster(p, &ops[k]).is_some());
                format!("{}{}", ops[k].name, if on { "*" } else { "" })
            }
        }).collect()
    }

    /// How far line `n` of the list stands in: the operatives, under their headings
    pub(super) fn roster_row_indent(&self, n: usize) -> f32 {
        if matches!(self.rows().get(n), Some(ListRow::Operative(_))) { 7.0 } else { 0.0 }
    }

    /// The colour of the frames round the portrait, the health line and the flag: the shown man's health
    pub(super) fn roster_frame_colour(&self, w: &Widget) -> Option<&'static str> {
        if self.screen != "planning_roster" || self.options.is_some() || !matches!((w.x, w.y, w.w), (184, 42 | 268 | 304, 147)) {
            return None;
        }
        let health = ["RSC_PMR_HEALTH_HEALTHY", "RSC_PMR_HEALTH_WOUNDED", "RSC_PMR_HEALTH_INCAPACITATED", "RSC_PMR_HEALTH_DEAD"];
        health.get(usize::from(self.roster_op()?.health)).copied()
    }

    /// The line of the list the selected operative is on
    pub(super) fn roster_list_pick(&self) -> usize {
        let sel = self.roster_sel.min(self.offered().len().saturating_sub(1));
        self.rows().iter().position(|r| *r == ListRow::Operative(sel)).unwrap_or(0)
    }

    /// A line of the list picked: an operative is selected, a heading is not
    pub(super) fn roster_list_pick_at(&mut self, at: usize) {
        if let Some(ListRow::Operative(k)) = self.rows().get(at).copied() {
            self.roster_sel = k;
            self.roster_tile = None;
            self.roster_add_lit = false;
        }
    }

    /// Up and down in the list go to the next operative, over the headings
    pub(super) fn roster_list_step(&mut self, by: i32) -> bool {
        let rows = self.rows();
        let mut at = self.roster_list_pick() as i32;
        loop {
            at += by;
            match usize::try_from(at).ok().and_then(|a| rows.get(a)) {
                Some(ListRow::Operative(k)) => {
                    self.roster_sel = *k;
                    self.roster_tile = None;
                    self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
                    self.keep_selection_visible();
                    return true;
                }
                Some(ListRow::Heading(_)) => {}
                None => return false,
            }
        }
    }

    /// The row of the strip of lights a line takes: a heading's grey, a ready operative's green
    pub(super) fn roster_row_icon(&self, n: usize) -> u32 {
        match self.rows().get(n) {
            Some(ListRow::Operative(_)) => 1,
            _ => 0,
        }
    }

    /// The colour of a line of the roster list: a heading's as the list's, an operative's by his
    /// state (added or barred, else his health), lit while picked
    pub(super) fn roster_row_colour(&self, widget: usize, n: usize, lit: bool) -> Option<super::Rgb> {
        if self.screen != "planning_roster" || self.widgets().get(widget).is_none_or(|w| w.id != 24) {
            return None;
        }
        let Some(ListRow::Operative(k)) = self.rows().get(n).copied() else { return None };
        let op = &self.offered()[k];
        let on = self.planner.as_ref().is_some_and(|p| row_added(&p.plan, op));
        let state = ["HEALTHY", "WOUNDED", "INCAPACITATED", "DEAD"][usize::from(op.health.min(3))];
        let key = match (on, lit) {
            (true, true) => "RSC_PMR_LIST_ADDED_HIGHLIGHTED".to_string(),
            // A man already picked: his health colour's dim one
            (true, false) => format!("RSC_PMR_HEALTH_{state}_DISABLED"),
            (false, true) => format!("RSC_PMR_HEALTH_{state}_HIGHLIGHTED"),
            (false, false) => format!("RSC_PMR_HEALTH_{state}"),
        };
        Some(self.tables.colour(Some(&key)))
    }

    // ------------------------------------------------------------------ doing

    /// The page's buttons by id
    pub(super) fn roster_action(&mut self, id: i64) {
        match id {
            11 => self.roster_add(),
            12 => self.roster_remove(),
            13..=15 => {
                self.roster_tab = (id - 13) as usize;
                self.effects.push(super::Effect::Sound("i_cat.wav".to_string()));
            }
            _ => {}
        }
    }

    /// The game type whose kit files a new member's kit is read from: the custom mission's; the
    /// types with no kit names (lone wolf, terrorist hunt) have none
    fn kit_type(&self) -> Option<String> {
        super::content::mission_types().get(self.cm_type).map(|t| t.ext.clone()).filter(|e| matches!(e.as_str(), "asl" | "hrc" | "def" | "rcn"))
    }

    /// The kit file a man of `specialty` starts from: the mission record's own, else the picked type's set
    pub(super) fn roster_kit_name(&self, specialty: &str) -> Option<String> {
        match &self.record_kits {
            Some(kits) => Some(kits[specialty_index(specialty)].clone()),
            None => self.kit_type().map(|t| kit_file(&t, specialty)),
        }
    }

    /// Whether ADD works on the picked row: he can be added, and a place is free
    pub(super) fn roster_can_add(&self) -> bool {
        let (Some(op), Some(p)) = (self.roster_op(), self.planner.as_ref()) else { return false };
        self.roster_tile.is_none() && can_add(&p.plan, op)
    }

    /// ADD: the picked row's operative goes onto the roster's first free place, and the list's pick
    /// moves to the next row (a reserve's row stays addable and the pick stays)
    pub(super) fn roster_add(&mut self) {
        let sel = self.roster_sel.min(self.offered().len().saturating_sub(1));
        let Some(op) = self.offered().get(sel).cloned() else { return };
        let kit = self.roster_kit_name(&op.specialty).and_then(|name| self.assets.dp.find(&format!("kit/{name}"))).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).to_string());
        let room = self.roster_add_room();
        let cat = self.kit_cat.get_or_init(|| Catalogue::load(&self.assets.dp));
        let Some(plan) = self.planner.as_mut().map(|p| &mut p.plan) else { return };
        let ops = self.roster_ops.get().map_or(&[][..], |v| v.as_slice());
        if !add_to_roster_up_to(plan, ops, sel, kit.as_deref(), cat, &self.tables, room) {
            return;
        }
        if !op.reserve {
            self.roster_list_step(1);
        }
    }

    /// REMOVE: the picked tile's member goes off the roster, and his row gets back its state
    pub(super) fn roster_remove(&mut self) {
        let Some(at) = self.roster_member() else { return };
        let Some(plan) = self.planner.as_mut().map(|p| &mut p.plan) else { return };
        remove_from_roster(plan, at);
        let n = plan.members.len();
        let shift = |v: &mut Option<usize>| *v = v.and_then(|k| if k == at { None } else { Some(if k > at { k - 1 } else { k }) });
        (shift(&mut self.team_left), shift(&mut self.team_box));
        self.roster_tile = None;
        self.kit_selected = self.kit_selected.min(n.saturating_sub(1));
        // The button turned into ADD (they are one place): the focus follows
        if self.focus.is_some_and(|f| self.widgets().get(f).is_some_and(|w| matches!(w.id, 11 | 12))) {
            self.focus = self.widgets().iter().position(|w| w.kind == Kind::TextButton && w.id == 11 && !self.disabled(w));
        }
    }

    /// A team's ADD: with a member picked in the left list (on no team), he goes last into the
    /// team's first free place and the list picks the next member on no team; with none picked, the
    /// member picked in another team's box moves here. Does nothing when the team is full.
    pub(super) fn team_add(&mut self, team: usize) {
        let Some(plan) = self.planner.as_mut().map(|p| &mut p.plan) else { return };
        if let Some(k) = self.team_left {
            if plan.members.get(k).is_some_and(|m| !(0..TEAMS as i32).contains(&m.team)) && add_to_team(plan, k, team) {
                self.team_left = next_unassigned(plan);
            }
        } else if let Some(k) = self.team_box {
            add_to_team(plan, k, team);
        }
    }

    /// A team's PROMOTE: the member picked in its box goes up one place
    pub(super) fn team_promote(&mut self, team: usize) {
        let (Some(plan), Some(k)) = (self.planner.as_mut().map(|p| &mut p.plan), self.team_box) else { return };
        if plan.members.get(k).is_some_and(|m| m.team == team as i32) {
            promote(plan, k);
        }
    }

    pub(super) fn team_action(&mut self, id: i64) {
        match id {
            11..=14 => self.team_add((id - 11) as usize),
            15..=18 => self.team_promote((id - 15) as usize),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ what shows and what works

    /// The roster page shows ADD while a list row is picked, REMOVE once a portrait tile is; the
    /// three buttons at the foot's left have nothing to do on these pages and are not shown
    pub(super) fn plan_visible(&self, w: &Widget) -> bool {
        if self.options.is_some() || !matches!(self.screen.as_str(), "planning_roster" | "planning_team") {
            return true;
        }
        if w.kind == Kind::Button && (2..=4).contains(&w.id) {
            return false;
        }
        // The stats' bars' frames belong to the STATS tab
        if self.screen == "planning_roster" && w.kind == Kind::Frame && w.x == 500 && w.w == 101 && self.roster_tab != 0 {
            return false;
        }
        if self.screen == "planning_roster" && w.kind == Kind::TextButton {
            match w.id {
                11 => return self.roster_tile.is_none(),
                12 => return self.roster_tile.is_some(),
                _ => {}
            }
        }
        true
    }

    /// A button that cannot be used now is dimmed and takes no focus: ADD for an operative who
    /// cannot be added, REMOVE with no tile picked. The team page's buttons are never dimmed.
    pub(super) fn plan_disabled(&self, w: &Widget) -> bool {
        if self.options.is_some() || !matches!(w.kind, Kind::Button | Kind::TextButton) {
            return false;
        }
        match (self.screen.as_str(), w.id) {
            // The three buttons at the foot's left are plain on a page that does not use them
            ("planning_execute", 2..=4) => w.bitmap.as_deref() == Some("pmw_default_btn"),
            // ADD is lit as the page opens, whoever is picked; after a pick in the list, when the man can be added
            ("planning_roster", 11) => !self.roster_add_lit && !self.roster_can_add(),
            ("planning_roster", 12) => self.roster_member().is_none(),
            _ => false,
        }
    }

    /// The roster's panel under the tabs: the stats' rows, the history's box, or the medical's, each
    /// its own file (the page's one bitmap widget names the first)
    pub(super) fn plan_bitmap(&self, name: &str) -> Option<String> {
        if self.screen != "planning_roster" || self.options.is_some() || name != "pmw_roster_stats_bg" {
            return None;
        }
        ["pmw_roster_history_bg", "pmw_roster_medical_bg"].get(self.roster_tab.checked_sub(1)?).map(|s| s.to_string())
    }

    /// The right arrow of a page is red while the page's next is blocked
    pub(super) fn plan_arrow_art(&self, w: &Widget) -> Option<String> {
        (w.bitmap.as_deref() == Some("pmw_plan_rightarrow_g") && self.page_blocked()).then(|| "pmw_plan_rightarrow_r".to_string())
    }

    /// The words of the pages' labels and buttons, which the extractor keeps no key for: told apart
    /// by where they sit
    pub(super) fn plan_text(&self, w: &Widget) -> Option<String> {
        let t = |k: &str| self.tables.text(k);
        match (self.screen.as_str(), w.kind) {
            ("planning_roster", Kind::Label) => {
                let op = self.roster_op();
                if (w.x, w.y) == (248, 430) {
                    return Some(t("PMRW_TITLE"));
                }
                if (w.x, w.y) == (185, 269) {
                    return op.map(|o| t(["OPS_HEALTH_READY", "OPS_HEALTH_WOUNDED", "OPS_HEALTH_INCAPACITATED", "OPS_HEALTH_DEAD"][usize::from(o.health.min(3))]));
                }
                if w.x == 338 && (43..=163).contains(&w.y) {
                    return ["OPS_NAME", "OPS_IDENTIFICATION", "OPS_NATIONALITY", "OPS_SPECIALTY", "OPS_BASE_UNIT"].get(((w.y - 43) / 30) as usize).map(|k| t(k));
                }
                if w.x == 436 && (43..=163).contains(&w.y) {
                    let o = op?;
                    return [&o.name, &o.id, &o.nationality, &o.specialty, &o.dob].get(((w.y - 43) / 30) as usize).map(|s| s.to_string());
                }
                if self.roster_tab == 0 && (218..=380).contains(&w.y) && (w.x == 349 || w.x == 467) {
                    let k = ((w.y - 218) / 18) as usize;
                    return if w.x == 349 { STATS.get(k).map(|(key, _)| t(key)) } else { shown_stats(op?).get(k).copied().flatten().map(|v| v.to_string()) };
                }
                None
            }
            ("planning_roster", Kind::TextButton) => match w.id {
                11 => Some(t("PMRW_ADD")),
                12 => Some(t("PMRW_REMOVE")),
                13 => Some(t("PMRW_STATS")),
                14 => Some(t("PMRW_HISTORY")),
                15 => Some(t("PMRW_MEDICAL")),
                _ => None,
            },
            ("planning_execute", Kind::Label) => match (w.x, w.y) {
                (248, 430) => Some(t("PMEW_TITLE")),
                (37, 43) => Some(t("PMEW_MISSION_DETAILS")),
                // The mission's name, place, and date with time, a line each
                (30, y @ (68 | 86 | 104)) => self.exec_details().0.get(match y { 68 => 0, 86 => 1, _ => 2 }).cloned(),
                _ => None,
            },
            ("planning_execute", Kind::TextButton) => {
                let plan = &self.planner.as_ref()?.plan;
                match w.id {
                    super::plan_pages::WATCH_ID => Some(t("PMEW_WATCH_MODE")),
                    12..=15 => Some(super::plan_pages::counts(plan, (w.id - super::plan_pages::CODES_ID) as usize).0.to_string()),
                    16..=19 => Some(super::plan_pages::counts(plan, (w.id - super::plan_pages::POINTS_ID) as usize).1.to_string()),
                    _ => None,
                }
            }
            ("planning_plan", Kind::Label) => ((w.x, w.y) == (248, 430)).then(|| t("PMPW_TITLE")),
            ("planning_team", Kind::Label) => match (w.x, w.y) {
                (248, 430) => Some(t("PMTW_TITLE")),
                (43, 43) => Some(t("PMTW_LIST_TITLE")),
                _ => None,
            },
            ("planning_team", Kind::TextButton) => match w.id {
                11..=14 => Some(t("PMTW_ADD")),
                15..=18 => Some(t("PMTW_PROMOTE")),
                _ => None,
            },
            _ => None,
        }
    }

    /// The roster and plan pages' title labels come from the extractor without their frames, art and
    /// colour: shown as the other pages' titles are (the green frame, the title's colour, centred)
    pub(super) fn plan_label_fix(&self, w: &Widget) -> Option<Widget> {
        let fixed = (matches!(self.screen.as_str(), "planning_roster" | "planning_plan") && self.options.is_none() && w.kind == Kind::Label && (w.x, w.y) == (248, 430))
            .then(|| Widget { bitmap: Some("pmw_titleTBB".to_string()), frames: 2, colour: Some("RSC_PMC_TEXT_PLAN_TITLE_1".to_string()), style: 4, ..w.clone() });
        let shown = fixed.as_ref().unwrap_or(w);
        // While the page's forward is blocked, its title is the red frame and colour
        if self.page_blocked() && shown.kind == Kind::Label && shown.bitmap.as_deref() == Some("pmw_titleTBB") {
            return Some(Widget { frame: 1, colour: Some("RSC_PMC_TEXT_PLAN_TITLE_2".to_string()), ..shown.clone() });
        }
        fixed
    }

    /// The page's forward is blocked: no operative on ROSTER, a man on no team on TEAM, a team with no point on PLAN
    pub(super) fn page_blocked(&self) -> bool {
        let Some(plan) = self.planner.as_ref().filter(|_| self.options.is_none()).map(|p| &p.plan) else { return false };
        match self.screen.as_str() {
            "planning_roster" => !roster_next(plan),
            "planning_team" => !team_next(plan),
            "planning_plan" => !super::plan_map_ui::plan_next(plan),
            _ => false,
        }
    }

    /// The font of a text button of these pages
    pub(super) fn plan_font(&self, w: &Widget) -> &'static str {
        match (self.screen.as_str(), w.id) {
            // The roster page's ADD, REMOVE and tabs; the team page's ADD and PROMOTE
            ("planning_roster", 11 | 12) => "OCRB12",
            ("planning_roster", 13..=15) => "IMPACT14_A",
            ("planning_team", 11..=18) => "IMPACT12",
            // The brief and category buttons: the bold face
            ("planning_briefing" | "planning_intel", 11..=15) => "IMPACT14_A",
            // EXECUTE's WATCH MODE the same, the teams' counters smaller
            ("planning_execute", 11) => "IMPACT14_A",
            ("planning_execute", 12..=19) => "IMPACT12",
            _ => "DEFAULT",
        }
    }

    /// Whether a tab of the roster page is the open one
    pub(super) fn plan_toggled(&self, w: &Widget) -> Option<bool> {
        if let Some(on) = self.plan_map_toggled(w) {
            return Some(on);
        }
        if self.screen == "planning_execute" && w.kind == Kind::TextButton && w.id == super::plan_pages::WATCH_ID {
            return Some(self.exec_watch);
        }
        (self.screen == "planning_roster" && w.kind == Kind::TextButton && (13..=15).contains(&w.id)).then(|| self.roster_tab == (w.id - 13) as usize)
    }

    // ------------------------------------------------------------------ pointer, focus and keys

    /// The tile, row or member under a point
    fn plan_target_at(&self, at: [f32; 2]) -> Option<Target> {
        let plan = &self.planner.as_ref()?.plan;
        if self.screen == "planning_roster" {
            return tile_at_of(at, plan.members.len(), self.plan_room()).map(Target::Tile);
        }
        if let Some(i) = member_at_of(at, plan, self.plan_size()) {
            return Some(Target::Member(i));
        }
        row_at_of(at, plan.members.len(), self.plan_room()).map(Target::Row)
    }

    /// Make a target's operative the selected one
    fn plan_select(&mut self, t: Target) {
        match t {
            Target::Tile(n) => {
                if let Some(k) = self.plan_members().get(n).and_then(|m| operative_of(self.offered(), m)) {
                    self.roster_sel = k;
                }
                self.roster_tile = Some(n);
            }
            Target::Row(i) => self.team_left = Some(i),
            Target::Member(i) => self.team_box = Some(i),
        }
    }

    /// The pointer over a tile or a row lights it
    pub(super) fn plan_hover(&mut self, at: [f32; 2]) {
        if let Some(t) = self.plan_target_at(at) {
            self.plan_focus = Some(t);
            self.focus = None;
        }
    }

    /// A press on the page: on a tile, a row or a member selects him. True when it was on one
    pub(super) fn plan_click(&mut self) -> bool {
        let Some(t) = self.plan_target_at(self.pointer) else { return false };
        self.plan_focus = Some(t);
        self.focus = None;
        self.plan_select(t);
        self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
        true
    }

    /// The arrows and the stick: in the roster list up and down go along it; otherwise the focus
    /// goes to the nearest of the page's buttons, tiles, rows and members that way
    pub(super) fn plan_nav(&mut self, dir: Dir) {
        if let Some(f) = self.focus {
            if matches!(dir, Dir::Up | Dir::Down) && self.widgets().get(f).is_some_and(|w| w.kind == Kind::List) && self.move_in_list(f, if dir == Dir::Up { -1 } else { 1 }) {
                return;
            }
        }
        // (the focus coming onto the list picks its row: see below)
        let cap = self.plan_room();
        let n = self.plan_members().len().min(cap);
        let size = self.plan_size();
        let mut spots: Vec<(Option<usize>, Option<Target>, [f32; 4])> = self.focusable().into_iter().map(|(i, r)| (Some(i), None, r)).collect();
        if self.screen == "planning_roster" {
            spots.extend((0..n).map(|k| (None, Some(Target::Tile(k)), tile_rect_of(k, cap))));
        } else if let Some(plan) = self.planner.as_ref().map(|p| &p.plan) {
            spots.extend((0..n).map(|k| (None, Some(Target::Row(k)), row_rect_of(k, cap))));
            for team in 0..TEAMS {
                spots.extend(team_members(plan, team).into_iter().enumerate().map(|(k, i)| (None, Some(Target::Member(i)), member_rect_of(team, k, size))));
            }
        }
        let here = spots.iter().position(|(w, t, _)| (w.is_some() && *w == self.focus) || (t.is_some() && *t == self.plan_focus));
        let list: Vec<Spot> = spots.iter().map(|(_, _, r)| Spot { x: r[0], y: r[1], w: r[2], h: r[3] }).collect();
        let to = match here {
            Some(k) => super::nav::step(&list, k, dir),
            None => spots.iter().position(|(w, t, _)| w.is_some() || t.is_some()),
        };
        let Some((w, t, _)) = to.map(|k| spots[k].clone()) else { return };
        self.focus = w;
        self.plan_focus = t;
        if let Some(t) = t {
            self.plan_select(t);
        } else if self.screen == "planning_roster" && w.is_some_and(|f| self.widgets().get(f).is_some_and(|x| x.kind == Kind::List)) {
            self.roster_tile = None;
        }
    }

    /// Confirm on the page: a tile, row or member is already selected; the roster list's line is
    /// added or removed as the ADD or REMOVE button does. False for any other widget
    pub(super) fn plan_confirm(&mut self) -> bool {
        if self.plan_focus.is_some() && self.focus.is_none() {
            return true;
        }
        let Some(f) = self.focus else { return false };
        if self.screen == "planning_roster" && self.widgets().get(f).is_some_and(|w| w.kind == Kind::List && w.id == 24) {
            self.effects.push(super::Effect::Sound("I_Select.wav".to_string()));
            self.roster_add();
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ drawing

    /// The window's grid, under everything: the PDA's tile from the window's corner
    pub(super) fn draw_plan_grid(&self, out: &mut Vec<Draw>) {
        let Some(r) = self.widgets().iter().find(|w| w.kind == Kind::Rect && w.w > 0 && w.h > 0) else { return };
        let (tw, th) = self.assets.bitmap_size("pda_grid_blue").filter(|(w, h)| *w > 0 && *h > 0).map_or((10.0, 10.0), |(w, h)| (w as f32, h as f32));
        let mut y = 0.0;
        while y < r.h as f32 {
            let mut x = 0.0;
            while x < r.w as f32 {
                let (w, h) = ((r.w as f32 - x).min(tw), (r.h as f32 - y).min(th));
                out.push(Draw::Bitmap { name: "pda_grid_blue".into(), frame: 0, frames: 1, x: r.x as f32 + x, y: r.y as f32 + y, src: Some([0.0, 0.0, w, h]), size: None, alpha: 1.0 });
                x += tw;
            }
            y += th;
        }
    }

    /// The boxes with no grid in them: BRIEFING's and INTEL's objectives, mission name and text, and the five
    /// particulars' labels and values on ROSTER
    pub(super) fn draw_box_fills(&self, out: &mut Vec<Draw>) {
        let (key, rects): (&str, Vec<[f32; 4]>) = match self.screen.as_str() {
            "planning_briefing" => ("RSC_PMB_RECT_FILL", vec![[185.0, 42.0, 219.0, 70.0], [414.0, 42.0, 200.0, 70.0], [185.0, 297.0, 429.0, 92.0]]),
            "planning_intel" => ("RSC_PMI_RECT_FILL", vec![[185.0, 42.0, 219.0, 70.0], [414.0, 42.0, 200.0, 70.0], [185.0, 297.0, 429.0, 92.0]]),
            "planning_roster" => ("RSC_PMB_RECT_FILL", self.particulars().map(|w| [w.x as f32, w.y as f32, w.w as f32, w.h as f32]).collect()),
            _ => return,
        };
        let colour = self.tables.colour(Some(key));
        out.extend(rects.into_iter().map(|rect| Draw::Fill { rect, colour }));
    }

    /// ROSTER's labels and values of the shown man's particulars
    fn particulars(&self) -> impl Iterator<Item = &Widget> {
        self.widgets().iter().filter(|w| w.kind == Kind::Label && w.y < 170 && ((w.x == 338 && w.w == 92) || (w.x == 436 && w.w == 180)))
    }

    fn outline_of(&self, out: &mut Vec<Draw>, rect: [f32; 4], colour: &str) {
        out.push(Draw::Outline { rect, colour: self.tables.colour(Some(colour)) });
    }

    /// The team boxes, under the page's buttons: each team's outline in its colour and its box
    /// (header, a row for each member, foot)
    pub(super) fn draw_team_under(&self, out: &mut Vec<Draw>) {
        let Some(plan) = self.planner.as_ref().map(|p| &p.plan) else { return };
        for team in 0..TEAMS {
            self.outline_of(out, quadrant(team), TEAM_COLOURS[team]);
            let n = team_members(plan, team).len();
            let [x, y] = box_origin(team);
            // Teams larger than the original's (the team_size setting) share the four rows' height:
            // the rows' art, four rows at most, drawn as tall as their rows
            let size = self.plan_size();
            let row = if size > MOST_ON_TEAM { box_row(size) } else { BOX_ROW };
            // The list picture: its head and the rows in use (stretched for more than four), then its own foot
            let list = format!("pmw_team_list_{}", ["b", "r", "g", "d"][team]);
            let part = |src: [f32; 4], y: f32, size: Option<[f32; 2]>| Draw::Bitmap { name: list.clone(), frame: 0, frames: 1, x, y, src: Some(src), size, alpha: 1.0 };
            let foot = y + BOX_HEAD + row * n as f32;
            if size > MOST_ON_TEAM && n > 0 {
                out.push(part([0.0, 0.0, BOX_WIDTH, BOX_HEAD], y, None));
                out.push(part([0.0, BOX_HEAD, BOX_WIDTH, BOX_ROW * n.min(MOST_ON_TEAM) as f32], y + BOX_HEAD, Some([BOX_WIDTH, row * n as f32])));
            } else {
                out.push(part([0.0, 0.0, BOX_WIDTH, foot - y], y, None));
            }
            let bottom = BOX_HEAD + BOX_ROW * MOST_ON_TEAM as f32;
            out.push(part([0.0, bottom, BOX_WIDTH, BOX_FOOT], foot, None));
        }
    }

    fn text_in(&self, out: &mut Vec<Draw>, font: &str, text: &str, x: f32, y: f32, colour: super::Rgb) {
        let h = self.assets.text_height(font);
        self.text(out, font, None, text, x, (y - h / 2.0).round(), colour);
    }

    /// The members' rows and the team names, over the boxes; the roster on the left
    pub(super) fn draw_team_over(&self, out: &mut Vec<Draw>) {
        let Some(plan) = self.planner.as_ref().map(|p| &p.plan) else { return };
        let rows = kit_page::roster(plan, self.kit_catalogue(), &self.tables);
        let t = &self.tables;
        // The roster, on the left, each row's picture, portrait and lines by its state: on a team, picked, else
        // plain. A roster larger than the eight (the team_size setting) shares their height, each row its name alone
        let cap = self.plan_room();
        let full = row_scale(cap) == 1.0;
        for (n, row) in rows.iter().enumerate().take(cap) {
            let [x, y, _, h] = kit_page::row_rect_of(n, cap);
            let on = plan.members.get(n).is_some_and(|m| (0..TEAMS as i32).contains(&m.team));
            let (frame, face, state) = match () {
                _ if on => (3, 1, "_DISABLED"),
                _ if self.team_left == Some(n) => (1, 2, "_HIGHLIGHTED"),
                _ => (0, 0, ""),
            };
            let colour = |line: usize| t.colour(Some(&format!("RSC_ACTORSW_TEXT_{line}{state}")));
            self.bitmap_scaled(out, "kit_roster_select2", frame, 4, x, y, h / kit_page::ROW_SIZE[1]);
            if !full {
                self.text_in(out, FONT, &row.name, x + 46.0, y + h / 2.0, colour(1));
                continue;
            }
            if let Some(p) = &row.portrait {
                self.bitmap(out, p, face, 3, x + 7.0, y + 2.0);
            }
            for (k, line) in [&row.name, &row.primary, &row.uniform].into_iter().enumerate() {
                self.text_in(out, FONT, line, x + 46.0, y + 5.0 + 12.0 * k as f32, colour(k + 1));
            }
        }
        // The teams
        for team in 0..TEAMS {
            let [bx, by] = box_origin(team);
            let name = t.text(TEAM_KEYS[team]);
            let w = self.assets.text_width("IMPACT14_A", None, &name);
            self.text_in(out, "IMPACT14_A", &name, (bx + 57.0 + (42.0 - w) / 2.0).round(), by + 12.0, t.colour(Some(TEAM_COLOURS[team])));
            // The teams' rows are the team's own picture, the picked one lit
            let size = self.plan_size().max(MOST_ON_TEAM);
            for (k, i) in team_members(plan, team).into_iter().enumerate() {
                let [x, y, _, h] = member_rect_of(team, k, size);
                let Some(m) = plan.members.get(i) else { continue };
                let picked = self.team_box == Some(i);
                self.draw_member_row(out, m, team, [x, y], picked, h, if picked { 2 } else { 0 });
            }
        }
        // A row on a team shows no pick, so the pad's and keys' focus on it has an outline
        if let Some(Target::Row(n)) = self.plan_focus.filter(|_| self.steered) {
            if plan.members.get(n).is_some_and(|m| (0..TEAMS as i32).contains(&m.team)) {
                let [x, y, w, h] = kit_page::row_rect_of(n, cap);
                self.outline_of(out, [x, y, w, h], LIT);
            }
        }
    }

    /// The roster page, over its art: the mission roster's portraits, the selected operative's
    /// portrait and flag, and his statistics' bars
    pub(super) fn draw_roster_over(&self, out: &mut Vec<Draw>) {
        let members = self.plan_members();
        let t = &self.tables;
        let sel = self.roster_member();
        // A roster larger than the eight (the team_size setting): smaller tiles in the eight's
        // area (`tile_rect_of`), the face as much smaller, no letters under it
        let cap = self.plan_room();
        let s = tile_scale(cap);
        for n in 0..cap {
            let [x, y, w, _] = tile_rect_of(n, cap);
            self.outline_of(out, [x, y, w, 33.0 * s], BASE);
            self.outline_of(out, [x, y + 34.0 * s, w, 12.0 * s], BASE);
            let Some(m) = members.get(n) else { continue };
            let face = stem(&m.face);
            if !face.is_empty() {
                self.bitmap_scaled(out, &face, 0, 3, x + s, y + s, s);
            }
            if s == 1.0 {
                let name = short_name(&m.name);
                let tw = self.assets.text_width(FONT, None, &name);
                self.text_in(out, FONT, &name, (x + (w - tw) / 2.0).round(), y + 40.0, t.colour(Some(SUMMARY)));
            }
            if sel == Some(n) || self.plan_focus == Some(Target::Tile(n)) {
                self.outline_of(out, [x - 1.0, y - 1.0, w + 2.0, 49.0 * s], LIT);
            }
        }
        // The boxes round the operative's particulars, the labels' and the values' own rectangles
        for w in self.particulars() {
            self.outline_of(out, [w.x as f32, w.y as f32, w.w as f32, w.h as f32], "RSC_PMC_TEXT_ROSTER_TITLE");
        }
        if let Some(op) = self.roster_op() {
            for (name, x, y) in [(&op.headshot, 187.0, 44.0), (&op.flag, 185.0, 306.0)] {
                if self.assets.bitmap_size(name).is_some() {
                    self.bitmap(out, name, 0, 1, x, y);
                }
            }
            // The frames again, whole, over the pictures
            for w in self.widgets().iter().filter(|w| w.kind == Kind::Frame) {
                if let Some(colour) = self.roster_frame_colour(w) {
                    self.outline_of(out, [w.x as f32, w.y as f32, w.w as f32, w.h as f32], colour);
                }
            }
            // The bars: a grey base bar as long as the file's number, and over it the coloured one of
            // the number the page shows (lowered by wounds and fatigue), each its band's colour from
            // dark at its start to full at its end
            self.draw_roster_box(out, op);
            if self.roster_tab == 0 {
                let shown = shown_stats(op);
                for (k, v) in op.stats.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let y = 219.0 + 18.0 * k as f32;
                    self.draw_bar(out, "RSC_PMR_BASE", *v, y);
                    self.draw_bar(out, "RSC_PMR_STAT", shown[k].unwrap_or(0), y);
                }
            }
        }
    }

    /// A bar of `value` units at the stats column: its band's colour key (`<prefix>_<BAND>`), from
    /// the key's `_LOW` at the left end to the key at the right
    fn draw_bar(&self, out: &mut Vec<Draw>, prefix: &str, value: u32, y: f32) {
        let value = value.min(100);
        let band = band(value);
        let (low, full) = (self.tables.colour(Some(&format!("{prefix}_{band}_LOW"))), self.tables.colour(Some(&format!("{prefix}_{band}"))));
        for i in 0..value {
            let t = i as f32 / value as f32;
            let c = [0, 1, 2].map(|k| (f32::from(low[k]) + (f32::from(full[k]) - f32::from(low[k])) * t).round() as u8);
            out.push(Draw::Fill { rect: [500.0 + i as f32, y, 1.0, 12.0], colour: c });
        }
    }

    /// The box the HISTORY and MEDICAL tabs show their text in (the page's second list)
    fn roster_box(&self) -> Option<&Widget> {
        self.widgets().iter().find(|w| w.kind == Kind::List && w.id == HISTORY_BOX)
    }

    /// The selected operative's biography as the box's rows
    fn history_rows(&self) -> Vec<String> {
        let (Some(_), Some(op)) = (self.roster_box(), self.roster_op()) else { return Vec::new() };
        self.wrap_lines(FONT, &bio_text(&op.bio), HISTORY_WRAP)
    }

    /// The history's first row: where it was scrolled to for this operative, else the top
    fn history_top(&self) -> usize {
        let (sel, tab, top) = self.roster_top;
        if (sel, tab) == (self.roster_sel, self.roster_tab) { top } else { 0 }
    }

    /// How far the history scrolls: the first row from which the rest fits
    fn history_most(&self, w: &Widget) -> usize {
        most_top(&vec![self.assets.text_height(FONT); self.history_rows().len()], Self::area_of(w))
    }

    fn history_scroll(&mut self, by: f32) {
        let Some(w) = self.roster_box().cloned() else { return };
        let top = self.history_top();
        let top = if by > 0.0 { top.saturating_sub(1) } else { (top + 1).min(self.history_most(&w)) };
        self.roster_top = (self.roster_sel, self.roster_tab, top);
    }

    /// The history box's bar: on the HISTORY tab, when its rows do not all fit
    pub(super) fn history_bar(&self) -> Option<super::scrollbar::Spec> {
        if !self.roster_active() || self.roster_tab != 1 {
            return None;
        }
        let w = self.roster_box()?;
        let h = vec![self.assets.text_height(FONT); self.history_rows().len()];
        self.box_bar(super::scrollbar::Key::History, w, &h, self.history_top())
    }

    /// The wheel over the history's box scrolls it
    pub(super) fn roster_wheel(&mut self, by: f32) -> bool {
        let Some(w) = self.roster_box().filter(|_| self.roster_tab == 1) else { return false };
        if !super::contains([w.x as f32, w.y as f32, w.w as f32, w.h as f32], self.pointer) {
            return false;
        }
        self.history_scroll(by);
        true
    }

    /// The HISTORY tab's text, and the MEDICAL tab's rows, in the box under the tabs
    fn draw_roster_box(&self, out: &mut Vec<Draw>, op: &Operative) {
        let Some(w) = self.roster_box() else { return };
        let colour = self.tables.colour(Some(TEXT));
        match self.roster_tab {
            1 => {
                let rows: Vec<(&str, String, [u8; 3])> = self.history_rows().into_iter().map(|s| (FONT, s, colour)).collect();
                self.draw_rows(out, w, &rows, self.history_top());
            }
            2 => {
                let t = &self.tables;
                let words = ["OPS_DOB", "OPS_HEIGHT", "OPS_WEIGHT", "OPS_HAIR", "OPS_EYES", "OPS_GENDER"].map(|k| t.text(k));
                // The health word shows for a healthy man; the other states' words are not known
                let health = if op.health == 0 { t.text("OPS_HEALTH_READY") } else { String::new() };
                let (x, y) = (w.x as f32 + w.list_text_inset.first().copied().unwrap_or(0) as f32, w.y as f32 + w.list_text_inset.get(1).copied().unwrap_or(0) as f32);
                let h = self.assets.text_height(FONT);
                for (n, (label, value)) in medical_rows(op, [&words[0], &words[1], &words[2], &words[3], &words[4], &words[5]], &"-".repeat(MEDICAL_DASHES), &health).iter().enumerate() {
                    self.text(out, FONT, None, label, x, y + h * n as f32, colour);
                    self.text(out, FONT, None, value, x + MEDICAL_VALUE_X, y + h * n as f32, colour);
                }
            }
            _ => {}
        }
    }

    /// The line over the foot of the page: what the control under the pointer or the focus does,
    /// else what is still to do
    pub(super) fn draw_plan_help(&self, out: &mut Vec<Draw>) {
        let roster = self.screen == "planning_roster";
        let pre = if roster { "PMRW" } else { "PMTW" };
        let focused = self.focus.and_then(|f| self.widgets().get(f)).filter(|w| w.kind.is_button()).map(|w| w.id);
        let key = match (focused, roster) {
            (Some(0), _) => Some(format!("{pre}_LEFT")),
            (Some(1), _) => Some(format!("{pre}_RIGHT")),
            (Some(5), _) => Some(format!("{pre}_LOAD_SAVE")),
            (Some(6), _) => Some(format!("{pre}_HELP")),
            (Some(7), _) => Some(format!("{pre}_SELECTION")),
            (Some(11), true) => Some("PMRW_ADD_HELP".to_string()),
            (Some(12), true) => Some("PMRW_REMOVE_HELP".to_string()),
            (Some(13), true) => Some("PMRW_STATS_HELP".to_string()),
            (Some(14), true) => Some("PMRW_HISTORY_HELP".to_string()),
            (Some(15), true) => Some("PMRW_MEDICAL_HELP".to_string()),
            (Some(11..=14), false) => Some("PMTW_ADD_HELP".to_string()),
            (Some(15..=18), false) => Some("PMTW_PROMOTE_HELP".to_string()),
            _ => None,
        };
        let Some(key) = key else { return };
        let h = self.assets.text_height(FONT);
        let text = self.clipped(FONT, &self.tables.text(&key), 585.0);
        self.text(out, FONT, None, &text, 28.0, (400.0 + (15.0 - h) / 2.0).round(), self.tables.colour(Some("RSC_HT_TEXT_NORMAL")));
    }
}
