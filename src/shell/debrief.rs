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

/// An operative's state as the results tell it: whole, wounded, incapacitated or dead
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Health {
    #[default]
    Whole,
    Wounded,
    Incapacitated,
    Dead,
}

/// One operative's numbers for the mission
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operative {
    pub name: String,
    pub health: Health,
    /// Too tired for the next mission: decided when the mission ends (see `fatigue_roll`)
    pub fatigued: bool,
    /// The plan's team number (0 blue, 1 red, 2 green, 3 gold)
    pub team: u32,
    pub kills: u32,
    /// The wounds the man took in the mission, and of them the leg wounds (what the game's wound counters
    /// hold; the game does not give them to the results yet, so they are 0 there)
    pub wounds: u32,
    pub leg_wounds: u32,
    pub hit_percent: u32,
    /// His hits over his rounds fired times 100, unrounded, as the record keeps it (the team's total is their mean)
    pub hit_ratio: f32,
    pub fired: u32,
    pub taken: u32,
    /// From the operative's own files when found (the results fill them in): the portrait's and the
    /// nation's flag's bitmap names and the profile's specialty
    pub face: Option<String>,
    pub flag: Option<String>,
    pub specialty: String,
    /// The actor file's stamina (0 to 100), when the operative has one
    pub stamina: Option<u32>,
    /// His actor file's name, when found
    pub actor: Option<String>,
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
    /// Seeds the rolls the results make (who comes out fatigued)
    pub seed: u64,
}

/// The selection window over the results
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub items: Vec<String>,
    pub widgets: Vec<Widget>,
}

/// The selection window's CANCEL button
const CHOICE_CANCEL: i64 = 5;

/// How long a won mission's picture shows before the results come on their own: 15000 milliseconds
pub const PICTURE_SECONDS: f32 = 15.0;

/// The results' three page buttons with no text and nothing to do, which it hides
const HIDDEN_BUTTONS: [i64; 3] = [2, 3, 4];

/// The team's table and the operative card: where the menus file places them, else where the
/// original's own results window puts them (the same numbers)
const TABLE_AT: [f32; 2] = [25.0, 42.0];
const CARD_AT: [f32; 2] = [323.0, 79.0];

/// The table as the original draws it: its columns in order (team, health, name, kills, hit
/// percentage, rounds fired, rounds taken), each as wide as its cell art, with its heading art;
/// the heading's and a row's height (a frame of their four-frame art); a pixel between cells
const COLUMNS: [(f32, &str); 7] = [(17.0, "ss_sortping"), (16.0, "ss_sorthealth"), (136.0, "ss_sortname"), (25.0, "ss_sortkills"), (25.0, "ss_sorthitpercentage"), (25.0, "ss_sortroundsfired"), (25.0, "ss_sortroundstaken")];
const HEAD_H: f32 = 16.0;
const ROW_H: f32 = 18.0;
const CELL_GAP: f32 = 1.0;
/// The table's art has four frames a cell: the first for a row, the second for the row picked
const ROW_FRAME: u32 = 0;
const PICKED_FRAME: u32 = 1;
const TABLE_FONT: &str = "OCRB10";
/// Where a row's text sits below the row's top, and the totals' below theirs (measured from the
/// original's screen)
const ROW_TEXT_DY: f32 = 3.0;
const TOTAL_TEXT_DY: f32 = 2.0;
/// The row picked when the results come up: the first
const PICKED: usize = 0;

/// The operative card as the original lays it out from its top left: the frame, the portrait and
/// three lines (name, specialty, status), the flag at the corner
const CARD_FRAME_AT: [f32; 2] = [0.0, 55.0];
const CARD_FACE_AT: [f32; 2] = [3.0, 58.0];
const CARD_LINES_AT: [f32; 3] = [61.0, 81.0, 101.0];
const CARD_LINES_X: f32 = 78.0;
const CARD_LINE_H: f32 = 17.0;
const CARD_FONT: &str = "OCRB12";
/// How strongly the flag shows through: measured from the original's screen (its flag's pixels
/// are the art's at half strength over the grid)
const FLAG_ALPHA: f32 = 0.5;
/// How dark the frame's clear boxes make what shows through them (measured from the original's
/// screen: the flag inside them is half as bright as outside)
const CARD_BOX_SHADE: f32 = 0.5;

/// The briefing name a hunt's briefing gives, which the original's results do not show
const HUNT_BRIEFING_NAME: &str = "MSN_TERRORIST_HUNT";

/// The string table keys a mission's briefing file (`text/briefing/<mission>.brf`) opens with: its
/// name, location, date and time, in that order
pub fn briefing_keys(assets: &super::assets::Assets, mission: &str) -> Option<[String; 4]> {
    let path = super::content::brief_file(&assets.dp, mission)?;
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    // The first four lines that are not comments name the string table's texts in turn
    let keys: Vec<String> = text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).take(4).map(str::to_string).collect();
    keys.try_into().ok()
}

/// The mission file a briefing names for its objectives (`cl01.mis`, `CL09_tht.tht`): after the
/// four string table keys come a count and that many picture names, then this file's name
pub fn objective_file(assets: &super::assets::Assets, mission: &str) -> Option<String> {
    let path = super::content::brief_file(&assets.dp, mission)?;
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let lines: Vec<&str> = text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).collect();
    let count: usize = lines.get(4)?.parse().ok()?;
    let name = lines.get(5 + count)?.trim_matches('"').trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// The objectives a mission's briefing points at, as the string table words them: the conditions
/// of the victory conditions file of the chosen difficulty (the mission file the briefing names
/// reads it) whose goal type is a goal (primary or additional, not NOT_GOAL; none reads as NOT_GOAL)
/// and whose description is not empty
pub fn objective_texts(assets: &super::assets::Assets, tables: &super::tables::Tables, mission: &str, difficulty: crate::mission::Difficulty) -> Vec<String> {
    let file = objective_file(assets, mission).unwrap_or_else(|| mission.to_string());
    // A name that carries its file's type keeps it: the briefing's file name alone would find the campaign mission
    let stem = std::path::Path::new(&file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(file);
    let name = if crate::mission::typed_name(mission).is_some() { mission } else { stem.as_str() };
    crate::mission::named(name, difficulty)
        .and_then(|m| crate::mission::conditions(&m).ok())
        .map(|v| v.conds.iter().filter(|c| c.listed && !c.description.is_empty()).map(|c| tables.text(&c.description)).collect())
        .unwrap_or_default()
}

/// A briefing's name as the planner's page and the loading screen show it: the text up to and
/// including the first space is dropped ("M01 Steel Wind" is "Steel Wind"; a name with no space
/// stays whole)
pub fn after_first_word(name: &str) -> &str {
    name.split_once(' ').map_or(name, |(_, rest)| rest)
}

/// A mission's name as those pages show it: a mission entered as a training course has its whole name ("Obstacle
/// Course"), every other one loses its first word
pub fn shown_name(name: &str, course: bool) -> &str {
    if course { name } else { after_first_word(name) }
}

/// The briefing name a hunt's briefing gives, as a key
pub fn is_hunt_name(key: &str) -> bool {
    key.eq_ignore_ascii_case(HUNT_BRIEFING_NAME)
}

/// The PDA's grid, tiled over the window's rectangle from its top left (measured from the
/// original's screen: its lines fall where the tile's do from that corner)
const GRID_TILE: &str = "pda_grid_blue";

/// The outcome's box behind its words: one frame each for success, abort and failure
const OUTCOME_BOX: &str = "pmw_resultstbb";

/// The outcome box's frame, its words' colour following it: green for a success, yellow for an
/// abort and for a game still going on, red for a failure
fn outcome_frame(d: &Debrief) -> u32 {
    match (d.in_game, d.outcome) {
        (true, _) | (_, Outcome::Aborted) => 1,
        (_, Outcome::Success) => 0,
        (_, Outcome::Failure) => 2,
    }
}

/// The card's status line, as the original words an operative's state: a whole one is ready, or
/// fatigued when the mission's end found them so; then wounded, incapacitated, killed
fn status_key(o: &Operative) -> &'static str {
    match o.health {
        Health::Whole if o.fatigued => "OPS_HEALTH_FATIGUED",
        Health::Whole => "OPS_HEALTH_READY",
        Health::Wounded => "OPS_HEALTH_WOUNDED",
        Health::Incapacitated => "OPS_HEALTH_INCAPACITATED",
        Health::Dead => "OPS_HEALTH_DEAD",
    }
}

/// The art's letter for a team's colour, as the original picks it by team number: blue, red,
/// green, gold, and grey for any other
fn team_letter(team: u32) -> &'static str {
    ["b", "r", "g", "d"].get(team as usize).copied().unwrap_or("w")
}

/// The health column's light by the operative's state: green, yellow, orange, red
fn health_light(o: &Operative) -> &'static str {
    match o.health {
        Health::Whole => "ss_health_g",
        Health::Wounded => "ss_health_y",
        Health::Incapacitated => "ss_health_o",
        Health::Dead => "ss_health_r",
    }
}

/// Whether an operative comes out of a mission fatigued, as the original decides it for each one
/// with an actor file: a roll of 1 to 100 above half their stamina
pub fn fatigued_by(stamina: u32, roll: u32) -> bool {
    stamina / 2 < roll
}

/// The roll of 1 to 100 for an operative (by name) after a mission, from the mission's seed
pub fn fatigue_roll(seed: u64, name: &str) -> u32 {
    let mut x = name.bytes().fold(seed ^ 0x9e37_79b9_7f4a_7c15, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) % 100) as u32 + 1
}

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
        let mut d = d;
        for o in &mut d.team {
            if let Some((face, flag, specialty, stamina, actor)) = self.operative_files(&o.name) {
                (o.face, o.flag, o.specialty, o.stamina, o.actor) = (face, flag, specialty, stamina, Some(actor));
            }
            // The mission's end decides who is fatigued, among the operatives with actor files
            // (in a game, STATUS DISPLAY shows them ready)
            if !d.in_game && o.health == Health::Whole && self.results_view.is_none() {
                o.fatigued = o.stamina.is_some_and(|st| fatigued_by(st, fatigue_roll(d.seed, &o.name)));
            }
        }
        self.placed = self.results_widgets(&d);
        self.debrief = Some(Debrief { shown, ..d });
        true
    }

    /// A mission's briefing header (`text/briefing/<mission>.brf`): its name, location and date with
    /// its time, as the string table words them
    pub fn briefing(&self, mission: &str, course: bool) -> Option<(String, String, String)> {
        let [name, location, date, time] = &briefing_keys(&self.assets, mission)?;
        let t = |k: &str| self.tables.text(k);
        // The name without its first word, as the planning pages and the loading screen show it
        // ("M01 Steel Wind" is "Steel Wind", "Generic Terrorist Hunt" is "Terrorist Hunt"); a course's is whole
        let name = shown_name(&t(name), course).to_string();
        Some((name, t(location), format!("{} {}", t(date), t(time)).trim().to_string()))
    }

    /// An operative's portrait, flag, specialty and stamina from their own files: the actor file
    /// named for them (`actor/*.act`: the team window's picture, whose `_el` version is the card's
    /// portrait; the nationality flag, whose `_el` version is the card's flag; the stamina, its
    /// sixth number) and its profile (`text/profile/english/<actor>.prf`: the specialty is its
    /// third line)
    fn operative_files(&self, name: &str) -> Option<(Option<String>, Option<String>, String, Option<u32>, String)> {
        let fold = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let want = fold(name);
        // A mod's actors first, then data/'s
        let dirs: Vec<std::path::PathBuf> = self.assets.dp.roots.iter().filter_map(|r| crate::util::find_path(r, "actor")).filter(|p| p.is_dir()).collect();
        let mut found = None;
        for entry in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|r| r.flatten()) {
            let path = entry.path();
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("act")) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let quoted: Vec<String> = text.lines().filter_map(|l| {
                let a = l.find('"')?;
                let b = l[a + 1..].find('"')?;
                Some(l[a + 1..a + 1 + b].to_string())
            }).collect();
            if quoted.first().is_some_and(|n| fold(n) == want) {
                found = Some((path, text, quoted));
                break;
            }
        }
        let (path, text, quoted) = found?;
        let stem = |s: &str| s.rsplit_once('.').map_or(s, |(a, _)| a).to_string();
        let face = quoted.get(1).map(|f| format!("{}_el", stem(f)));
        let flag = text.lines().find(|l| l.to_ascii_lowercase().contains("nationality flag")).and_then(|l| {
            let a = l.find('"')?;
            let b = l[a + 1..].find('"')?;
            Some(format!("{}_el", stem(&l[a + 1..a + 1 + b])))
        });
        // The numbers after the four names: health, fatigue, aggression, leadership, self-control,
        // stamina...
        let numbers: Vec<u32> = text.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.starts_with('"')).filter_map(|l| l.parse().ok()).collect();
        let stamina = numbers.get(5).copied();
        let actor = path.file_stem()?.to_string_lossy().to_string();
        let specialty = crate::langpath::find_with(&format!("text/profile/english/{actor}.prf"), |r| self.assets.dp.find(r)).and_then(|p| std::fs::read(p).ok()).and_then(|b| {
            String::from_utf8_lossy(&b).lines().filter_map(|l| {
                let a = l.find('"')?;
                let b = l[a + 1..].find('"')?;
                Some(l[a + 1..a + 1 + b].to_string())
            }).nth(2)
        }).unwrap_or_default();
        let file = path.file_name()?.to_string_lossy().to_string();
        Some((face, flag, specialty, stamina, file))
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
        let mut labels = texts.into_iter().enumerate();
        // The window hides its three blank page buttons when it shows: the bar's own art is there
        s.widgets.iter().filter(|w| !(w.kind.is_button() && HIDDEN_BUTTONS.contains(&w.id))).cloned().map(|mut w| {
            if w.kind == Kind::Label {
                let (n, key) = labels.next().unwrap_or((usize::MAX, None));
                w.text_key = key;
                // The page name's and the outcome's boxes (the art the menus name, else the
                // original's own); the outcome's words take its box's colour: green, yellow or red
                let fallback = [("pmw_titletbb", 2), (OUTCOME_BOX, 3)];
                if let (None, Some((b, frames))) = (&w.bitmap, fallback.get(n)) {
                    (w.bitmap, w.frames) = (Some(b.to_string()), *frames);
                }
                if n == 1 {
                    w.frame = outcome_frame(d);
                    w.colour = Some(format!("RSC_PMC_TEXT_PLAN_RESULTS_{}", outcome_frame(d) + 1));
                }
            }
            w
        }).collect()
    }

    /// The results are up (not the picture alone)
    pub fn results_shown(&self) -> bool {
        self.debrief.as_ref().is_some_and(|d| d.shown)
    }

    /// A key, a button or a click over the picture alone brings the results. Nothing else does:
    /// whether the original also brings them after a while on its own is not known, so the
    /// picture waits for the player rather than for a time of our own choosing
    pub(super) fn reveal_results(&mut self) -> bool {
        match self.debrief.as_mut() {
            Some(d) if !d.shown && self.screen == "results" => {
                d.shown = true;
                true
            }
            _ => false,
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

    /// CONTINUE after a campaign mission needs a win, and after a practice of one it is never offered. Over the
    /// campaign screen (VIEW RESULTS) it is offered for a record that was won.
    fn continue_off(&self) -> bool {
        if let Some(won) = self.results_view {
            return !won;
        }
        match (self.results_campaign, self.debrief.as_ref()) {
            (Some(campaign), Some(d)) if !d.in_game => !campaign || d.outcome != Outcome::Success,
            _ => false,
        }
    }

    /// A course played from its plan file has no plan to take again: RETRY is dark in the results at its end
    fn retry_off(&self) -> bool {
        self.results_view.is_some() || (self.results_plan_course && self.debrief.as_ref().is_some_and(|d| !d.in_game))
    }

    /// The buttons that are dark: CONTINUE as above, RETRY as above, and over the campaign screen RETRY, VIEW REPLAY and SAVE REPLAY
    pub(super) fn results_disabled(&self, w: &Widget) -> bool {
        if self.screen != "results" || !w.kind.is_button() {
            return false;
        }
        let flow = self.menus.screen("results").and_then(|s| s.flow.get(&w.id)).map_or("", String::as_str);
        match flow {
            "continue" => self.continue_off(),
            "open retry" => self.retry_off(),
            "view_replay" | "save_replay" => self.results_view.is_some(),
            _ => false,
        }
    }

    fn results_action_named(&mut self, flow: &str) {
        let in_game = self.debrief.as_ref().is_some_and(|d| d.in_game);
        let success = self.debrief.as_ref().is_some_and(|d| d.outcome == Outcome::Success);
        match flow.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["open", "retry"] if self.retry_off() => {}
            ["open", list] => self.open_choice(list),
            ["continue"] if in_game => self.close_quick_menu(),
            ["continue"] if self.continue_off() => {}
            // Over the campaign screen CONTINUE only closes the window
            ["continue"] if self.results_view.is_some() => self.camp_close_results(),
            ["open", _] | ["view_replay"] | ["save_replay"] if self.results_view.is_some() => {}
            ["continue"] => {
                self.continued = self.debrief.clone();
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
        self.open_choice_items(items);
    }

    /// Open the shared selection window (`select`) with these string-table item keys
    pub(super) fn open_choice_items(&mut self, items: Vec<String>) {
        if self.menus.screen("select").is_none() {
            return;
        }
        let (mut widgets, _) = self.place("select");
        widgets.retain(|w| !w.kind.is_button() || w.id == CHOICE_CANCEL || (w.id >= 0 && (w.id as usize) < items.len()));
        for w in widgets.iter_mut().filter(|w| w.kind.is_button() && w.id != CHOICE_CANCEL) {
            w.text_key = items.get(w.id as usize).cloned();
        }
        self.message = None;
        self.choice = Some(Choice { items, widgets });
        self.focus = None;
        self.pressed = None;
    }

    /// The planning pages' shared selection window (LOAD/SAVE PLAN, OPTIONS, MAIN MENU, HELP, EXIT)
    pub(super) fn open_planning_select(&mut self) {
        let items = ["PMPW_LOAD_SAVE", "PMPW_OPTIONS", "PMPW_MAIN", "PMPW_HELP", "PMPW_EXIT"]
            .into_iter().map(str::to_string).collect();
        self.open_choice_items(items);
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
            "EGSW_RETRY_PLAN" => {
                self.leave_quick_menu();
                self.effects.push(Effect::RetryPlan);
            }
            "PMPW_LOAD_SAVE" => self.open_plan_window(),
            "PMPW_OPTIONS" => self.open_options(),
            "PMPW_MAIN" => {
                if !self.show_prompt("prompt", "PROMPT_MAIN_MENU", "planning_main_menu", false) {
                    self.goto("main_menu");
                }
            }
            "PMPW_HELP" => self.open_plan_help(),
            "PMPW_EXIT" => {
                if !self.show_prompt("prompt", "PROMPT_EXIT_TO_SYSTEM", "quit", false) {
                    self.effects.push(Effect::Quit);
                }
            }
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
        // The window's area (its rectangle) is the PDA's blue grid, over the picture
        for r in self.placed.iter().filter(|w| w.kind == Kind::Rect && w.w > 0 && w.h > 0) {
            let (tw, th) = self.assets.bitmap_size(GRID_TILE).filter(|(w, h)| *w > 0 && *h > 0).map_or((r.w as f32, r.h as f32), |(w, h)| (w as f32, h as f32));
            let mut y = 0.0;
            while y < r.h as f32 {
                let mut x = 0.0;
                while x < r.w as f32 {
                    let (w, h) = ((r.w as f32 - x).min(tw), (r.h as f32 - y).min(th));
                    out.push(Draw::Bitmap { name: GRID_TILE.into(), frame: 0, frames: 1, x: r.x as f32 + x, y: r.y as f32 + y, src: Some([0.0, 0.0, w, h]), size: None, alpha: 1.0 });
                    x += tw;
                }
                y += th;
            }
        }
        self.draw_widgets(out, &self.placed, false, active);
        let t = &self.tables;
        // The objectives, a line each, from their list box's top left (measured from the
        // original's screen)
        if let Some((li, list)) = self.placed.iter().enumerate().find(|(_, w)| w.kind == Kind::List) {
            let top = self.scroll.get(&(self.scroll_screen(), li)).copied().unwrap_or(0);
            if let Some(bar) = self.list_bar(li, list) {
                self.draw_scrollbar(out, &bar);
            }
            let colour = t.colour(Some(list.list_colours.first().map_or("RSC_EGSW_MISSION_OBJECTIVES", String::as_str)));
            let font = list.font.as_deref().unwrap_or("OCRB10");
            let h = self.assets.text_height(font);
            let state = |s: Option<bool>| self.results_text(match s { Some(true) => "obj_success", Some(false) => "obj_failure", None => "obj_unknown" }).map(|k| t.text(&k)).unwrap_or_default();
            for (n, (text, s)) in d.objectives.iter().skip(top).enumerate().take((list.h.max(1) as f32 / h).floor() as usize) {
                self.text(out, font, None, &format!("{text} : {}", state(*s)), list.x as f32, list.y as f32 + h * n as f32, colour);
            }
        }
        self.draw_team(out, d);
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
    /// The team's table (a row an operative, the team's totals under them) and the picked
    /// operative's card beside it
    fn draw_team(&self, out: &mut Vec<Draw>, d: &Debrief) {
        let t = &self.tables;
        let white = t.colour(None);
        let place = |name: &str, or: [f32; 2]| self.menus.screen("results").and_then(|s| s.places.get(name)).map_or(or, |p| [p[0] as f32, p[1] as f32]);
        let table_at = place("team_table", TABLE_AT);
        let mut xs = [0.0f32; 7];
        let mut x = table_at[0];
        for (n, (w, head)) in COLUMNS.iter().enumerate() {
            xs[n] = x;
            self.bitmap(out, head, 0, 4, x, table_at[1]);
            x += w + CELL_GAP;
        }
        let cell = |out: &mut Vec<Draw>, n: usize, y: f32, text: &str| {
            let w = COLUMNS[n].0;
            let tw = self.assets.text_width(TABLE_FONT, None, text);
            self.text(out, TABLE_FONT, None, text, (xs[n] + (w - tw) / 2.0).round(), y, white);
        };
        let numbers = |o: &Operative| [o.kills.to_string(), o.hit_percent.to_string(), o.fired.to_string(), o.taken.to_string()];
        let mut y = table_at[1] + HEAD_H + CELL_GAP;
        for (n, o) in d.team.iter().enumerate() {
            let frame = if n == PICKED { PICKED_FRAME } else { ROW_FRAME };
            let l = team_letter(o.team);
            let stat = format!("ss_stat_{l}");
            let art = [format!("ss_ping_{l}"), health_light(o).to_string(), format!("ss_name_{l}"), stat.clone(), stat.clone(), stat.clone(), stat];
            for (c, a) in art.iter().enumerate() {
                self.bitmap(out, a, frame, 4, xs[c], y);
            }
            cell(out, 2, y + ROW_TEXT_DY, &o.name);
            for (c, v) in numbers(o).iter().enumerate() {
                cell(out, 3 + c, y + ROW_TEXT_DY, v);
            }
            y += ROW_H + CELL_GAP;
        }
        // The team's totals: its hit percentage is the mean of the men's own over those who fired, truncated, as the
        // original's totals row takes it
        let fired: u32 = d.team.iter().map(|o| o.fired).sum();
        let total = Operative {
            kills: d.team.iter().map(|o| o.kills).sum(),
            hit_percent: crate::results_file::team_hit_percent(d.team.iter().map(|o| (o.hit_ratio, o.fired))),
            fired,
            taken: d.team.iter().map(|o| o.taken).sum(),
            ..Operative::default()
        };
        for (c, a) in ["ss_ping_team", "ss_health_team", "ss_name_team", "ss_stat_team", "ss_stat_team", "ss_stat_team", "ss_stat_team"].iter().enumerate() {
            self.bitmap(out, a, ROW_FRAME, 4, xs[c], y);
        }
        cell(out, 2, y + TOTAL_TEXT_DY, &self.results_text("team_stats").map(|k| t.text(&k)).unwrap_or_default());
        for (c, v) in numbers(&total).iter().enumerate() {
            cell(out, 3 + c, y + TOTAL_TEXT_DY, v);
        }
        // The card: the flag waving behind, the frame, the portrait, and the name, specialty and
        // status on the frame's three lines
        let Some(o) = d.team.get(PICKED) else { return };
        let [cx, cy] = place("operative_card", CARD_AT);
        if let Some(flag) = &o.flag {
            out.push(Draw::Bitmap { name: flag.clone(), frame: 0, frames: 1, x: cx, y: cy, src: None, size: None, alpha: FLAG_ALPHA });
        }
        // The flag shows through the frame's clear boxes at half strength again
        let frame = format!("ss_selected_{}", team_letter(o.team));
        if let Some((w, h)) = self.assets.bitmap_size(&frame) {
            out.push(Draw::Shade { rect: [cx + CARD_FRAME_AT[0], cy + CARD_FRAME_AT[1], w as f32, h as f32], alpha: CARD_BOX_SHADE });
        }
        self.bitmap(out, &frame, 0, 1, cx + CARD_FRAME_AT[0], cy + CARD_FRAME_AT[1]);
        if let Some(face) = &o.face {
            self.bitmap(out, face, 0, 1, cx + CARD_FACE_AT[0], cy + CARD_FACE_AT[1]);
        }
        let status = t.text(status_key(o));
        let colour = t.colour(Some("RSC_SPSA_TEXT"));
        let th = self.assets.text_height(CARD_FONT);
        for (line, text) in CARD_LINES_AT.iter().zip([o.name.as_str(), o.specialty.as_str(), status.as_str()]) {
            self.text(out, CARD_FONT, None, text, cx + CARD_LINES_X, (cy + line + (CARD_LINE_H - th) / 2.0).round(), colour);
        }
    }
}
