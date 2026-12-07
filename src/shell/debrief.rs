//! The end of a mission as the original shows it: the debriefing's picture, then the RESULTS window
//! (a PDA: the outcome, the objectives, the mission's data, the team's numbers and its buttons), and
//! its selection window. The same window shows in a game for the quick menu's STATUS DISPLAY.

use super::*;

/// How the mission ended
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure,
    Aborted,
}

/// One operative's numbers for the mission
#[derive(Clone, Debug, PartialEq)]
pub struct Operative {
    pub name: String,
    /// Health left, 0 to 100
    pub health: u32,
    pub kills: u32,
    pub hit_percent: u32,
    pub fired: u32,
    pub taken: u32,
}

/// What the results show
#[derive(Clone, Debug, PartialEq)]
pub struct Debrief {
    pub outcome: Outcome,
    /// The debriefing's picture (the level's own, won or failed), when there is one
    pub picture: Option<String>,
    /// Each objective and how it stands: met, failed, or not known yet
    pub objectives: Vec<(String, Option<bool>)>,
    pub mission: String,
    pub location: String,
    pub date: String,
    pub elapsed: String,
    pub team: Vec<Operative>,
    /// Shown in a game (STATUS DISPLAY): over the game, and Esc or CONTINUE goes back to it
    pub in_game: bool,
    /// The window is up (a won mission's picture shows alone first)
    pub shown: bool,
}

/// The selection window over the results
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub items: Vec<String>,
    pub widgets: Vec<Widget>,
}

/// How long a won mission's picture shows alone before the results come up, unless a key, a
/// button or a click brings them sooner (our reading of the debriefing's timer)
pub const PICTURE_ALONE: f32 = 15.0;

/// The selection window's CANCEL button
const CHOICE_CANCEL: i64 = 5;

/// The team's table on the results' first page: where its heading, its column titles and its rows
/// sit (an approximation: no retail picture of this page yet)
const TEAM_TOP: f32 = 50.0;
const TEAM_HEAD: f32 = 86.0;
const TEAM_ROW: f32 = 16.0;
const TEAM_COLUMNS: [(&str, f32); 6] = [("SPSSW_NAME", 37.0), ("SPSSW_HEALTH", 215.0), ("SPSSW_KILLS", 290.0), ("SPSSW_HIT_PERCENTAGE", 345.0), ("SPSSW_ROUNDS_FIRED", 455.0), ("SPSSW_ROUNDS_TAKEN", 535.0)];

impl Shell {
    /// A text of the results window by its name (`success`, `label_1`...): its string-table key
    fn results_text(&self, name: &str) -> Option<String> {
        self.menus.screen("results").and_then(|s| s.texts.get(name).cloned())
    }

    /// The mission is over (or STATUS DISPLAY asks): the results. False without them in the menus.
    pub fn open_debrief(&mut self, d: Debrief) -> bool {
        if self.menus.screen("results").is_none() {
            return false;
        }
        self.message = None;
        self.options = None;
        self.prompt = None;
        self.choice = None;
        self.game_options = false;
        self.screen = "results".to_string();
        self.screen_time = 0.0;
        self.focus = None;
        self.pressed = None;
        // A won mission's picture shows alone first; a lost one's results come at once
        let shown = d.in_game || d.outcome != Outcome::Success;
        self.placed = self.results_widgets(&d);
        self.debrief = Some(Debrief { shown, ..d });
        true
    }

    /// The window's widgets with their texts: its labels in the order it makes them (the page's
    /// name, the outcome, the four data names, their four values)
    fn results_widgets(&self, d: &Debrief) -> Vec<Widget> {
        let Some(s) = self.menus.screen("results") else { return Vec::new() };
        let key = |n: &str| self.results_text(n);
        let outcome = if d.in_game {
            key("game_in_progress")
        } else {
            key(match d.outcome {
                Outcome::Success => "success",
                Outcome::Failure => "failure",
                Outcome::Aborted => "aborted",
            })
        };
        let values = [&d.mission, &d.location, &d.date, &d.elapsed];
        let mut texts: Vec<Option<String>> = vec![key("title"), outcome, key("label_1"), key("label_2"), key("label_3"), key("label_4")];
        texts.extend(values.iter().map(|v| Some(format!("@{v}"))));
        let mut labels = texts.into_iter();
        s.widgets.iter().cloned().map(|mut w| {
            if w.kind == Kind::Label {
                w.text_key = labels.next().flatten();
            }
            w
        }).collect()
    }

    /// The results are up (not the picture alone)
    pub fn results_shown(&self) -> bool {
        self.debrief.as_ref().is_some_and(|d| d.shown)
    }

    /// A key, a button or a click over the picture alone brings the results
    pub(super) fn reveal_results(&mut self) -> bool {
        match self.debrief.as_mut() {
            Some(d) if !d.shown && self.screen == "results" => {
                d.shown = true;
                true
            }
            _ => false,
        }
    }

    pub(super) fn tick_results(&mut self) {
        if self.screen == "results" && self.screen_time >= PICTURE_ALONE {
            self.reveal_results();
        }
    }

    /// Escape over the results: back to the game in a game, on otherwise (our choice: the
    /// debriefing's own handling of it is not known)
    pub(super) fn results_back(&mut self) {
        if self.choice.take().is_some() {
            self.focus = None;
            return;
        }
        self.results_action_named("continue");
    }

    /// A button of the results, by its id
    pub(super) fn results_action(&mut self, id: i64) {
        let flow = self.menus.screen("results").and_then(|s| s.flow.get(&id)).cloned().unwrap_or_default();
        self.results_action_named(&flow);
    }

    fn results_action_named(&mut self, flow: &str) {
        let in_game = self.debrief.as_ref().is_some_and(|d| d.in_game);
        let success = self.debrief.as_ref().is_some_and(|d| d.outcome == Outcome::Success);
        match flow.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["open", list] => self.open_choice(list),
            ["continue"] if in_game => self.close_quick_menu(),
            ["continue"] => {
                self.leave_quick_menu();
                self.effects.push(Effect::Continue);
            }
            // A replay cannot be watched straight after a won mission: the window says so
            ["view_replay"] if success => {
                let key = self.results_text("status_prompt").unwrap_or_default();
                self.open_prompt(&key, "ok");
            }
            ["view_replay"] | ["save_replay"] => self.message = Some(format!("{}: NOT IN THIS BUILD YET", flow.replace('_', " ").to_uppercase())),
            // The page buttons do nothing the results' handler knows of
            _ => {}
        }
    }

    fn open_choice(&mut self, list: &str) {
        let items = self.menus.screen("results").and_then(|s| s.lists.get(list).cloned()).unwrap_or_default();
        let (mut widgets, _) = self.place("select");
        widgets.retain(|w| !w.kind.is_button() || w.id == CHOICE_CANCEL || (w.id >= 0 && (w.id as usize) < items.len()));
        for w in widgets.iter_mut().filter(|w| w.kind.is_button() && w.id != CHOICE_CANCEL) {
            w.text_key = items.get(w.id as usize).cloned();
        }
        self.choice = Some(Choice { items, widgets });
        self.focus = None;
        self.pressed = None;
    }

    /// A choice of the selection window
    pub(super) fn choice_action(&mut self, id: i64) {
        let Some(c) = self.choice.take() else { return };
        self.focus = None;
        let Some(item) = (id != CHOICE_CANCEL).then(|| c.items.get(id as usize).cloned()).flatten() else { return };
        match item.as_str() {
            "EGSW_RETRY_ACTION" => {
                self.leave_quick_menu();
                self.effects.push(Effect::Retry);
            }
            "EGSW_MAIN" => {
                let key = self.results_text("prompt_main_menu").unwrap_or_default();
                self.open_prompt(&key, "main_menu");
            }
            "EGSW_EXIT" => {
                let key = self.results_text("prompt_exit").unwrap_or_default();
                self.open_prompt(&key, "quit");
            }
            // RETRY PLAN goes to the planning, which this engine does not have yet
            other => self.message = Some(format!("{}: NOT IN THIS BUILD YET", self.tables.text(other))),
        }
    }

    /// The results over the debriefing's picture, or the picture alone
    pub(super) fn draw_results(&self, out: &mut Vec<Draw>) {
        let Some(d) = &self.debrief else { return };
        if !d.in_game {
            out.push(Draw::Fill { rect: self.view, colour: [0, 0, 0] });
            if let Some(p) = &d.picture {
                self.bitmap(out, p, 0, 1, 0.0, 0.0);
            }
        }
        if !d.shown {
            return;
        }
        let active = self.choice.is_none() && self.prompt.is_none();
        self.draw_widgets(out, &self.placed, false, active);
        let t = &self.tables;
        let label = t.colour(Some("RSC_EGSW_DATA_LABEL_TEXT"));
        let value = t.colour(Some("RSC_EGSW_DATA_VALUE_TEXT"));
        // The objectives, a line each, in their list's box
        if let Some(list) = self.placed.iter().find(|w| w.kind == Kind::List) {
            let colour = t.colour(Some(list.list_colours.first().map_or("RSC_EGSW_MISSION_OBJECTIVES", String::as_str)));
            let font = list.font.as_deref().unwrap_or("OCRB10");
            let h = self.assets.text_height(font);
            let state = |s: Option<bool>| self.results_text(match s { Some(true) => "obj_success", Some(false) => "obj_failure", None => "obj_unknown" }).map(|k| t.text(&k)).unwrap_or_default();
            for (n, (text, s)) in d.objectives.iter().enumerate().take((list.h.max(1) as f32 / h).floor() as usize) {
                self.text(out, font, None, &format!("{text}: {}", state(*s)), list.x as f32 + 4.0, list.y as f32 + 2.0 + h * n as f32, colour);
            }
        }
        // The team's numbers
        if let Some(k) = self.results_text("team_stats") {
            self.text(out, "IMPACT14_A", Some(1), &t.text(&k), 37.0, TEAM_TOP, label);
        }
        for (key, x) in TEAM_COLUMNS {
            self.text(out, "OCRB10", None, &t.text(key), x, TEAM_HEAD, label);
        }
        for (n, o) in d.team.iter().enumerate() {
            let y = TEAM_HEAD + TEAM_ROW * (n as f32 + 1.0);
            let cells = [o.name.clone(), format!("{}%", o.health), o.kills.to_string(), format!("{}%", o.hit_percent), o.fired.to_string(), o.taken.to_string()];
            for ((_, x), cell) in TEAM_COLUMNS.iter().zip(cells) {
                self.text(out, "OCRB10", None, &cell, *x, y, value);
            }
        }
        // The help line: what the button under the pointer or the focus does
        let help = self.focus.filter(|_| active).and_then(|f| self.placed.get(f)).and_then(|w| w.help_key.clone().zip(Some(w.help_rect.clone())));
        if let Some((key, rect)) = help {
            let text = t.text(&key);
            if let [x, y, w, h] = rect.as_slice() {
                let tw = self.assets.text_width("OCRB10", None, &text);
                let th = self.assets.text_height("OCRB10");
                self.text(out, "OCRB10", None, &text, (*x as f32 + (*w as f32 - tw) / 2.0).round(), (*y as f32 + (*h as f32 - th) / 2.0).round(), t.colour(Some("RSC_EGSW_TEXT_NORMAL")));
            }
        }
    }
}
