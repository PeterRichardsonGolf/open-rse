//! The launcher's settings as one model over two stores: the launcher's own options file (`options.rs`) and rr's
//! config file (the cvars rr reads at its start). Each setting is a row of the OPTIONS page: its words, the kind of
//! control it takes, where its value comes from (stock, or an enhancement with the stock value and the enhanced one)
//! and where it is kept. A row whose value is not the stock one is changed; Y sets it back.

use std::path::Path;

use super::options::{self, Options};

/// A setting's value: a switch, a word of a choice, a number
#[derive(Clone, Debug)]
pub enum Value {
    Bool(bool),
    Word(String),
    Num(f32),
}

/// Two numbers this close are the same value (a float read back from text, a step's sum)
const SAME: f32 = 1e-4;

impl PartialEq for Value {
    fn eq(&self, o: &Value) -> bool {
        match (self, o) {
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Word(a), Value::Word(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => (a - b).abs() <= SAME,
            _ => false,
        }
    }
}

impl Value {
    /// The value as its file keeps it: on / off, the word, the number without trailing zeros
    pub fn word(&self) -> String {
        match self {
            Value::Bool(b) => if *b { "on" } else { "off" }.to_string(),
            Value::Word(w) => w.clone(),
            Value::Num(n) => {
                let s = format!("{n:.4}");
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
    }

    /// The value of a kind of control from its file word
    pub fn parse(kind: &Kind, word: &str) -> Option<Value> {
        let word = word.trim();
        match kind {
            Kind::Toggle => match word {
                "on" => Some(Value::Bool(true)),
                "off" => Some(Value::Bool(false)),
                _ => None,
            },
            Kind::Choice(_) | Kind::Text => Some(Value::Word(word.to_string())),
            Kind::Range { .. } => word.parse::<f32>().ok().filter(|n| n.is_finite()).map(Value::Num),
            Kind::Action => None,
        }
    }
}

/// The control a setting takes
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// OFF / ON
    Toggle,
    /// One of these words (the page shows each word's label)
    Choice(Vec<String>),
    /// A number from `min` to `max`, stepped by `step`
    Range { min: f32, max: f32, step: f32 },
    /// Typed words
    Text,
    /// A button that does something, no value
    Action,
}

/// Where a setting's value comes from: stock alone, or an enhancement with the value that plays as stock and the one
/// the enhanced settings choose
#[derive(Clone, Debug, PartialEq)]
pub enum Origin {
    Original(Value),
    Enhancement { original: Value, enhanced: Value },
}

impl Origin {
    /// The stock value: a row holding any other is changed
    pub fn stock(&self) -> &Value {
        match self {
            Origin::Original(v) | Origin::Enhancement { original: v, .. } => v,
        }
    }
}

/// Where a setting is kept: the launcher's options file, or rr's config under the cvar's name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Launcher,
    Rr(&'static str),
}

/// One setting of the OPTIONS page
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: &'static str,
    pub title_key_or_text: String,
    pub help: String,
    pub kind: Kind,
    pub origin: Origin,
    pub store: Store,
    value: Value,
    /// A choice's words as the page shows them, in its words' order (none: the words themselves)
    pub labels: Vec<String>,
    /// A slider of rr's: the row holds its level, 0 to 20, and rr's setting has this range and default
    pub slider: Option<(f32, f32, f32)>,
    /// A slider's values as rr's setting holds them: a saved value or Stock may lie between two notches
    exact: Option<Exact>,
    /// A greyed row: an option of the game's this engine has no setting for, which cannot be changed
    pub inert: bool,
}

/// A slider's values beside its notches: the one rr plays, its notch, and Stock
#[derive(Clone, Copy, Debug, PartialEq)]
struct Exact {
    level: f32,
    value: f32,
    stock: f32,
}

/// The most words of a choice that stand side by side
const SIDE_BY_SIDE: usize = 6;

impl Row {
    /// A choice of more words than stand side by side: one box with its word and an arrow at each side, stepped as a number is
    pub fn long(&self) -> bool {
        matches!(&self.kind, Kind::Choice(words) if words.len() > SIDE_BY_SIDE)
    }

    /// A row at its stock value
    pub fn new(key: &'static str, title: &str, help: &str, kind: Kind, origin: Origin, store: Store) -> Row {
        let value = origin.stock().clone();
        Row { key, title_key_or_text: title.to_string(), help: help.to_string(), kind, origin, store, value, labels: Vec::new(), slider: None, exact: None, inert: false }
    }

    pub fn value(&self) -> Value {
        self.value.clone()
    }

    /// The value `v` as this row keeps it (a number held in the range), None when the row does not take it
    fn fitted(&self, v: Value) -> Option<Value> {
        match (&self.kind, v) {
            (Kind::Toggle, v @ Value::Bool(_)) => Some(v),
            (Kind::Choice(words), Value::Word(w)) => words.contains(&w).then_some(Value::Word(w)),
            (Kind::Range { min, max, .. }, Value::Num(n)) if n.is_finite() => Some(Value::Num(n.clamp(*min, *max))),
            (Kind::Text, v @ Value::Word(_)) => Some(v),
            _ => None,
        }
    }

    /// Sets the value; one the row does not take is refused (the value stays), a number is held in the range
    pub fn set(&mut self, v: Value) -> Result<(), String> {
        let word = v.word();
        match self.fitted(v) {
            Some(v) => {
                self.value = v;
                Ok(())
            }
            None => Err(format!("{} does not take {word}", self.key)),
        }
    }

    /// Whether the value is not the stock one
    pub fn changed(&self) -> bool {
        self.value != *self.origin.stock()
    }

    /// Back to the stock value
    pub fn reset(&mut self) {
        self.value = self.origin.stock().clone();
    }

    /// Y: back to the stock value when changed; whether it was
    pub fn reset_if_changed(&mut self) -> bool {
        let was = self.changed();
        if was {
            self.reset();
        }
        was
    }

    /// The value one step on (`up`) or back: a switch flipped, the next word (round from the last to the first), the
    /// next number on the range's grid of steps from its bottom. None where there is no step (past an end of the range,
    /// or a kind with no steps)
    pub fn stepped(&self, up: bool) -> Option<Value> {
        match (&self.kind, &self.value) {
            (Kind::Toggle, Value::Bool(b)) => Some(Value::Bool(!b)),
            (Kind::Choice(words), Value::Word(w)) if !words.is_empty() => {
                let at = words.iter().position(|x| x == w).unwrap_or(0);
                let n = words.len();
                Some(Value::Word(words[if up { (at + 1) % n } else { (at + n - 1) % n }].clone()))
            }
            (Kind::Range { min, max, step }, Value::Num(v)) if *step > 0.0 => {
                // On the step's own multiples; a limit between two of them is the last stop
                let k = v / step;
                let next = if up { (k + SAME).floor() + 1.0 } else { (k - SAME).ceil() - 1.0 };
                let at_the_end = if up { *v >= max - SAME } else { *v <= min + SAME };
                (!at_the_end).then(|| Value::Num((next * step).clamp(*min, *max)))
            }
            _ => None,
        }
    }
}

/// The page's groups, in order (`flow::CROSSHAIR_GROUP` is the third)
pub const GROUPS: [&str; 6] = ["PLAY", "DISPLAY", "CROSSHAIR", "CONTROLS", "MODS", "LIBRARY"];
pub const PLAY: usize = 0;
pub const DISPLAY: usize = 1;
pub const CROSSHAIR: usize = 2;
pub const CONTROLS: usize = 3;
pub const MODS: usize = 4;
pub const LIBRARY: usize = 5;
/// The line beside each group's name over its rows
pub const GROUP_NOTES: [&str; 6] = ["How missions start from the launcher", "How the game fills the screen", "", "The keys the launcher shows are the keys that work", "", ""];

/// The words of the difficulty a new pick takes: the last pick (stock), then the game's three
pub fn difficulty_words() -> Vec<String> {
    std::iter::once(options::STOCK).chain(options::DIFFICULTY_WORDS).map(str::to_string).collect()
}

/// A row of the launcher's options file, at the value `o` holds
fn launcher_row(o: &Options, key: &'static str, title: &str, help: &str, kind: Kind) -> Row {
    let declared = Options::ORIGINS.iter().find(|(n, _)| *n == key).map(|(_, origin)| *origin);
    let default = Options::default().word(key).unwrap_or_default();
    let probe = kind.clone();
    let parse = |w: &str| Value::parse(&probe, w);
    let origin = match declared {
        Some(crate::cvar::Origin::Enhancement { original, enhanced }) => match (parse(original), parse(enhanced)) {
            (Some(original), Some(enhanced)) => Origin::Enhancement { original, enhanced },
            _ => Origin::Original(parse(&default).unwrap_or(Value::Bool(false))),
        },
        _ => Origin::Original(parse(&default).unwrap_or(Value::Bool(false))),
    };
    let mut row = Row::new(key, title, help, kind, origin, Store::Launcher);
    if let Some(v) = o.word(key).and_then(|w| parse(&w)) {
        let _ = row.set(v);
    }
    row
}

/// A row of one of rr's own number settings, at the value its config holds (`saved`: None, or a word that is no
/// number: rr's default)
fn rr_row(saved: &dyn Fn(&str) -> Option<String>, cvar: &'static str, title: &str, help: &str, range: (f32, f32), step: f32, origin: Origin) -> Row {
    let mut row = Row::new(cvar, title, help, Kind::Range { min: range.0, max: range.1, step }, origin, Store::Rr(cvar));
    if let Some(v) = saved(cvar).and_then(|w| Value::parse(&row.kind, &w)) {
        let _ = row.set(v);
    }
    row
}

/// The rows of the group `group` at the values the launcher's options `o` and rr's config (`saved`, by cvar name) hold.
/// CROSSHAIR has a page of its own; MODS shows its mods over its rows (the four DISABLE DEFAULT boxes); LIBRARY has its own
pub fn group_rows(group: usize, o: &Options, saved: &dyn Fn(&str) -> Option<String>) -> Vec<Row> {
    use crate::hud_modern as hud;
    let toggle = |key, title, help| launcher_row(o, key, title, help, Kind::Toggle);
    match group {
        PLAY => vec![
            launcher_row(o, "difficulty_default", "Difficulty for a new pick", "The custom mission screen remembers your last pick, as the game does. This is the choice for a level you have not played; Stock keeps the last pick.", Kind::Choice(difficulty_words())),
            toggle("watch_default", "Watch mode ticked at the start", "The planning screen's WATCH MODE box is the game's own: with it ticked the AI plays every team on its plan while you watch, and you can still take over a man. This only picks whether the box starts ticked."),
            toggle("unlock_all_levels", "Unlock every level", "The game opens a level on the custom mission screen only once a campaign has reached it. On: every level is open from the start. Your campaign saves are not changed."),
            toggle("auto_squad_on_pick", "Auto squad on a new pick", "When you choose a level and the roster is empty, the team page fills it at once, as its AUTO button does, so you can play straight away. Off: the roster stays empty until you pick men or press AUTO."),
            toggle("ask_for_plan", "Ask for a plan", "Going on from BRIEFING asks once a mission whether to start from one of your saved plans, the mission's own plan or an empty one. Off: it never asks; choose a plan on MISSION."),
            toggle("auto_kit", "AUTO KIT on GEAR", "GEAR gets an AUTO KIT button that kits the whole squad in one go: the kits the mission's plan names, the default kit for each man's specialty, or one man's kit given to all. Off: GEAR as the game has it, one man at a time."),
            toggle("keep_ammo", "Keep ammunition type", "A man who changes to another weapon, or takes the one he has again, keeps the kind of ammunition he had when that weapon takes it. Off: as the game has it, the weapon's first kind."),
            toggle("launcher_free_start", "Start a team the plan has no start for", "When you play a mission with men on a team its plan has no start for (usually Green or Gold), that team starts in an insertion zone no other team uses, or in the first zone when all are used, and holds there until you order it. It has no route of its own. Off: the mission is refused."),
            rr_on_toggle(saved, "map_plans", "Plans from the map's other mission types", "On: a mission's plan list also offers the plans made for this map's other mission types. Off: only the mission's own plans."),
            toggle("plan_all_routes", "All teams' routes", "Show every team's route on the 3D view, not only the chosen team's."),
            toggle("keep_sort", "Keep my sort", "The operators, weapons, uniforms and missions open in the order you last sorted them by, also after the launcher is closed. Off: each list starts in the game's own order every time the launcher opens."),
            toggle("hunt_extra_maps", "Terrorist Hunt on more maps", "Adds the maps that come with a Lone Wolf mission only to the Terrorist Hunt list. They have no Terrorist Hunt of their own, so one is set up from the Lone Wolf mission, with the terrorists of one of the game's hunts when it names none."),
            rr_off_toggle(saved, "hunt_teams", "Terrorists start in fire teams", "On: a Terrorist Hunt's or Lone Wolf's terrorists start in teams of one to four (Lone Wolf: one or two) spread over the map, away from every insertion zone. Off: each starts where the game itself would put him. Turned on and off with More hunt terrorists."),
            toggle("walk_later_levels", "Walk later games' maps", "A map of Ghost Recon or The Sum of All Fears gets a Walk button, which puts your team on it. In progress: maps with doors cannot be walked yet, and there is no one to fight."),
            toggle("results_stats", "Extra results stats", "RESULTS shows more than the game's own four numbers: where each man's hits landed by body part, his first contact, how long he lived, the flashbangs he threw and the men they stunned, and the mission's timeline. Counts only for games started here; it never changes how the game plays."),
            toggle("return_to_launcher", "Return to the launcher", "When the mission ends, come back here and see it on RESULTS, which shows every team. Off: the game shows its own debriefing and then its main menu."),
        ],
        DISPLAY => vec![
            toggle("fullscreen", "Start the game fullscreen", "The game fills the screen. Off: it opens in a window."),
            rr_row(saved, "fov", "Field of view", "Degrees across at 4:3. A wider screen sees more across, never stretched.", crate::fov::FOV_RANGE, 1.0, Origin::Original(Value::Num(crate::fov::DEFAULT_FOV))),
            rr_row(saved, "hud_scale", "HUD size", "The HUD's size. 1 is Stock: the HUD as the game draws it at 640x480.", hud::HUD_SIZES, hud::HUD_SIZE_STEP, Origin::Original(Value::Num(1.0))),
            // rr's hud_max_aspect cvar declares itself an enhancement, its stock and enhanced values both 16:9
            rr_row(saved, "hud_max_aspect", "HUD width on wide screens", "How wide the HUD's side blocks may spread, as width over height. 1.78 keeps them in a 16:9 area, 2.4 suits a 21:9 screen, 6 puts them at the corners of any screen.", hud::MAX_ASPECT_RANGE, 0.1, Origin::Enhancement { original: Value::Num(hud::DEFAULT_MAX_ASPECT), enhanced: Value::Num(hud::DEFAULT_MAX_ASPECT) }),
            toggle("crosshair_frames", "Crosshair backgrounds", "The crosshair page shows your crosshair over three views of the game, taken once by the game itself. Off: it shows the missions' briefing pictures."),
        ],
        CONTROLS => vec![
            launcher_row(o, "prompts", "Button prompts", "Which keys the prompts show. Auto follows the last thing you pressed: a pad shows its own buttons, the keyboard shows keys.", Kind::Choice(options::PROMPTS.iter().map(|w| w.to_string()).collect())),
            Row::new("game_controls", "Game controls", "The game's own controls: opens its options window in the game, on its controller page.", Kind::Action, Origin::Original(Value::Word(String::new())), Store::Launcher),
            // par+: pad_pointer
            rr_on_toggle(saved, "pad_pointer", "Right stick moves a pointer in menus", "The right stick, or a finger on the right trackpad, moves a pointer: RT clicks, LT right-clicks. The d-pad brings the ring back."),
            toggle("pad_over_steam", "Tell me when Steam holds my pad", "If Steam Input turns the pad into keys, say so. Turn Steam Input off for this program in Steam."),
        ],
        // The four DISABLE DEFAULT boxes: the settings rr's MODS page keeps (`mods_page::BOX_CVARS`); their words come
        // from the string table (`title_key_or_text` a key, `help` its tooltip's key)
        MODS => crate::shell::mods_page::BOX_CVARS.iter().zip(BOX_KEYS).map(|(cvar, key)| rr_toggle(saved, cvar, key)).collect(),
        _ => Vec::new(),
    }
}

/// An on / off row of one of rr's own additions that starts on: rr keeps it as 1 or 0
fn rr_on_toggle(saved: &dyn Fn(&str) -> Option<String>, cvar: &'static str, title: &str, help: &str) -> Row {
    let origin = Origin::Enhancement { original: Value::Bool(false), enhanced: Value::Bool(true) };
    let mut row = Row::new(cvar, title, help, Kind::Toggle, origin, Store::Rr(cvar));
    let _ = row.set(Value::Bool(saved(cvar).is_none_or(|w| w.trim() != "0")));
    row
}

/// An on / off row of one of rr's own additions that starts off: rr keeps it as 1 or 0
fn rr_off_toggle(saved: &dyn Fn(&str) -> Option<String>, cvar: &'static str, title: &str, help: &str) -> Row {
    let origin = Origin::Enhancement { original: Value::Bool(false), enhanced: Value::Bool(true) };
    let mut row = Row::new(cvar, title, help, Kind::Toggle, origin, Store::Rr(cvar));
    let _ = row.set(Value::Bool(saved(cvar).is_some_and(|w| w.trim() == "1" || w.trim().eq_ignore_ascii_case("true"))));
    row
}

/// The string table keys of the four DISABLE DEFAULT boxes, in `mods_page::BOX_CVARS`' order (their tooltips add `_TT`)
pub const BOX_KEYS: [&str; 4] = ["OMW_DISABLE_DEFAULT_PRIMARY_ITEMS", "OMW_DISABLE_DEFAULT_SECONDARY_ITEMS", "OMW_DISABLE_DEFAULT_SPECIAL_ITEMS", "OMW_DISABLE_DEFAULT_UNIFORM_ITEMS"];

/// An on / off row of rr's config: rr keeps it as 1 or 0, off at first as rr's cvar is
fn rr_toggle(saved: &dyn Fn(&str) -> Option<String>, cvar: &'static str, key: &str) -> Row {
    let mut row = Row::new(cvar, key, &format!("{key}_TT"), Kind::Toggle, Origin::Original(Value::Bool(false)), Store::Rr(cvar));
    let on = saved(cvar).and_then(|w| match w.trim() {
        "1" => Some(true),
        "0" => Some(false),
        w if w.eq_ignore_ascii_case("true") => Some(true),
        w if w.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    });
    if let Some(b) = on {
        let _ = row.set(Value::Bool(b));
    }
    row
}

/// A greyed row's help: the game's option this engine does not act on
pub const NOT_USED: &str = "Not used by this engine yet";
/// A greyed row's help when rr's settings could not be read (the foot says why)
pub const NO_TABLE: &str = "The engine's settings could not be read, so this cannot be changed here: the foot says why.";
/// SOUND's row for rr's `sound_hrtf`, after the game's rows (par+: launcher_options)
pub const HRTF_TITLE: &str = "3D headphone sound";
const HRTF_HELP: &str = "Each 3D sound is heard as a head hears it from where it is, for headphones. Off: it is panned between the ears.";
const HRTF_CVAR: &str = "sound_hrtf";
/// SOUND's row for rr's `hrtf_low_angle`, right after 3D headphone sound (par+: launcher_options)
pub const HRTF_LOW_TITLE: &str = "3D headphone sound: lowest angle";
const HRTF_LOW_HELP: &str = "With 3D headphone sound, how far below ear level a sound is heard from: lower sounds are heard from this angle, as loud and as clear, so a blast at your feet keeps its highs. The top level hears every sound from where it is.";
const HRTF_LOW_CVAR: &str = "hrtf_low_angle";
// A slider whose row has no label of its own, named by its row's switch and this
const LEVEL: &str = "LEVEL";
// The levels of the game's sliders
const LEVELS: f32 = 20.0;
// How far apart (in the window's pixels) a control and the label on its row may stand
const SAME_ROW: i32 = 2;

/// A key that lives as long as the program: a row's key built from the menus or rr's table, kept once
fn intern(s: &str) -> &'static str {
    static KEPT: std::sync::Mutex<std::collections::BTreeSet<&'static str>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = kept.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    kept.insert(k);
    k
}

/// The game's options window pages as groups after the launcher's own, in the window's order (MODS is the launcher's
/// own group): each page's word (`words` makes string table keys words) and a row for each of its controls, at the
/// values rr's config holds (`saved`, by cvar name). A control sets rr's setting the in-game window sets
/// (`shell::WIRED`); one rr has no setting for, or keeps without acting on (`shell::STORED`), is a greyed row. SOUND
/// also has rr's own rows of that page (`shell::PAGE_EXTRAS`) and 3D headphone sound. Without rr's table (`cvars`
/// empty) every row is greyed
pub fn game_rows(menus: &crate::shell::layout::Menus, cvars: &crate::cvar::Table, words: &dyn Fn(&str) -> String, saved: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Vec<Row>)> {
    use crate::shell::layout::Kind as W;
    let Some(screen) = menus.screen("options") else { return Vec::new() };
    let mut pages = screen.pages.clone();
    pages.sort_by_key(|p| p.number);
    let mut out = Vec::new();
    for page in pages.iter().filter(|p| p.name != "mods") {
        let on: Vec<&crate::shell::layout::Widget> = screen.widgets.iter().filter(|w| w.page.as_deref() == Some(page.name.as_str())).collect();
        let is_toggle = |w: &crate::shell::layout::Widget| w.kind.is_button() && w.button_type == 1;
        let is_slider = |w: &crate::shell::layout::Widget| w.kind.is_button() && w.bitmap.as_deref() == Some("opt_larrow");
        let mut controls: Vec<&crate::shell::layout::Widget> = on.iter().copied().filter(|w| is_toggle(w) || is_slider(w) || matches!(w.kind, W::Dropdown | W::EditBox)).collect();
        controls.sort_by_key(|w| (w.y, w.x));
        let mut rows = Vec::new();
        let why = if cvars.entries.is_empty() { NO_TABLE } else { NOT_USED };
        for w in controls {
            let near = |k: &dyn Fn(&crate::shell::layout::Widget) -> bool| on.iter().find(|o| (o.y - w.y).abs() <= SAME_ROW && k(o)).and_then(|o| o.text_key.clone());
            let label = near(&|o| o.kind == W::Label);
            let title = if is_toggle(w) {
                w.text_key.as_deref().map(words).unwrap_or_default()
            } else if let Some(l) = label {
                words(&l)
            } else if let Some(t) = near(&|o| is_toggle(o)) {
                format!("{} {LEVEL}", words(&t))
            } else {
                // A row of its own under a switch (the arm patch's arrows): named by the nearest words above it
                on.iter().filter(|o| o.y < w.y && o.text_key.is_some() && (o.kind == W::Label || is_toggle(o))).max_by_key(|o| o.y).and_then(|o| o.text_key.as_deref()).map(words).unwrap_or_default()
            };
            let wired = crate::shell::WIRED.iter().find(|(p, id, _)| *p == page.name && *id == w.id).map(|(_, _, c)| *c);
            // A slider's tip is its left arrow's ("decrease"), not the option's
            let mut help = match (is_toggle(w), w.tooltip_key.as_deref()) {
                (true, Some(t)) => words(t),
                _ => String::new(),
            };
            let stored = crate::shell::STORED.iter().find(|(p, id, _)| *p == page.name && *id == w.id).map(|(_, _, c)| *c);
            if wired == Some("bullet_holes") {
                help = BULLET_HOLES_HELP.to_string();
            }
            let labels = if w.item_keys.is_empty() { None } else { Some(w.item_keys.iter().map(|k| words(k)).collect::<Vec<_>>()) };
            let row = match (wired, w.kind) {
                (Some(cvar), _) if w.kind != W::EditBox => cvars.get(cvar).and_then(|e| cvar_row(e, intern(cvar), &title, &help, labels, saved)),
                _ => None,
            };
            rows.push(row.unwrap_or_else(|| greyed(intern(stored.or(w.text_key.as_deref()).unwrap_or(&title)), &title, why)));
        }
        if page.name == "sound" {
            for (_, _, cvar, line) in crate::shell::PAGE_EXTRAS.iter().filter(|(p, ..)| *p == "sound") {
                let title = if line.is_empty() { cvar.replace('_', " ").to_uppercase() } else { line.to_string() };
                if let Some(e) = cvars.get(cvar) {
                    let help = crate::shell::tooltip::ours(cvar).map(str::to_string).unwrap_or_else(|| e.description.clone());
                    rows.extend(cvar_row(e, cvar, &title, &help, None, saved));
                }
            }
            if let Some(e) = cvars.get(HRTF_CVAR) {
                rows.extend(cvar_row(e, HRTF_CVAR, HRTF_TITLE, HRTF_HELP, None, saved));
            }
            if let Some(e) = cvars.get(HRTF_LOW_CVAR) {
                rows.extend(cvar_row(e, HRTF_LOW_CVAR, HRTF_LOW_TITLE, HRTF_LOW_HELP, None, saved));
            }
        }
        out.push((page.title_key.as_deref().map(words).unwrap_or_else(|| page.name.to_uppercase()).to_uppercase(), rows));
    }
    out
}

/// BULLET HOLES' help (par+: launcher_options)
pub const BULLET_HOLES_HELP: &str = "How many holes a level keeps before the oldest is replaced, up to 400.";

/// The group of the added settings no menu has (par+: launcher_options)
pub const MORE_GROUP: &str = "MORE EXTRAS";

/// The added settings no menu has: the setting, its title and its help. One that only works with another setting on says so
pub const MORE_EXTRAS: [(&str, &str, &str); 19] = [
    ("hostage_flash", "Flashbangs stun hostages", "A flashbang also stuns a hostage who is up, when playing alone. Off: it leaves him be."),
    ("hear_through_walls", "Terrorists hear through walls", "Gunfire, blasts and hits carry faintly through walls. Off: only along rooms and doorways."),
    ("walk_to_any_sound", "Terrorists check every sound", "Terrorists go to see any sound they hear, and give up after 10 seconds. Off: as before."),
    ("panic_to_cover", "Panic runs to cover", "A badly panicking terrorist runs to near cover. Off: to the level's one panic spot."),
    ("room_centre_patrol", "Patrol from room to room", "Patrolling terrorists walk to one room's middle after another. Off: from spot to spot."),
    ("snipe_anywhere", "Snipe here", "A Snipe order needs no target: the team covers the way you face. Off: it needs a target."),
    ("team_wait_arcs", "Waiting teammates cover arcs", "A teammate with nothing to watch faces his place's arc. Off: he keeps the way he faces."),
    ("team_search_help", "Search help", "Helps a searching team find the last terrorists. Off: it must look."),
    ("team_walk_through", "Teammates pass through each other", "AI teammates walk through each other, so doors and halls do not jam. Off: they are solid."),
    ("watch_late_finish", "Watched teams finish the mission", "In a mission you only watch, teams whose plans are done go on to finish it. Off: they stop."),
    ("pad_analog_walk", "Stick sets walking speed", "With a pad, a light push of the left stick creeps and a full one walks. Off: one pace."),
    ("hud_map", "Small map on the modern HUD", "Modern HUD only, playing alone: a small map with its zoom and full-map keys. Off: no map."),
    ("lan_hunt", "Terrorists left in shared hunts", "A hunt played over a network shows the terrorists left, and says when it is won. Off: no words."),
    ("fire_mode_announce", "Say the fire mode", "The fire mode key writes FIRE MODE and the mode on the screen. Off: no words."),
    ("cam3p_modern", "Over-the-shoulder camera", "The third-person view sits over the man's shoulder and aims with him. Off: as the original."),
    ("cam3p_back", "Shoulder camera: distance", "How far behind the head. Needs Over-the-shoulder camera on."),
    ("cam3p_up", "Shoulder camera: height", "How far above the head. Needs Over-the-shoulder camera on."),
    ("cam3p_side", "Shoulder camera: to the side", "How far to the side of the head. Needs Over-the-shoulder camera on."),
    ("cam3p_left", "Shoulder camera: left shoulder", "Over the left shoulder instead of the right. Needs Over-the-shoulder camera on."),
];

/// The added settings the launcher leaves out on purpose: debug records, test tools and work not ready for players
pub const LEFT_OUT: [&str; 9] = ["viewmodel_ads", "hitch_ms", "tactical_maps", "testrun_card_size", "elite_player_senses", "elite_night_dark", "elite_night_hold", "viewmodel_arms", "viewmodel_arms_fov"];

/// The name of the launcher's group for the in-game window's tab `text` (GAMEPLAY+ is GAMEPLAY EXTRAS)
fn tab_group_name(text: &str) -> String {
    text.strip_suffix('+').map_or_else(|| text.to_string(), |t| format!("{t} EXTRAS"))
}

/// The groups of the added settings, after the game's pages (par+: launcher_options): one for each of the in-game
/// window's added tabs (`shell::EXTRA_TABS`: its rows, lines and tips), then `MORE_EXTRAS`. A setting one of the
/// launcher's own groups has too keeps that row's steps and Stock, so both show one value
pub fn extra_rows(cvars: &crate::cvar::Table, o: &Options, saved: &dyn Fn(&str) -> Option<String>) -> Vec<(String, Vec<Row>)> {
    let own: Vec<Row> = [PLAY, DISPLAY].iter().flat_map(|g| group_rows(*g, o, saved)).filter(|r| matches!(r.store, Store::Rr(_))).collect();
    let why = if cvars.entries.is_empty() { NO_TABLE } else { NOT_USED };
    let row = |cvar: &'static str, title: &str, help: Option<&str>| {
        let entry = cvars.get(cvar);
        let help = help.map(str::to_string).or_else(|| crate::shell::tooltip::ours(cvar).map(str::to_string)).or_else(|| entry.map(|e| e.description.clone())).unwrap_or_default();
        if let Some(mut r) = own.iter().find(|r| r.key == cvar).cloned() {
            r.title_key_or_text = title.to_string();
            r.help = help;
            return r;
        }
        entry.and_then(|e| cvar_row(e, cvar, title, &help, None, saved)).unwrap_or_else(|| greyed(cvar, title, why))
    };
    let mut out: Vec<(String, Vec<Row>)> = crate::shell::EXTRA_TABS
        .iter()
        .map(|(_, text, lines)| (tab_group_name(text), lines.iter().filter(|(cvar, _)| !cvar.is_empty()).map(|(cvar, line)| row(cvar, line, None)).collect()))
        .collect();
    out.push((MORE_GROUP.to_string(), MORE_EXTRAS.iter().map(|(cvar, title, help)| row(cvar, title, Some(help))).collect()));
    out
}

/// What a number row's value is, so that it is shown in a unit a player knows
#[derive(Clone, Copy)]
enum Unit {
    Count,
    /// A part of one, as a percentage
    Percent,
    /// Times the default
    Times,
    Degrees,
    Seconds,
    /// Map units, as metres
    Metres,
    /// No unit a player knows
    None,
}

fn unit(key: &str) -> Unit {
    match key {
        "bullet_holes" => Unit::Count,
        "aim_fov_scale" | "hud_scale" | "hud_strip_scale" | "hud_strip_opacity" => Unit::Percent,
        k if k.ends_with("_volume") => Unit::Percent,
        "sensitivity" => Unit::Times,
        "fov" | "viewmodel_fov" | "hrtf_low_angle" => Unit::Degrees,
        "aim_time" => Unit::Seconds,
        "cam3p_back" | "cam3p_up" | "cam3p_side" => Unit::Metres,
        _ => Unit::None,
    }
}

/// A number to two places, without trailing zeros
fn short(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The setting's value at the slider level `n`: what rr's config holds when that is this level, else what the level
/// writes
fn slid(row: &Row, (min, max, default): (f32, f32, f32), n: f32) -> f32 {
    let at = |level: f32| (level - n).abs() <= SAME;
    match (row.exact, row.origin.stock()) {
        (Some(e), _) if at(e.level) => e.value,
        (Some(e), Value::Num(stock)) if at(*stock) => e.stock,
        _ => crate::shell::slider_value(row.key, n.round() as i32, min, max, default),
    }
}

/// The number `n` of the row as the page shows it: in the setting's unit, else a slider's notch of its twenty
pub fn shown_number(row: &Row, n: f32) -> String {
    let v = row.slider.map_or(n, |range| slid(row, range, n));
    match unit(row.key) {
        Unit::Count => format!("{v:.0}"),
        Unit::Percent => format!("{:.0}%", v * 100.0),
        Unit::Times => format!("{}x", short(v / row.slider.map_or(1.0, |(_, _, default)| default))),
        Unit::Degrees => format!("{v:.0}\u{b0}"),
        Unit::Seconds => format!("{} s", short(v)),
        Unit::Metres => format!("{} m", short(v / crate::waypoint::UNITS_PER_METRE)),
        Unit::None if row.slider.is_some() => format!("{n:.0} of {LEVELS:.0}"),
        Unit::None => match row.kind {
            Kind::Range { step, .. } if step >= 1.0 => format!("{n:.0}"),
            _ => format!("{n:.2}"),
        },
    }
}

/// The row value for a number typed in the unit the row shows (with or without it): a slider takes its nearest notch.
/// None for text that holds no number
pub fn typed_number(row: &Row, text: &str) -> Option<f32> {
    let number = text.split(" of ").next()?.trim().trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.').trim();
    let n: f32 = number.parse().ok().filter(|n: &f32| n.is_finite())?;
    let v = match unit(row.key) {
        Unit::Percent => n / 100.0,
        Unit::Times => n * row.slider.map_or(1.0, |(_, _, default)| default),
        Unit::Metres => n * crate::waypoint::UNITS_PER_METRE,
        Unit::None => return Some(n),
        Unit::Count | Unit::Degrees | Unit::Seconds => n,
    };
    Some(match row.slider {
        Some((min, max, default)) => crate::shell::slider_level(row.key, v, min, max, default) as f32,
        None => v,
    })
}

/// A greyed row, `title` over the words that say why
fn greyed(key: &'static str, title: &str, why: &str) -> Row {
    let mut r = Row::new(key, title, why, Kind::Text, Origin::Original(Value::Word(String::new())), Store::Launcher);
    r.inert = true;
    r
}

/// The row of rr's setting `e` (None for a kind a row cannot show): a switch, a slider's level, a choice with the
/// game's words (`labels`) or rr's own, at the value `saved` holds
fn cvar_row(e: &crate::cvar::TableEntry, key: &'static str, title: &str, help: &str, labels: Option<Vec<String>>, saved: &dyn Fn(&str) -> Option<String>) -> Option<Row> {
    use crate::cvar::{TableKind, TableOrigin};
    let now = saved(&e.name);
    let pair = |f: &dyn Fn(&str) -> Option<Value>| match &e.origin {
        TableOrigin::Enhancement { original, enhanced } => f(original).zip(f(enhanced)).map(|(original, enhanced)| Origin::Enhancement { original, enhanced }),
        _ => None,
    };
    let mut exact = None;
    let (kind, origin, value, slider, shown) = match &e.kind {
        TableKind::Bool { default } => {
            let read = |w: &str| match w.trim() {
                "1" => Some(Value::Bool(true)),
                "0" => Some(Value::Bool(false)),
                w if w.eq_ignore_ascii_case("true") => Some(Value::Bool(true)),
                w if w.eq_ignore_ascii_case("false") => Some(Value::Bool(false)),
                _ => None,
            };
            let origin = pair(&read).unwrap_or(Origin::Original(Value::Bool(*default)));
            (Kind::Toggle, origin, now.as_deref().and_then(read).or(Some(Value::Bool(*default))), None, Vec::new())
        }
        TableKind::Float { min, max, default, min_open } => {
            let (min, max, default, open) = (*min, *max, *default, *min_open);
            // A value rr refuses (outside its range, or at an open least) is not what it plays: it plays its default
            let takes = |v: f32| v.is_finite() && v <= max && (v > min || (!open && v == min));
            let notch = |v: f32| crate::shell::slider_level(&e.name, v, min, max, default) as f32;
            let read = |w: &str| w.trim().parse::<f32>().ok().filter(|v| takes(*v));
            let origin = pair(&|w| read(w).map(|v| Value::Num(notch(v)))).unwrap_or(Origin::Original(Value::Num(notch(default))));
            let played = now.as_deref().and_then(read).unwrap_or(default);
            let stock = match &e.origin {
                TableOrigin::Enhancement { original, .. } => read(original).unwrap_or(default),
                _ => default,
            };
            exact = Some(Exact { level: notch(played), value: played, stock });
            (Kind::Range { min: 0.0, max: LEVELS, step: 1.0 }, origin, Some(Value::Num(notch(played))), Some((min, max, default)), Vec::new())
        }
        TableKind::Int { count, default, choices } => {
            let names: Vec<String> = if choices.len() == *count { choices.clone() } else { (0..*count).map(|k| k.to_string()).collect() };
            let pick = |w: &str| {
                let w = w.trim();
                w.parse::<usize>().ok().and_then(|k| names.get(k).cloned()).or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(w)).cloned()).map(Value::Word)
            };
            let stock = names.get(*default).cloned().map(Value::Word)?;
            let origin = pair(&pick).unwrap_or(Origin::Original(stock));
            let value = now.as_deref().and_then(pick).or_else(|| names.get(*default).cloned().map(Value::Word));
            (Kind::Choice(names.clone()), origin, value, None, labels.filter(|l| l.len() == names.len()).unwrap_or_default())
        }
        TableKind::Name { default, names, choices } => {
            let pick = |w: &str| names.iter().find(|n| n.eq_ignore_ascii_case(w.trim())).cloned().map(Value::Word);
            let origin = pair(&pick).unwrap_or(Origin::Original(Value::Word(default.clone())));
            let shown = labels.filter(|l| l.len() == names.len()).unwrap_or_else(|| if choices.len() == names.len() { choices.clone() } else { Vec::new() });
            // The table has no aliases: the readout's old on and off are read here as rr reads them
            let old = |w: &str| crate::perf_panel::MODE_ALIASES.iter().find(|(old, _)| e.name == "hud_dev" && old.eq_ignore_ascii_case(w.trim())).and_then(|(_, now)| pick(now));
            let value = now.as_deref().and_then(|w| pick(w).or_else(|| old(w))).or_else(|| Some(Value::Word(default.clone())));
            (Kind::Choice(names.clone()), origin, value, None, shown)
        }
        TableKind::Text { .. } => return None,
    };
    let mut row = Row::new(key, title, help, kind, origin, Store::Rr(key));
    row.slider = slider;
    row.exact = exact;
    row.labels = shown;
    if let Some(v) = value {
        let _ = row.set(v);
    }
    Some(row)
}

/// Writes a row of rr's setting at the value `v` (held as the row holds it): a switch as 1 or 0, a slider's level as
/// the value rr's setting takes at it, a choice as its word. DETAIL LEVEL also writes its preset, as the game's list
/// does (`shell::detail_preset`). rr's config is read again first (`write_rr`)
pub fn write_row(file: &Path, row: &Row, v: &Value) -> Result<(), String> {
    let Store::Rr(name) = row.store else { return Err(format!("{} is not rr's", row.key)) };
    let mut r = row.clone();
    r.set(v.clone())?;
    let mut lines: Vec<(&str, String)> = Vec::new();
    match (row.slider, r.value()) {
        (Some((min, max, default)), Value::Num(level)) => {
            // Stock's notch writes Stock's exact value, which may lie between two notches
            let stock = row.exact.filter(|_| Value::Num(level) == *row.origin.stock()).map(|e| e.stock);
            lines.push((name, stock.unwrap_or_else(|| crate::shell::slider_value(name, level.round() as i32, min, max, default)).to_string()));
        }
        (_, v) => {
            lines.push((name, rr_word(&v)));
            if let (Some(with), Value::Bool(_)) = (crate::shell::turned_with(name), &v) {
                lines.push((with, rr_word(&v)));
            }
            if let (Kind::Choice(words), "detail_level", Value::Word(w)) = (&row.kind, name, &v) {
                let level = words.iter().position(|x| x == w).unwrap_or(0);
                lines.extend(crate::shell::detail_preset(level).into_iter().map(|(cvar, value)| (cvar, value.to_string())));
            }
        }
    }
    // One change: the setting and all of its preset, or none of it
    let pairs: Vec<(&str, &str)> = lines.iter().map(|(n, v)| (*n, v.as_str())).collect();
    crate::config::set_values(file, &pairs)
}

/// Puts a launcher row's value into the options `o`; false when the row is not the launcher's or the word is refused
pub fn apply_launcher(o: &mut Options, row: &Row) -> bool {
    row.store == Store::Launcher && o.set_word(row.key, &row.value().word())
}

/// Writes `name value` into rr's config at `file`, read again first so every other line stays as rr last wrote it (a
/// missing file is made, with its folder; one that cannot be read is not written over)
pub fn write_rr(file: &Path, name: &str, v: &Value) -> Result<(), String> {
    crate::config::set_values(file, &[(name, &rr_word(v))])
}

/// A value as rr's config keeps it: an on / off setting as 1 or 0
fn rr_word(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        v => v.word(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::launcher::options::Options;

    fn toggle_row() -> Row {
        Row::new("unlock_all_levels", "Unlock every level", "", Kind::Toggle, Origin::Enhancement { original: Value::Bool(false), enhanced: Value::Bool(false) }, Store::Launcher)
    }

    /// A table with the sliders the tests read, at the ranges and defaults rr gives them
    #[test]
    fn the_frame_rate_row_offers_the_four_choices_and_reads_an_old_saved_1_as_full() {
        use crate::cvar::{TableEntry, TableKind, TableOrigin};
        let words = |w: [&str; 4]| w.map(str::to_string).to_vec();
        let entry = TableEntry {
            name: "hud_dev".into(), description: String::new(), archived: true,
            origin: TableOrigin::Enhancement { original: "off".into(), enhanced: "off".into() },
            kind: TableKind::Name { default: "off".into(), names: words(crate::perf_panel::MODE_NAMES), choices: words(crate::perf_panel::MODE_CHOICES) },
        };
        for (saved, means) in [(None, "off"), (Some("1"), "full"), (Some("true"), "full"), (Some("0"), "off"), (Some("compact"), "compact")] {
            let row = cvar_row(&entry, "hud_dev", "FRAME RATE", "", None, &|_| saved.map(str::to_string)).expect("a row");
            assert_eq!(row.value(), Value::Word(means.into()), "{saved:?}");
            assert_eq!(row.labels, words(crate::perf_panel::MODE_CHOICES));
        }
    }

    fn sliders() -> crate::cvar::Table {
        use crate::cvar::{Table, TableEntry, TableKind, TableOrigin};
        let float = |name: &str, min: f32, max: f32, default: f32, origin| TableEntry { name: name.into(), description: String::new(), archived: true, origin, kind: TableKind::Float { min, max, min_open: false, default } };
        let own = || TableOrigin::Original;
        let added = |v: &str| TableOrigin::Enhancement { original: v.into(), enhanced: v.into() };
        Table { entries: vec![
            float("bullet_holes", 0.0, 400.0, 240.0, own()),
            float("master_sound_volume", 0.0, 1.0, 1.0, own()),
            float("sensitivity", 0.0, 10.0, 0.1, own()),
            float("fov", 30.0, 150.0, 90.0, own()),
            float("aim_time", 0.0, 2.0, 0.15, added("0.15")),
            float("aim_fov_scale", 0.25, 1.0, 1.0, added("1")),
            float("aim_assist", 0.0, 3.0, 2.0, TableOrigin::Enhancement { original: "0".into(), enhanced: "2".into() }),
            float("cam3p_back", 30.0, 400.0, 125.0, added("125")),
        ] }
    }

    fn slider(name: &str, saved: Option<&str>) -> Row {
        let t = sliders();
        cvar_row(t.get(name).unwrap(), intern(name), name, "", None, &|_| saved.map(str::to_string)).unwrap()
    }

    fn shown(name: &str, saved: Option<&str>) -> String {
        let r = slider(name, saved);
        let Value::Num(n) = r.value() else { panic!("{name} is no number") };
        shown_number(&r, n)
    }

    #[test]
    fn a_sliders_number_says_what_it_is() {
        assert_eq!(shown("bullet_holes", Some("400")), "400");
        // What rr keeps, also when it is between two notches
        assert_eq!(shown("bullet_holes", Some("250")), "250");
        assert_eq!(shown("bullet_holes", None), "240");
        assert_eq!(shown("master_sound_volume", Some("0.55")), "55%");
        assert_eq!(shown("sensitivity", None), "1x");
        assert_eq!(shown("fov", None), "90\u{b0}");
        assert_eq!(shown("aim_time", None), "0.15 s");
        assert_eq!(shown("aim_fov_scale", Some("0.8125")), "81%");
        assert_eq!(shown("cam3p_back", None), "1.25 m");
        // No unit a player knows: the notch of the twenty
        assert_eq!(shown("aim_assist", None), "13 of 20");
    }

    #[test]
    fn a_number_typed_in_the_rows_unit_takes_the_nearest_notch() {
        for (name, typed, level) in [("bullet_holes", "300", 15.0), ("master_sound_volume", "50%", 10.0), ("fov", "96", 11.0), ("aim_assist", "7", 7.0), ("aim_assist", "7 of 20", 7.0), ("cam3p_back", "4 m", 20.0)] {
            assert_eq!(typed_number(&slider(name, None), typed), Some(level), "{name} {typed}");
        }
        assert_eq!(typed_number(&slider("fov", None), "wide"), None);
    }

    #[test]
    fn a_setting_not_saved_shows_what_the_engine_plays_and_stock_writes_the_exact_stock_value() {
        // aim_assist starts on by default: shown so, and changed from Stock
        let assist = slider("aim_assist", None);
        assert!(assist.changed(), "{:?}", assist.value());
        // aim_time's stock sits between two notches: back to Stock writes it exactly
        let time = slider("aim_time", Some("1"));
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        write_row(&cfg, &time, time.origin.stock()).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg), "aim_time").as_deref(), Some("0.15"));
    }

    #[test]
    fn every_launcher_key_has_an_origin_and_defaults_to_the_original() {
        let o = Options::default();
        let rr = |_: &str| None;
        for g in 0..GROUPS.len() {
            for row in group_rows(g, &o, &rr) {
                // Only the enhancements that start on start CHANGED
                assert_eq!(row.changed(), options::ON_FROM_THE_START.contains(&row.key), "{} starts changed: {}", row.key, row.changed());
                if row.store == Store::Launcher && row.kind != Kind::Action {
                    assert!(Options::ORIGINS.iter().any(|(n, _)| *n == row.key), "{} is no option of the file", row.key);
                }
            }
        }
        // Every option of the file is a row of a group
        let keys: Vec<&str> = (0..GROUPS.len()).flat_map(|g| group_rows(g, &o, &rr)).map(|r| r.key).collect();
        for (name, _) in Options::ORIGINS.iter() {
            assert!(keys.contains(name), "{name} has no row");
        }
    }

    #[test]
    fn the_same_map_plans_row_is_rrs_setting_on_unless_the_config_says_off() {
        let o = Options::default();
        let row = |saved: Option<&'static str>| group_rows(PLAY, &o, &move |n| saved.filter(|_| n == "map_plans").map(str::to_string)).into_iter().find(|r| r.key == "map_plans").expect("a map_plans row");
        assert_eq!((row(None).value(), row(None).store), (Value::Bool(true), Store::Rr("map_plans")));
        assert_eq!(row(Some("0")).value(), Value::Bool(false));
        assert_eq!(row(Some("1")).value(), Value::Bool(true));
        assert!(row(None).help.contains("Off:"), "{}", row(None).help);
    }

    #[test]
    fn the_fire_teams_row_stands_by_the_hunt_row_and_is_the_games_setting_off_at_first() {
        let o = Options::default();
        let row = |saved: Option<&'static str>| group_rows(PLAY, &o, &move |n| saved.filter(|_| n == "hunt_teams").map(str::to_string)).into_iter().find(|r| r.key == "hunt_teams").expect("a hunt_teams row");
        assert_eq!((row(None).value(), row(None).store), (Value::Bool(false), Store::Rr("hunt_teams")));
        assert_eq!(row(Some("1")).value(), Value::Bool(true));
        assert!(row(None).help.contains("Off:"), "{}", row(None).help);
        let keys: Vec<&str> = group_rows(PLAY, &o, &|_| None).iter().map(|r| r.key).collect();
        let at = keys.iter().position(|k| *k == "hunt_extra_maps").unwrap();
        assert_eq!(keys[at + 1], "hunt_teams");
    }

    #[test]
    fn changed_follows_the_value_and_y_sets_it_back() {
        let mut r = toggle_row();
        assert!(!r.changed());
        r.set(Value::Bool(true)).unwrap();
        assert!(r.changed());
        assert_eq!(r.value(), Value::Bool(true));
        r.reset();
        assert!(!r.changed());
        assert_eq!(r.value(), Value::Bool(false));
        // A value of the wrong kind is refused and changes nothing
        assert!(r.set(Value::Num(3.0)).is_err());
        assert_eq!(r.value(), Value::Bool(false));
    }

    #[test]
    fn a_choice_takes_only_its_words_and_steps_round() {
        let mut r = Row::new("difficulty_default", "", "", Kind::Choice(vec!["stock".into(), "easy".into(), "hard".into()]), Origin::Original(Value::Word("stock".into())), Store::Launcher);
        assert!(r.set(Value::Word("insane".into())).is_err());
        assert_eq!(r.stepped(true), Some(Value::Word("easy".into())));
        r.set(Value::Word("hard".into())).unwrap();
        assert_eq!(r.stepped(true), Some(Value::Word("stock".into())), "the last steps round to the first");
        assert_eq!(r.stepped(false), Some(Value::Word("easy".into())));
    }

    #[test]
    fn a_range_value_is_kept_in_its_range_and_its_steps_land_on_the_grid() {
        let mut r = Row::new("hud_max_aspect", "", "", Kind::Range { min: 0.0, max: 6.0, step: 0.1 }, Origin::Original(Value::Num(16.0 / 9.0)), Store::Rr("hud_max_aspect"));
        assert!(!r.changed(), "the stock value off the grid is still stock");
        r.set(Value::Num(9.0)).unwrap();
        assert_eq!(r.value(), Value::Num(6.0), "clamped to the top");
        r.reset();
        assert_eq!(r.stepped(true), Some(Value::Num(1.8)));
        assert_eq!(r.stepped(false), Some(Value::Num(1.7)));
        r.set(Value::Num(0.0)).unwrap();
        assert_eq!(r.stepped(false), None, "no step below the bottom");
        assert_eq!(Value::Num(2.4000001), Value::Num(2.4), "a float's rounding is the same value");
    }

    #[test]
    fn y_on_an_unchanged_row_does_nothing() {
        let mut r = toggle_row();
        assert!(!r.reset_if_changed(), "an unchanged row was set back");
        r.set(Value::Bool(true)).unwrap();
        assert!(r.reset_if_changed());
        assert!(!r.changed());
    }

    #[test]
    fn display_has_the_rr_values_an_ultrawide_screen_needs() {
        let o = Options::default();
        let keys: Vec<(&str, Store)> = group_rows(DISPLAY, &o, &|_| None).into_iter().map(|r| (r.key, r.store)).collect();
        for cvar in ["fov", "hud_scale", "hud_max_aspect"] {
            assert!(keys.contains(&(cvar, Store::Rr(cvar))), "DISPLAY has no {cvar}");
        }
        // The owner's 3440x1440 set reads back from rr's config as changed
        let saved = |name: &str| match name {
            "hud_max_aspect" => Some("2.4".to_string()),
            "hud_scale" => Some("0.8".to_string()),
            _ => None,
        };
        let rows = group_rows(DISPLAY, &o, &saved);
        let row = |k: &str| rows.iter().find(|r| r.key == k).unwrap();
        assert_eq!((row("hud_max_aspect").value(), row("hud_scale").value()), (Value::Num(2.4), Value::Num(0.8)));
        assert!(row("hud_max_aspect").changed() && row("hud_scale").changed() && !row("fov").changed());
        assert_eq!(row("fov").value(), Value::Num(crate::fov::DEFAULT_FOV));
    }

    #[test]
    fn the_huds_width_stops_at_16_9_and_a_narrower_saved_one_reads_as_16_9() {
        let row = |saved: &'static str| {
            let o = Options::default();
            group_rows(DISPLAY, &o, &|n: &str| (n == "hud_max_aspect").then(|| saved.to_string())).into_iter().find(|r| r.key == "hud_max_aspect").unwrap()
        };
        let least = Value::Num(16.0 / 9.0);
        let mut r = row("2");
        assert_eq!(r.stepped(false), Some(Value::Num(1.9)), "the steps stay on the tenths");
        while let Some(v) = r.stepped(false) {
            r.set(v).unwrap();
        }
        assert_eq!(r.value(), least);
        for bad in ["0", "0.3"] {
            assert_eq!(row(bad).value(), least, "saved as {bad}");
        }
    }

    #[test]
    fn a_launcher_row_writes_its_option_and_an_rr_row_writes_rr_config_keeping_the_rest() {
        let mut o = Options::default();
        let mut rows = group_rows(PLAY, &o, &|_| None);
        let r = rows.iter_mut().find(|r| r.key == "unlock_all_levels").unwrap();
        r.set(Value::Bool(true)).unwrap();
        assert!(apply_launcher(&mut o, r));
        assert!(o.unlock_all_levels);
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr").join("config.cfg");
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(&cfg, "bind w forward\nhud_scale 1.25\n").unwrap();
        write_rr(&cfg, "hud_max_aspect", &Value::Num(2.4)).unwrap();
        write_rr(&cfg, "hud_scale", &Value::Num(0.8)).unwrap();
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "bind w forward\nhud_scale 0.8\nhud_max_aspect 2.4\n");
        // rr's config missing: made with its folder
        let fresh = dir.path().join("new").join("config.cfg");
        write_rr(&fresh, "fov", &Value::Num(100.0)).unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "fov 100\n");
    }

    #[test]
    fn display_has_the_crosshair_pages_backgrounds() {
        let o = Options::default();
        let rows = group_rows(DISPLAY, &o, &|_| None);
        let r = rows.iter().find(|r| r.key == "crosshair_frames").expect("the row");
        assert_eq!((r.kind.clone(), r.value()), (Kind::Toggle, Value::Bool(true)));
        let mut off = o;
        assert!(off.set_word("crosshair_frames", "off"));
        assert!(!off.crosshair_frames);
        assert_eq!(off.word("crosshair_frames").as_deref(), Some("off"));
    }

    #[test]
    fn controls_has_the_button_prompts_the_game_controls_and_the_steam_notice() {
        let rows = group_rows(CONTROLS, &Options::default(), &|_| None);
        let keys: Vec<&str> = rows.iter().map(|r| r.key).collect();
        assert_eq!(keys, ["prompts", "game_controls", "pad_pointer", "pad_over_steam"]);
        assert_eq!((rows[2].value(), rows[2].changed()), (Value::Bool(true), true), "on from the start");
        assert_eq!(rows[0].kind, Kind::Choice(super::super::options::PROMPTS.iter().map(|w| w.to_string()).collect()));
        assert_eq!((rows[0].value(), rows[1].kind.clone()), (Value::Word("auto".into()), Kind::Action));
        assert!(!rows[1].changed(), "an action is never changed");
    }

    #[test]
    fn the_crosshair_group_is_a_slot_with_no_rows_of_its_own() {
        assert_eq!(GROUPS[CROSSHAIR], "CROSSHAIR");
        assert!(group_rows(CROSSHAIR, &Options::default(), &|_| None).is_empty());
    }

    /// The options window as menus.toml has it, cut down: one or two controls of each kind on GAME, SOUND, ADVANCED and
    /// MP SERVER, and MODS' box (Task 3's own group, never a game group here)
    pub(crate) const OPTIONS_TOML: &str = r#"[screens.options]
overlay = true
pages = [{ number = 0, name = "game", title_key = "OMW_GAME", tab = 83 }, { number = 1, name = "mods", title_key = "OMW_MODS", tab = 84 }, { number = 2, name = "sound", title_key = "OMW_SOUND", tab = 85 }, { number = 3, name = "graphics", title_key = "OMW_GRAPHICS", tab = 86 }, { number = 4, name = "advanced", title_key = "OMW_ADVANCED", tab = 87 }, { number = 6, name = "mp_server", title_key = "OMW_MP_SERVER", tab = 89 }]

[[screens.options.widgets]]
kind = "button"
id = 4
x = 181
y = 66
type = 1
bitmap = "opt_radio_btn"
text_key = "OMW_RECORD_MISSION"
tooltip_key = "OMW_RECORD_MISSION_TT"
page = "game"

[[screens.options.widgets]]
kind = "button"
id = 1
x = 181
y = 86
type = 1
bitmap = "opt_radio_btn"
text_key = "OMW_BLOOD"
tooltip_key = "OMW_BLOOD_TT"
page = "game"

[[screens.options.widgets]]
kind = "label"
id = -1
x = 206
y = 226
text_key = "OMW_MOUSE_SENSITIVITY"
page = "game"

[[screens.options.widgets]]
kind = "button"
id = 55
x = 457
y = 226
bitmap = "opt_larrow"
text_key = "OMW_MOUSE_SENSITIVITY_LEFT"
tooltip_key = "OMW_MOUSE_SENSITIVITY_LEFT_TT"
page = "game"

[[screens.options.widgets]]
kind = "button"
id = 56
x = 593
y = 226
bitmap = "opt_rarrow"
text_key = "OMW_MOUSE_SENSITIVITY_RIGHT"
tooltip_key = "OMW_MOUSE_SENSITIVITY_RIGHT_TT"
page = "game"

[[screens.options.widgets]]
kind = "label"
id = -1
x = 206
y = 286
text_key = "OMW_PREFERRED_RATE_OF_FIRE"
page = "game"

[[screens.options.widgets]]
kind = "dropdown"
id = 94
x = 461
y = 286
w = 142
h = 15
tooltip_key = "OMW_PREFERRED_RATE_OF_FIRE"
item_keys = ["OMW_RATE_OF_FIRE_FULL_AUTO", "OMW_RATE_OF_FIRE_THREE_ROUND", "OMW_RATE_OF_FIRE_SINGLE_ROUND", "OMW_RATE_OF_FIRE_SAFTEY"]
page = "game"

[[screens.options.widgets]]
kind = "button"
id = 13
x = 181
y = 386
type = 1
bitmap = "opt_radio_btn"
text_key = "OMW_DISABLE_DEFAULT_PRIMARY_ITEMS"
page = "mods"

[[screens.options.widgets]]
kind = "button"
id = 17
x = 181
y = 66
type = 1
bitmap = "opt_radio_btn"
text_key = "OMW_MASTER_SOUND"
tooltip_key = "OMW_MASTER_SOUND_TT"
page = "sound"

[[screens.options.widgets]]
kind = "button"
id = 57
x = 457
y = 66
bitmap = "opt_larrow"
text_key = "OMW_MS_LEFT"
tooltip_key = "OMW_MS_LEFT_TT"
page = "sound"

[[screens.options.widgets]]
kind = "label"
id = -1
x = 206
y = 106
text_key = "OMW_DETAIL_LEVEL"
page = "graphics"

[[screens.options.widgets]]
kind = "dropdown"
id = 100
x = 461
y = 106
w = 142
h = 15
tooltip_key = "OMW_DETAIL_LEVEL"
item_keys = ["OMW_DETAIL_LEVEL_LOW", "OMW_DETAIL_LEVEL_MEDIUM", "OMW_DETAIL_LEVEL_HIGH"]
page = "graphics"

[[screens.options.widgets]]
kind = "button"
id = 30
x = 181
y = 106
type = 1
bitmap = "opt_radio_btn"
text_key = "OMW_SHOW_WEATHERFX"
tooltip_key = "OMW_SHOW_WEATHERFX_TT"
page = "advanced"

[[screens.options.widgets]]
kind = "label"
id = -1
x = 206
y = 286
text_key = "OMW_BULLET_HOLES"
page = "advanced"

[[screens.options.widgets]]
kind = "button"
id = 73
x = 457
y = 286
bitmap = "opt_larrow"
text_key = "OMW_BH_LEFT"
tooltip_key = "OMW_BH_LEFT_TT"
page = "advanced"

[[screens.options.widgets]]
kind = "edit_box"
id = 104
x = 457
y = 65
page = "mp_server"

[[screens.options.widgets]]
kind = "label"
id = -1
x = 206
y = 66
text_key = "OMW_SERVER_NAME"
page = "mp_server"
"#;

    /// rr's settings as `rr --cvar-table` prints them, cut down to the fixture's
    pub(crate) fn table() -> crate::cvar::Table {
        use crate::cvar::{Table, TableEntry, TableKind, TableOrigin};
        let e = |name: &str, kind: TableKind| TableEntry { name: name.into(), description: format!("{name}'s line"), archived: true, origin: TableOrigin::Original, kind };
        let bool_of = |name: &str, default| e(name, TableKind::Bool { default });
        let float = |name: &str, min, max, default| e(name, TableKind::Float { min, max, min_open: false, default });
        Table { entries: vec![
            bool_of("blood", true),
            e("sensitivity", TableKind::Float { min: 0.0, max: 10.0, min_open: true, default: 0.1 }),
            e("rate_of_fire", TableKind::Int { count: 4, default: 0, choices: vec!["auto".into(), "burst".into(), "single".into(), "safety".into()] }),
            e("detail_level", TableKind::Int { count: 3, default: 1, choices: vec!["low".into(), "medium".into(), "high".into()] }),
            bool_of("master_sound", true),
            float("master_sound_volume", 0.0, 1.0, 1.0),
            float("bullet_holes", 0.0, 400.0, 240.0),
            bool_of("show_weatherfx", true),
            bool_of("sound_hrtf", true),
            TableEntry { origin: TableOrigin::Enhancement { original: "90".into(), enhanced: "20".into() }, ..float("hrtf_low_angle", 0.0, 90.0, 20.0) },
            bool_of("disable_default_primary", false),
            bool_of("r_fog", true),
        ] }
    }

    fn menus() -> crate::shell::layout::Menus {
        crate::shell::layout::Menus::parse(OPTIONS_TOML).unwrap()
    }

    fn rows_of(groups: &[(String, Vec<Row>)], group: &str) -> Vec<Row> {
        groups.iter().find(|(g, _)| g == group).unwrap_or_else(|| panic!("no group {group}")).1.clone()
    }

    #[test]
    fn every_options_page_widget_becomes_a_row_or_a_greyed_row() {
        let groups = game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None);
        let names: Vec<&str> = groups.iter().map(|(g, _)| g.as_str()).collect();
        assert_eq!(names, ["OMW_GAME", "OMW_SOUND", "OMW_GRAPHICS", "OMW_ADVANCED", "OMW_MP_SERVER"], "every page but MODS, in the window's order");
        let shown = |g: &str| rows_of(&groups, g).iter().map(|r| (r.key, r.inert)).collect::<Vec<_>>();
        // RECORD MISSION has no setting in rr: greyed
        assert_eq!(shown("OMW_GAME"), [("OMW_RECORD_MISSION", true), ("blood", false), ("sensitivity", false), ("rate_of_fire", false)]);
        // Each row of SOUND's, our own rows after them: 3D headphone sound
        assert_eq!(shown("OMW_SOUND"), [("master_sound", false), ("master_sound_volume", false), ("sound_hrtf", false), ("hrtf_low_angle", false)]);
        assert_eq!(shown("OMW_ADVANCED"), [("show_weatherfx", false), ("bullet_holes", false)]);
        assert_eq!(rows_of(&groups, "OMW_ADVANCED")[1].help, BULLET_HOLES_HELP);
        assert_eq!(shown("OMW_MP_SERVER"), [("OMW_SERVER_NAME", true)]);
        let game = rows_of(&groups, "OMW_GAME");
        assert_eq!((game[1].title_key_or_text.as_str(), game[1].help.as_str()), ("OMW_BLOOD", "OMW_BLOOD_TT"), "the option's words and its tip");
        assert_eq!(game[0].help, NOT_USED);
        assert_eq!(game[2].title_key_or_text, "OMW_MOUSE_SENSITIVITY", "a slider is named by the label on its row");
        assert_eq!(game[2].help, "", "the tip of a slider's left arrow is not the option's");
        assert_eq!(game[3].kind, Kind::Choice(vec!["auto".into(), "burst".into(), "single".into(), "safety".into()]));
        assert_eq!(game[3].labels, ["OMW_RATE_OF_FIRE_FULL_AUTO", "OMW_RATE_OF_FIRE_THREE_ROUND", "OMW_RATE_OF_FIRE_SINGLE_ROUND", "OMW_RATE_OF_FIRE_SAFTEY"]);
        let sound = rows_of(&groups, "OMW_SOUND");
        assert_eq!(sound[2].title_key_or_text, HRTF_TITLE);
        assert_eq!((sound[1].kind.clone(), sound[1].value()), (Kind::Range { min: 0.0, max: 20.0, step: 1.0 }, Value::Num(20.0)), "a slider's row holds its level");
        // Without rr's table there are no rows to build
        assert!(game_rows(&menus(), &crate::cvar::Table::default(), &|k| k.to_string(), &|_| None).iter().all(|(_, r)| r.iter().all(|r| r.inert)));
    }

    #[test]
    fn a_slider_writes_the_value_the_game_scales() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let groups = game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None);
        let holes = rows_of(&groups, "OMW_ADVANCED")[1].clone();
        assert_eq!(holes.value(), Value::Num(12.0), "240 is level 12");
        // BULLET HOLES: the level times 20
        write_row(&cfg, &holes, &Value::Num(3.0)).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "bullet_holes").as_deref(), Some("60"));
        let saved = |n: &str| crate::config::saved_value(&Ok(cfg.clone()), n);
        assert_eq!(rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &saved), "OMW_ADVANCED")[1].value(), Value::Num(3.0));
        // A volume: the level over 20
        let volume = rows_of(&groups, "OMW_SOUND")[1].clone();
        write_row(&cfg, &volume, &Value::Num(5.0)).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "master_sound_volume").as_deref(), Some("0.25"));
    }

    #[test]
    fn a_toggle_writes_its_cvar_and_rr_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let blood = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_GAME")[1].clone();
        assert_eq!(blood.value(), Value::Bool(true));
        write_row(&cfg, &blood, &Value::Bool(false)).unwrap();
        // rr's config keeps a switch as 0 or 1, the words its console takes
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "blood 0\n");
        let saved = |n: &str| crate::config::saved_value(&Ok(cfg.clone()), n);
        let again = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &saved), "OMW_GAME")[1].clone();
        assert_eq!(again.value(), Value::Bool(false));
        assert!(again.changed(), "off differs from the game's on");
    }

    #[test]
    fn the_launcher_rereads_rr_config_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        std::fs::write(&cfg, "fov \"90\"\n").unwrap();
        let blood = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_GAME")[1].clone();
        // rr wrote its config after the rows were read
        std::fs::write(&cfg, "fov \"100\"\nbind x jump\n").unwrap();
        write_row(&cfg, &blood, &Value::Bool(false)).unwrap();
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "fov \"100\"\nbind x jump\nblood 0\n");
    }

    #[test]
    fn typed_values_are_clamped_to_the_range() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let mut holes = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_ADVANCED")[1].clone();
        // A level past the slider's 20 is held at 20
        holes.set(Value::Num(25.0)).unwrap();
        assert_eq!(holes.value(), Value::Num(20.0));
        write_row(&cfg, &holes, &Value::Num(25.0)).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "bullet_holes").as_deref(), Some("400"));
    }

    #[test]
    fn detail_level_writes_its_preset_as_the_games_list_does() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let detail = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_GRAPHICS")[0].clone();
        assert_eq!(detail.key, "detail_level");
        write_row(&cfg, &detail, &Value::Word("low".into())).unwrap();
        let saved = |n: &str| crate::config::saved_value(&Ok(cfg.clone()), n);
        assert_eq!(saved("detail_level").as_deref(), Some("low"));
        for (name, v) in crate::shell::detail_preset(0) {
            assert_eq!(saved(name).and_then(|w| w.parse::<f32>().ok()), Some(v), "{name}");
        }
    }

    #[test]
    fn more_hunt_terrorists_writes_the_fire_teams_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let saved = |n: &str| crate::config::saved_value(&Ok(cfg.clone()), n);
        let row = |key| Row::new(key, key, "", Kind::Toggle, Origin::Original(Value::Bool(false)), Store::Rr(key));
        write_row(&cfg, &row("hunt_uncapped"), &Value::Bool(true)).unwrap();
        assert_eq!((saved("hunt_uncapped").as_deref(), saved("hunt_teams").as_deref()), (Some("1"), Some("1")));
        write_row(&cfg, &row("hunt_teams"), &Value::Bool(false)).unwrap();
        assert_eq!((saved("hunt_uncapped").as_deref(), saved("hunt_teams").as_deref()), (Some("1"), Some("0")));
        write_row(&cfg, &row("hunt_teams"), &Value::Bool(true)).unwrap();
        write_row(&cfg, &row("hunt_uncapped"), &Value::Bool(false)).unwrap();
        assert_eq!((saved("hunt_uncapped").as_deref(), saved("hunt_teams").as_deref()), (Some("0"), Some("0")));
    }

    #[test]
    fn a_saved_value_rr_refuses_shows_the_default_level() {
        // rr refuses 9999 for BULLET HOLES (0 to 400) and plays its default, 240: the row shows that, not the top level
        let saved = |n: &str| (n == "bullet_holes").then(|| "9999".to_string());
        let holes = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &saved), "OMW_ADVANCED")[1].clone();
        assert_eq!(holes.value(), Value::Num(12.0));
        assert!(!holes.changed());
        // A sensitivity at its open least is refused too
        let saved = |n: &str| (n == "sensitivity").then(|| "0".to_string());
        let sens = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &saved), "OMW_GAME")[2].clone();
        assert_eq!(sens.value(), sens.origin.stock().clone());
    }

    #[test]
    fn a_write_waits_for_rrs_save_and_keeps_its_lines() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        std::fs::write(&cfg, "fov 90\n").unwrap();
        // rr is saving: it holds the lock beside the file, then writes its own change and lets go
        let lock = dir.path().join("rr.cfg.lock");
        std::fs::write(&lock, "1").unwrap();
        let (f, l) = (cfg.clone(), lock.clone());
        let rr = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::write(&f, "fov 100\n").unwrap();
            std::fs::remove_file(&l).unwrap();
        });
        write_rr(&cfg, "blood", &Value::Bool(false)).unwrap();
        rr.join().unwrap();
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "fov 100\nblood 0\n", "neither change is lost");
        assert!(!lock.exists(), "the launcher let go of the lock");
    }

    #[test]
    fn a_detail_level_and_its_preset_are_one_write() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let detail = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_GRAPHICS")[0].clone();
        // A lock that is never let go: nothing is written, not even part of the preset
        std::fs::write(dir.path().join("rr.cfg.lock"), "1").unwrap();
        let lock = std::fs::File::options().write(true).open(dir.path().join("rr.cfg.lock")).unwrap();
        let keep = std::thread::spawn(move || {
            for _ in 0..80 {
                let _ = lock.set_modified(std::time::SystemTime::now());
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        assert!(write_row(&cfg, &detail, &Value::Word("low".into())).is_err());
        assert!(!cfg.exists(), "no part of it was written");
        drop(keep);
    }

    #[test]
    fn a_setting_saved_in_capitals_is_read_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        // rr takes a setting's name in any case
        std::fs::write(&cfg, "BLOOD 0\nfov 90\n").unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        let saved = |n: &str| crate::config::value_in(&text, n);
        let blood = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &saved), "OMW_GAME")[1].clone();
        assert_eq!(blood.value(), Value::Bool(false));
        write_rr(&cfg, "blood", &Value::Bool(true)).unwrap();
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "blood 1\nfov 90\n", "the line is replaced, not added to");
    }

    #[test]
    fn a_windows_game_dir_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        write_rr(&cfg, "game_dir", &Value::Word(r"D:\Games\Black Ops".into())).unwrap();
        assert_eq!(crate::config::saved_game_dir(&cfg), Some(std::path::PathBuf::from(r"D:\Games\Black Ops")));
    }

    #[test]
    fn the_headphone_sound_low_angle_follows_the_headphone_row() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("rr.cfg");
        let sound = rows_of(&game_rows(&menus(), &table(), &|k| k.to_string(), &|_| None), "OMW_SOUND");
        let low = sound.iter().position(|r| r.key == "hrtf_low_angle").expect("the low angle row");
        assert_eq!(sound[low - 1].key, "sound_hrtf", "right after 3D HEADPHONE SOUND");
        let row = sound[low].clone();
        assert_eq!(row.title_key_or_text, HRTF_LOW_TITLE);
        assert_eq!(row.kind, Kind::Range { min: 0.0, max: LEVELS, step: 1.0 });
        // Stock takes every sound from where it is (90 degrees, the top level); the addition starts at 20
        assert_eq!(row.origin, Origin::Enhancement { original: Value::Num(20.0), enhanced: Value::Num(4.0) });
        write_row(&cfg, &row, &Value::Num(20.0)).unwrap();
        assert_eq!(crate::config::saved_value(&Ok(cfg.clone()), "hrtf_low_angle").as_deref(), Some("90"));
    }
}
