//! The test run: lists of scenes that the game stages one after another, a card that says what
//! to check, a verdict from the player, and where the verdicts are kept for whoever reads them.
//!
//! A list is a TOML file in `test-runs/` (see its README). Everything here is plain data and
//! logic, so that it is tested without a window: the list format and its lint, which tests are
//! still to play, the results file, the run's state, and the text of the card. The client
//! (testrun_client.rs) stages the scenes and draws the card.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::binds::Input;
use crate::mission::Difficulty;
use crate::sim::squad::{Command, MAX_TEAM};
use crate::testrun_expect::{Check, Expect, Kind};
use crate::testrun_keys::{self, PadLabels};
use crate::testrun_picker::{PickItem, Picker};

type V3 = [f32; 3];

/// The lists that come with the program, used when no folder of lists is found
pub const BUILTIN: &[(&str, &str)] = &[
    ("ai-teammates.toml", include_str!("../test-runs/ai-teammates.toml")),
    ("elite.toml", include_str!("../test-runs/elite.toml")),
    ("weapons.toml", include_str!("../test-runs/weapons.toml")),
    ("smart-commands.toml", include_str!("../test-runs/smart-commands.toml")),
    ("grenades.toml", include_str!("../test-runs/grenades.toml")),
    ("effects-ab.toml", include_str!("../test-runs/effects-ab.toml")),
    ("ladders.toml", include_str!("../test-runs/ladders.toml")),
    ("lean-walk.toml", include_str!("../test-runs/lean-walk.toml")),
    #[cfg(feature = "viewmodel")]
    ("arms.toml", include_str!("../test-runs/arms.toml")),
    ("decals.toml", include_str!("../test-runs/decals.toml")),
    ("qa.toml", include_str!("../test-runs/qa.toml")),
    ("doors.toml", include_str!("../test-runs/doors.toml")),
    ("missions.toml", include_str!("../test-runs/missions.toml")),
    ("hud.toml", include_str!("../test-runs/hud.toml")),
    ("hud-text.toml", include_str!("../test-runs/hud-text.toml")),
    ("controls.toml", include_str!("../test-runs/controls.toml")),
    ("teams.toml", include_str!("../test-runs/teams.toml")),
    ("plans.toml", include_str!("../test-runs/plans.toml")),
    ("search.toml", include_str!("../test-runs/search.toml")),
    ("gadgets.toml", include_str!("../test-runs/gadgets.toml")),
    ("action-bar.toml", include_str!("../test-runs/action-bar.toml")),
    ("sky.toml", include_str!("../test-runs/sky.toml")),
    ("sound.toml", include_str!("../test-runs/sound.toml")),
    ("terrorist-ai.toml", include_str!("../test-runs/terrorist-ai.toml")),
    ("menus.toml", include_str!("../test-runs/menus.toml")),
    ("tooltips.toml", include_str!("../test-runs/tooltips.toml")),
    ("night-vision.toml", include_str!("../test-runs/night-vision.toml")),
    ("looks.toml", include_str!("../test-runs/looks.toml")),
    ("fonts.toml", include_str!("../test-runs/fonts.toml")),
    ("language-reticles.toml", include_str!("../test-runs/language-reticles.toml")),
    ("casings.toml", include_str!("../test-runs/casings.toml")),
    ("textures.toml", include_str!("../test-runs/textures.toml")),
    ("death-view.toml", include_str!("../test-runs/death-view.toml")),
    ("line-of-fire.toml", include_str!("../test-runs/line-of-fire.toml")),
    ("damage.toml", include_str!("../test-runs/damage.toml")),
    ("death-falls.toml", include_str!("../test-runs/death-falls.toml")),
    ("handling.toml", include_str!("../test-runs/handling.toml")),
    ("fire-modes.toml", include_str!("../test-runs/fire-modes.toml")),
    ("clipping.toml", include_str!("../test-runs/clipping.toml")),
    ("soft-sprites.toml", include_str!("../test-runs/soft-sprites.toml")),
    ("hunts.toml", include_str!("../test-runs/hunts.toml")),
    ("hunt-options.toml", include_str!("../test-runs/hunt-options.toml")),
    ("tactical.toml", include_str!("../test-runs/tactical.toml")),
    ("hud-original.toml", include_str!("../test-runs/hud-original.toml")),
    ("testrun.toml", include_str!("../test-runs/testrun.toml")),
];

/// Seconds of game time between the pictures of a check's clip (`--clip`)
pub const CLIP_EVERY: f32 = 0.1;

/// The longest a check line may be, and the most there may be
pub const CHECK_WIDTH: usize = 60;
pub const CHECK_LINES: usize = 3;
/// How long a title may be
pub const TITLE_WIDTH: usize = 50;
/// The longest a note may be
pub const NOTE_WIDTH: usize = 160;

/// The punctuation a list's text may use, besides letters and digits: what every face of the card
/// draws, down to its last fallback, the HUD's dot capitals (`card_font`)
pub const FONT_PUNCTUATION: &str = crate::card_font::CAPS_PUNCTUATION;

// ---------------------------------------------------------------------------------------------
// The list format

/// What one step of a scene does
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(f32),
    /// The player to a spot (the feet, in map space) facing `yaw` degrees
    Pos { at: V3, yaw: f32 },
    /// The team beside the player
    Team(usize),
    /// Member `n` (from 1) of the team to a spot (the feet, in map space)
    Member { n: usize, at: V3 },
    /// Member `n` is shot dead, and the rest of the team go on without them
    Down(usize),
    /// Member `n` (from 1) of another team, by the plan's team number, is shot dead
    DownOther { team: u32, n: usize },
    /// The player's own operative is shot dead: the team takes over
    DownMe,
    /// What the level's own terrorists do: stand where its mission puts them, or are left out
    Terrorists { keep: bool },
    /// One armed terrorist, from the mission's own, at a spot, facing `yaw`; aware, or not; and
    /// going to see what it hears (the rules of engagement Investigate), or standing its ground
    Terrorist { at: V3, yaw: f32, aware: bool, investigate: bool },
    Hostage(V3),
    /// The mission's terrorists but one are shot dead where they stand, and that one is put at a spot facing `yaw`
    /// (the mission's rules stay on, so killing it ends a mission whose condition is every terrorist)
    LastTerrorist { at: V3, yaw: f32 },
    /// The mission's terrorists but the one that carries frag grenades are shot dead where they
    /// stand; he stays where the mission put him (the mission's rules stay on)
    OnlyGrenadier,
    Order(Command),
    /// The player turns toward a point
    Look(V3),
    Key { input: Input, down: bool },
    /// Keys held for a time: W, A, S and D move, R walks (+walk), C crouches
    Walk { secs: f32, keys: String },
    Console(String),
    God(bool),
    /// A shell card: a pad button pressed and let go (`pad up|down|left|right|a|b|lb|rb`)
    Pad(Input),
    /// A shell card: the main mouse button pressed and let go at a point of the 640x480 grid
    Click([f32; 2]),
    /// A shell card: the pointer moved to a point of the 640x480 grid, no button pressed
    Point([f32; 2]),
}

/// Where the card sits
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    #[default]
    TopRight,
    TopLeft,
    BottomRight,
    BottomLeft,
}

impl Corner {
    fn parse(s: &str) -> Option<Corner> {
        Some(match s {
            "top-right" => Corner::TopRight,
            "top-left" => Corner::TopLeft,
            "bottom-right" => Corner::BottomRight,
            "bottom-left" => Corner::BottomLeft,
            _ => return None,
        })
    }
}

/// Who judges a card: the tester's eyes, the tester's ears, or nobody (its expect lines decide)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judge {
    Eyes,
    Ears,
    None,
}

impl Judge {
    pub fn parse(s: &str) -> Option<Judge> {
        match s {
            "eyes" => Some(Judge::Eyes),
            "ears" => Some(Judge::Ears),
            "none" => Some(Judge::None),
            _ => None,
        }
    }
}

/// The keys a follower (`same_scene`) takes from its head and so may not set
const SCENE_KEYS: &[&str] = &["level", "difficulty", "team", "plan_teams", "mission", "terrorists", "hunt_safe_distance", "hunt_uncapped", "seed", "steps", "expect", "free_play", "keep_level", "shell", "hurt", "rules_off"];

/// The sim rules a card may turn off for its own game (`rules_off`): the ones that have two ways to
/// play, so a tester can feel one against the other. `hunt_roe` also turns off the hostage rule of recording version 97
/// (`recording::Rules::hostage_enemy`), the hunt step's rule of version 98 (`recording::Rules::hunt_holds`), the
/// remembered-threat rule of version 99 (`recording::Rules::advance_retarget`), the radio's lines of version 100
/// (`recording::Rules::radio_lines`), the GrenadeLocation rule of version 101 (`recording::Rules::grenade_location`), the
/// walk sweep's rule of version 102 (`recording::Rules::walk_sweep`), the area floors' rule of version 103
/// (`recording::Rules::area_floors`) and men passing each other as the original's of version 104
/// (`recording::Rules::human_collision`):
/// a file keeps them by its version alone, so the later ones go with it
pub const RULES_OFF: &[&str] = &["fear_and_stealth", "team_search", "ladder_walls", "plan_execution", "aim_at_seen_part", "difficulty_skills", "armour_damage", "heard_look", "spaced_starts", "scaled_starts", "steady_follow", "smooth_turns", "insertion_facing", "zone_box", "rooms_fully_seen", "original_hearing", "heard_reaction", "original_terrorists", "fear_reactions", "operative_sight", "room_starts", "node_height_starts", "hunt_roe"];

/// A share from a percent text: `"2%"` or `"1.5%"`, 0 to 100, so `0.015` for the second
fn percent(s: &str) -> Result<f32, String> {
    let bad = || format!("frame_tolerance is a percent like \"1.5%\" (0 to 100), not {s:?}");
    let body = s.strip_suffix('%').ok_or_else(bad)?;
    let (whole, frac) = match body.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (body, None),
    };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || frac.is_some_and(|f| !digits(f)) {
        return Err(bad());
    }
    let n: f64 = body.parse().map_err(|_| bad())?;
    if n > 100.0 {
        return Err(bad());
    }
    Ok((n / 100.0) as f32)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    pub id: String,
    pub rev: u32,
    pub title: String,
    pub check: Vec<String>,
    pub level: String,
    pub difficulty: Difficulty,
    pub team: usize,
    /// The mission's plan gives the teams, as in a game: the player's own members, and the other
    /// teams running their plans (`team` is then only the most `team` steps may ask for)
    pub plan_teams: bool,
    /// The mission the level is played as (`cl01_hrc`, `cl01_tht`), as `--mission`: its kind
    /// brings its own victory conditions, hostages and terrorists
    pub mission: Option<String>,
    /// How many terrorists a hunt places (`--terrorists`)
    pub terrorists: Option<usize>,
    /// Our hunt settings the scene starts with (`--hunt-safe-distance`, `--hunt-uncapped`): off
    /// unless the card says, whatever the player's settings
    pub hunt_safe_distance: u32,
    pub hunt_uncapped: bool,
    pub steps: Vec<Step>,
    pub free_play: bool,
    pub keep_level: bool,
    /// The card tests damage, dying or wounds: the player is not in god mode at its start (every
    /// other card starts the player in god mode)
    pub hurt: bool,
    /// Sim rules this card's game plays without (`RULES_OFF`), to set two ways of one rule side by
    /// side; every rule is on unless named here
    pub rules_off: Vec<String>,
    pub card: Corner,
    /// What the scene is measured against while it plays (see testrun_expect.rs)
    pub expect: Vec<Expect>,
    /// The scene's seed, its own or its list's; the test's id gives one when neither does
    pub seed: Option<u64>,
    /// The frame rate the scene should keep up
    pub fps: f32,
    /// A shell card: the screen of the original's menus it starts on (`main_menu`,
    /// `custom_mission`...), played with no level
    pub shell: Option<String>,
    /// Who judges it: the card's own, else the list's, else the eyes. Only `none` may pass by
    /// itself.
    pub judge: Judge,
    /// The source files the card's feature lives in (globs like `src/render/**`): a change there
    /// makes the card worth playing again
    pub covers: Vec<String>,
    /// Why the card is held back from the run, when it is
    pub hold: Option<String>,
    /// The id of an earlier card whose staged scene this one is shown on, right after that card's
    /// verdict. The scene keys below are then the head's (resolved once the list is read); the
    /// follower's own id, rev, title, check and verdict stay its own.
    pub same_scene: Option<String>,
    /// How much of a frame may differ from the reference before it counts as changed, a share
    /// from 0 to 1
    pub frame_tolerance: Option<f32>,
    /// The scene keys a follower wrote and may not have (empty for any other card); lint says so
    pub own_scene_keys: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub id: String,
    pub feature: String,
    pub tests: Vec<Test>,
}

/// The frame rate a scene has to keep, when its list does not say
pub const DEFAULT_FPS: f32 = 60.0;
/// The most expect lines a test may have: the card has room for so many
pub const EXPECT_LINES: usize = 6;

/// A fingerprint of a name, for the seed a scene has when its list gives none
pub fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

impl Test {
    /// The seed the scene runs with: its own, its list's, or one made from its id
    pub fn seed_value(&self) -> u64 {
        self.seed.unwrap_or_else(|| fnv(&self.id))
    }

    /// Whether the scene's terrorists are the level's own
    pub fn keeps_terrorists(&self) -> bool {
        !self.steps.iter().any(|s| matches!(s, Step::Terrorists { keep: false }))
    }

    /// Whether this test's scene carries on from the scene the one before it left, as it is
    /// (`keep_level` and the same setup: see `testrun_order::follow`)
    pub fn continues(&self, before: &Test) -> bool {
        crate::testrun_order::follow(before, self) == crate::testrun_order::Follow::Carry
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Str(String),
    Int(i128),
    Bool(bool),
    Strs(Vec<String>),
}

/// A line with its comment cut off: a `#` outside a string
fn strip_comment(line: &str) -> &str {
    let (mut quoted, mut escaped) = (false, false);
    for (i, ch) in line.char_indices() {
        match ch {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// How many `[` are open at the end of the text: brackets in strings do not count
fn open_brackets(text: &str) -> i32 {
    let (mut quoted, mut escaped, mut depth) = (false, false, 0);
    for ch in text.chars() {
        match ch {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '[' if !quoted => depth += 1,
            ']' if !quoted => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// A string at the start of `s` (which begins with a quote), and what follows it
fn read_string(s: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1);
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => return Ok((out, &s[i + 1..])),
            '\\' => match chars.next().map(|(_, c)| c) {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                other => return Err(format!("a string has the escape \\{}, which is not one of \\n \\t \\\" \\\\", other.map_or(String::new(), |c| c.to_string()))),
            },
            c => out.push(c),
        }
    }
    Err("a string is not closed".to_string())
}

fn parse_value(text: &str) -> Result<Value, String> {
    let s = text.trim();
    if s.starts_with('"') {
        let (v, rest) = read_string(s)?;
        return if rest.trim().is_empty() { Ok(Value::Str(v)) } else { Err(format!("something follows the string: {}", rest.trim())) };
    }
    if let Some(inner) = s.strip_prefix('[') {
        let mut rest = inner.trim_start();
        let mut items = Vec::new();
        loop {
            if let Some(after) = rest.strip_prefix(']') {
                return if after.trim().is_empty() { Ok(Value::Strs(items)) } else { Err(format!("something follows the list: {}", after.trim())) };
            }
            if !rest.starts_with('"') {
                return Err("a list holds strings in quotes".to_string());
            }
            let (item, after) = read_string(rest)?;
            items.push(item);
            rest = after.trim_start();
            if let Some(after) = rest.strip_prefix(',') {
                rest = after.trim_start();
            } else if !rest.starts_with(']') {
                return Err("the strings of a list are separated by commas".to_string());
            }
        }
    }
    match s {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    s.parse::<i128>().map(Value::Int).map_err(|_| format!("{s:?} is not a string, a number, true, false or a list of strings"))
}

/// The keys and values of one table of a list, and the line each was on
type Entries = Vec<(String, Value, usize)>;

/// The top table and the `[[test]]` tables of a list, in the small part of TOML lists use
fn parse_toml(text: &str) -> Result<(Entries, Vec<Entries>), String> {
    let mut top: Entries = Vec::new();
    let mut tests: Vec<Entries> = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((n, raw)) = lines.next() {
        let line = strip_comment(raw).trim().to_string();
        let at = n + 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line == "[[test]]" {
                tests.push(Vec::new());
                continue;
            }
            return Err(format!("line {at}: only [[test]] tables are known, not {line}"));
        }
        let Some((key, value)) = line.split_once('=') else { return Err(format!("line {at}: expected key = value")) };
        let key = key.trim().to_string();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return Err(format!("line {at}: {key:?} is not a key"));
        }
        // A list may go over several lines
        let mut value = value.trim().to_string();
        while open_brackets(&value) > 0 {
            let Some((_, more)) = lines.next() else { return Err(format!("line {at}: a list is not closed")) };
            value.push(' ');
            value.push_str(strip_comment(more).trim());
        }
        let value = parse_value(&value).map_err(|e| format!("line {at}: {key}: {e}"))?;
        let table = match tests.last_mut() {
            Some(t) => t,
            None => &mut top,
        };
        if table.iter().any(|(k, ..)| *k == key) {
            return Err(format!("line {at}: {key} is given twice"));
        }
        table.push((key, value, at));
    }
    Ok((top, tests))
}

fn take(table: &mut Entries, key: &str) -> Option<(Value, usize)> {
    let i = table.iter().position(|(k, ..)| k == key)?;
    let (_, v, at) = table.remove(i);
    Some((v, at))
}

fn want_str(table: &mut Entries, key: &str) -> Result<Option<String>, String> {
    match take(table, key) {
        None => Ok(None),
        Some((Value::Str(s), _)) => Ok(Some(s)),
        Some((_, at)) => Err(format!("line {at}: {key} is a string")),
    }
}

fn want_int(table: &mut Entries, key: &str) -> Result<Option<i128>, String> {
    match take(table, key) {
        None => Ok(None),
        Some((Value::Int(n), _)) => Ok(Some(n)),
        Some((_, at)) => Err(format!("line {at}: {key} is a number")),
    }
}

fn want_bool(table: &mut Entries, key: &str) -> Result<Option<bool>, String> {
    match take(table, key) {
        None => Ok(None),
        Some((Value::Bool(b), _)) => Ok(Some(b)),
        Some((_, at)) => Err(format!("line {at}: {key} is true or false")),
    }
}

fn want_strs(table: &mut Entries, key: &str) -> Result<Option<Vec<String>>, String> {
    match take(table, key) {
        None => Ok(None),
        Some((Value::Strs(v), _)) => Ok(Some(v)),
        Some((_, at)) => Err(format!("line {at}: {key} is a list of strings")),
    }
}

fn no_more(table: &Entries, whose: &str) -> Result<(), String> {
    match table.first() {
        Some((key, _, at)) => Err(format!("line {at}: {whose} has no {key}")),
        None => Ok(()),
    }
}

fn point(s: &str) -> Result<V3, String> {
    let v: Vec<f32> = s.split(',').map(|n| n.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("{s:?} is not x,y,z"))?;
    match v[..] {
        [x, y, z] if v.iter().all(|n| n.is_finite()) => Ok([x, y, z]),
        _ => Err(format!("{s:?} is not x,y,z")),
    }
}

fn number(s: &str, what: &str) -> Result<f32, String> {
    s.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("{what} is a number, not {s:?}"))
}

impl Step {
    pub fn parse(line: &str) -> Result<Step, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some((&name, args)) = words.split_first() else { return Err("an empty step".to_string()) };
        let wrong = |usage: &str| format!("{name} is {usage}");
        Ok(match (name, args) {
            ("wait", [s]) => {
                let secs = number(s, "wait's seconds")?;
                if secs <= 0.0 {
                    return Err(wrong("wait <seconds above 0>"));
                }
                Step::Wait(secs)
            }
            ("pos", [at, yaw]) => Step::Pos { at: point(at)?, yaw: number(yaw, "pos's yaw")? },
            ("team", [n]) => Step::Team(n.parse().map_err(|_| wrong("team <number>"))?),
            ("member", [n, at]) => Step::Member { n: n.parse().ok().filter(|n| *n >= 1).ok_or_else(|| wrong("member <number from 1> x,y,z"))?, at: point(at)? },
            ("down", ["me"]) => Step::DownMe,
            ("down", ["other", team, n]) => Step::DownOther {
                team: team.parse().map_err(|_| wrong("down other <team number> <member from 1>"))?,
                n: n.parse().ok().filter(|n| *n >= 1).ok_or_else(|| wrong("down other <team number> <member from 1>"))?,
            },
            ("down", [n]) => Step::Down(n.parse().ok().filter(|n| *n >= 1).ok_or_else(|| wrong("down <number from 1>"))?),
            ("terrorists", ["none"]) => Step::Terrorists { keep: false },
            ("terrorists", ["keep"]) => Step::Terrorists { keep: true },
            ("terrorist", [at, yaw, rest @ ..]) if rest.len() <= 2 => {
                let (aware, investigate) = match rest {
                    [] | ["idle"] => (false, false),
                    ["aware"] => (true, false),
                    ["idle", "investigate"] => (false, true),
                    ["aware", "investigate"] => (true, true),
                    _ => return Err(wrong("terrorist x,y,z yaw [aware|idle [investigate]]")),
                };
                Step::Terrorist { at: point(at)?, yaw: number(yaw, "terrorist's yaw")?, aware, investigate }
            }
            ("hostage", [at]) => Step::Hostage(point(at)?),
            ("last-terrorist", [at, yaw]) => Step::LastTerrorist { at: point(at)?, yaw: number(yaw, "last-terrorist's yaw")? },
            ("only-grenadier", []) => Step::OnlyGrenadier,
            ("order", [what]) => Step::Order(Command::from_name(what).ok_or_else(|| wrong("order hold|regroup|go"))?),
            ("look", [at]) => Step::Look(point(at)?),
            ("key", [name, how @ ("down" | "up")]) => Step::Key { input: Input::from_name(name).ok_or_else(|| format!("{name:?} is not a key name"))?, down: *how == "down" },
            ("walk", [secs, keys]) => {
                let secs = number(secs, "walk's seconds")?;
                let keys = keys.to_ascii_uppercase();
                if secs <= 0.0 || keys.is_empty() || !keys.chars().all(|c| "WASDRCN".contains(c)) {
                    return Err(wrong("walk <seconds above 0> <keys from W A S D R C N>"));
                }
                Step::Walk { secs, keys }
            }
            ("console", rest) if !rest.is_empty() => Step::Console(rest.join(" ")),
            ("pad", [b]) => Step::Pad(pad_button(b).ok_or_else(|| wrong("pad up|down|left|right|a|b|lb|rb"))?),
            ("click" | "point", [at]) => {
                let v: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
                match v[..] {
                    [x, y] if (0.0..640.0).contains(&x) && (0.0..480.0).contains(&y) => if name == "click" { Step::Click([x, y]) } else { Step::Point([x, y]) },
                    _ => return Err(wrong(&format!("{name} x,y (on the 640x480 grid)"))),
                }
            }
            ("god", ["on"]) => Step::God(true),
            ("god", ["off"]) => Step::God(false),
            ("wait" | "pos" | "team" | "member" | "down" | "terrorists" | "terrorist" | "hostage" | "last-terrorist" | "only-grenadier" | "order" | "look" | "key" | "walk" | "console" | "god" | "pad" | "click" | "point", _) => {
                return Err(wrong(match name {
                    "wait" => "wait <seconds>",
                    "pos" => "pos x,y,z yaw",
                    "team" => "team <number>",
                    "member" => "member <number from 1> x,y,z",
                    "down" => "down <number from 1 or me>, or down other <team number> <member from 1>",
                    "terrorists" => "terrorists none|keep",
                    "terrorist" => "terrorist x,y,z yaw [aware|idle [investigate]]",
                    "hostage" => "hostage x,y,z",
                    "last-terrorist" => "last-terrorist x,y,z yaw",
                    "only-grenadier" => "only-grenadier",
                    "order" => "order hold|regroup|go",
                    "look" => "look x,y,z",
                    "key" => "key <NAME> down|up",
                    "walk" => "walk <seconds> <keys>",
                    "console" => "console <line>",
                    "pad" => "pad up|down|left|right|a|b|lb|rb",
                    "click" => "click x,y",
                    "point" => "point x,y",
                    _ => "god on|off",
                }));
            }
            _ => return Err(format!("{name} is not a step")),
        })
    }

    /// The step as a list writes it, which `parse` reads back
    pub fn to_line(&self) -> String {
        let p = |a: &V3| format!("{},{},{}", a[0], a[1], a[2]);
        match self {
            Step::Wait(s) => format!("wait {s}"),
            Step::Pos { at, yaw } => format!("pos {} {yaw}", p(at)),
            Step::Team(n) => format!("team {n}"),
            Step::Member { n, at } => format!("member {n} {}", p(at)),
            Step::Down(n) => format!("down {n}"),
            Step::DownMe => "down me".to_string(),
            Step::DownOther { team, n } => format!("down other {team} {n}"),
            Step::Terrorists { keep } => format!("terrorists {}", if *keep { "keep" } else { "none" }),
            Step::Terrorist { at, yaw, aware, investigate } => format!("terrorist {} {yaw} {}{}", p(at), if *aware { "aware" } else { "idle" }, if *investigate { " investigate" } else { "" }),
            Step::Hostage(at) => format!("hostage {}", p(at)),
            Step::LastTerrorist { at, yaw } => format!("last-terrorist {} {yaw}", p(at)),
            Step::OnlyGrenadier => "only-grenadier".to_string(),
            Step::Order(c) => format!("order {}", c.name()),
            Step::Look(at) => format!("look {}", p(at)),
            Step::Key { input, down } => format!("key {} {}", input.name(), if *down { "down" } else { "up" }),
            Step::Walk { secs, keys } => format!("walk {secs} {keys}"),
            Step::Console(line) => format!("console {line}"),
            Step::God(on) => format!("god {}", if *on { "on" } else { "off" }),
            Step::Pad(input) => format!("pad {}", PAD_BUTTONS.iter().find(|(_, i)| i == input).map_or("?", |(n, _)| n)),
            Step::Click(at) => format!("click {},{}", at[0], at[1]),
            Step::Point(at) => format!("point {},{}", at[0], at[1]),
        }
    }

    /// Whether the step reads where the player faces (an order, the team set down beside the
    /// player, a key that aims), so that it waits for a `pos` or a `look` before it to be taken
    /// up by the game
    pub fn reads_the_view(&self) -> bool {
        matches!(self, Step::Order(_) | Step::Team(_) | Step::Member { .. } | Step::Key { .. })
    }

    /// How many seconds of game time the step takes by itself
    pub fn seconds(&self) -> f32 {
        match self {
            Step::Wait(s) | Step::Walk { secs: s, .. } => *s,
            _ => 0.0,
        }
    }
}

/// The pad buttons a shell card's `pad` step names
pub const PAD_BUTTONS: [(&str, Input); 8] = [
    ("up", Input::PadDUp), ("down", Input::PadDDown), ("left", Input::PadDLeft), ("right", Input::PadDRight),
    ("a", Input::PadA), ("b", Input::PadB), ("lb", Input::PadLb), ("rb", Input::PadRb),
];

fn pad_button(name: &str) -> Option<Input> {
    PAD_BUTTONS.iter().find(|(n, _)| *n == name).map(|(_, i)| *i)
}

/// Whether a step only means something in the shell (a shell card's), or only in a game
impl Step {
    pub fn shell_only(&self) -> bool {
        matches!(self, Step::Pad(_) | Step::Click(_) | Step::Point(_))
    }

    pub fn shell_allows(&self) -> bool {
        matches!(self, Step::Pad(_) | Step::Click(_) | Step::Point(_) | Step::Wait(_) | Step::Key { .. } | Step::Console(_))
    }
}

fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl List {
    pub fn parse(text: &str) -> Result<List, String> {
        let (mut top, tables) = parse_toml(text)?;
        let id = want_str(&mut top, "id")?.ok_or("the list has no id")?;
        let feature = want_str(&mut top, "feature")?.ok_or("the list has no feature")?;
        let list_seed = want_int(&mut top, "seed")?;
        if list_seed.is_some_and(|s| s < 0) {
            return Err("the list's seed is a number from 0".to_string());
        }
        let list_judge = match want_str(&mut top, "judge")? {
            None => None,
            Some(j) => Some(Judge::parse(&j).ok_or_else(|| format!("the list's judge is eyes, ears or none, not {j:?}"))?),
        };
        no_more(&top, "a list")?;
        let mut tests = Vec::new();
        for mut t in tables {
            let name = match t.iter().find(|(k, ..)| k == "id") {
                Some((_, Value::Str(s), _)) => s.clone(),
                _ => format!("test {}", tests.len() + 1),
            };
            let ctx = |e: String| format!("{name}: {e}");
            let tid = want_str(&mut t, "id").map_err(ctx)?.ok_or_else(|| ctx("it has no id".to_string()))?;
            let rev = want_int(&mut t, "rev").map_err(ctx)?.ok_or_else(|| ctx("it has no rev".to_string()))?;
            let title = want_str(&mut t, "title").map_err(ctx)?.ok_or_else(|| ctx("it has no title".to_string()))?;
            let check = want_strs(&mut t, "check").map_err(ctx)?.ok_or_else(|| ctx("it has no check".to_string()))?;
            let same_scene = want_str(&mut t, "same_scene").map_err(ctx)?;
            let own_scene_keys: Vec<String> = if same_scene.is_some() { SCENE_KEYS.iter().filter(|k| t.iter().any(|(key, ..)| key == *k)).map(|k| k.to_string()).collect() } else { Vec::new() };
            let shell = want_str(&mut t, "shell").map_err(ctx)?;
            // A shell card plays the menus, with no level; a follower has its head's
            let level = match want_str(&mut t, "level").map_err(ctx)? {
                Some(l) => l,
                None if shell.is_some() || same_scene.is_some() => String::new(),
                None => return Err(ctx("it has no level".to_string())),
            };
            let difficulty = match want_str(&mut t, "difficulty").map_err(ctx)? {
                None => Difficulty::Medium,
                Some(d) => Difficulty::parse(&d).ok_or_else(|| ctx(format!("difficulty is easy, medium or hard, not {d:?}")))?,
            };
            let steps = want_strs(&mut t, "steps").map_err(ctx)?.unwrap_or_default();
            let steps = steps.iter().enumerate().map(|(i, s)| Step::parse(s).map_err(|e| ctx(format!("step {} ({s}): {e}", i + 1)))).collect::<Result<Vec<_>, _>>()?;
            let free_play = want_bool(&mut t, "free_play").map_err(ctx)?.unwrap_or(false);
            let keep_level = want_bool(&mut t, "keep_level").map_err(ctx)?.unwrap_or(false);
            let hurt = want_bool(&mut t, "hurt").map_err(ctx)?.unwrap_or(false);
            let rules_off = want_strs(&mut t, "rules_off").map_err(ctx)?.unwrap_or_default();
            let plan_teams = want_bool(&mut t, "plan_teams").map_err(ctx)?.unwrap_or(false);
            // Nobody but the player, unless the card says team = N. A card whose plan gives the teams
            // keeps `team` as the most a `team` step may ask for, so it defaults to the old most (3)
            let team = want_int(&mut t, "team").map_err(ctx)?.unwrap_or(if plan_teams { 3 } else { 0 });
            let mission = want_str(&mut t, "mission").map_err(ctx)?;
            let terrorists = want_int(&mut t, "terrorists").map_err(ctx)?;
            let hunt_uncapped = want_bool(&mut t, "hunt_uncapped").map_err(ctx)?.unwrap_or(false);
            let hunt = crate::mission::HuntOptions { uncapped: hunt_uncapped, ..Default::default() };
            if terrorists.is_some_and(|n| !(1..=hunt.most() as i128).contains(&n)) {
                return Err(ctx(format!("terrorists is 1 to {} (1 to {} with hunt_uncapped)", crate::mission::HUNT_MENU_MOST, crate::mission::HUNT_MOST)));
            }
            let hunt_safe_distance = want_int(&mut t, "hunt_safe_distance").map_err(ctx)?.unwrap_or(0);
            if !crate::mission::SAFE_DISTANCES.contains(&hunt_safe_distance.to_string().as_str()) {
                return Err(ctx(format!("hunt_safe_distance is one of {:?} (metres)", crate::mission::SAFE_DISTANCES)));
            }
            let card = match want_str(&mut t, "card").map_err(ctx)? {
                None => Corner::TopRight,
                Some(c) => Corner::parse(&c).ok_or_else(|| ctx(format!("card is top-right, top-left, bottom-right or bottom-left, not {c:?}")))?,
            };
            let expect = want_strs(&mut t, "expect").map_err(ctx)?.unwrap_or_default();
            let expect = expect.iter().enumerate().map(|(i, s)| Expect::parse(s).map_err(|e| ctx(format!("expect {} ({s}): {e}", i + 1)))).collect::<Result<Vec<_>, _>>()?;
            let seed = want_int(&mut t, "seed").map_err(ctx)?.or(list_seed);
            let fps = want_int(&mut t, "fps").map_err(ctx)?;
            let judge = match want_str(&mut t, "judge").map_err(ctx)? {
                None => list_judge.unwrap_or(Judge::Eyes),
                Some(j) => Judge::parse(&j).ok_or_else(|| ctx(format!("judge is eyes, ears or none, not {j:?}")))?,
            };
            let covers = want_strs(&mut t, "covers").map_err(ctx)?.unwrap_or_default();
            let hold = want_str(&mut t, "hold").map_err(ctx)?;
            let frame_tolerance = want_str(&mut t, "frame_tolerance").map_err(ctx)?.map(|p| percent(&p).map_err(ctx)).transpose()?;
            no_more(&t, &name)?;
            if !(0..=MAX_TEAM as i128).contains(&team) || rev < 1 || rev > u32::MAX as i128 {
                return Err(ctx(format!("rev is 1 or more, and team is 0 to {MAX_TEAM}")));
            }
            if seed.is_some_and(|s| !(0..=u64::MAX as i128).contains(&s)) || fps.is_some_and(|f| !(1..=1000).contains(&f)) {
                return Err(ctx("seed is a number from 0, and fps is 1 to 1000".to_string()));
            }
            let fps = fps.map_or(DEFAULT_FPS, |f| f as f32);
            tests.push(Test { id: tid, rev: rev as u32, title, check, level, difficulty, team: team as usize, plan_teams, mission, terrorists: terrorists.map(|n| n as usize), hunt_safe_distance: hunt_safe_distance as u32, hunt_uncapped, steps, free_play, keep_level, hurt, rules_off, card, expect, seed: seed.map(|s| s as u64), fps, shell, judge, covers, hold, same_scene, frame_tolerance, own_scene_keys });
        }
        // A follower takes its head's scene; a head that is missing, later or itself a follower
        // leaves it bare, and the lint says so
        for i in 0..tests.len() {
            let Some(head) = tests[i].same_scene.as_deref().and_then(|h| tests[..i].iter().find(|t| t.id == h && t.same_scene.is_none())).cloned() else { continue };
            let f = &mut tests[i];
            (f.level, f.difficulty, f.team, f.plan_teams, f.mission, f.terrorists) = (head.level.clone(), head.difficulty, head.team, head.plan_teams, head.mission.clone(), head.terrorists);
            (f.hunt_safe_distance, f.hunt_uncapped, f.steps, f.free_play, f.keep_level, f.shell) = (head.hunt_safe_distance, head.hunt_uncapped, head.steps.clone(), head.free_play, head.keep_level, head.shell.clone());
            f.hurt = head.hurt;
            f.rules_off = head.rules_off.clone();
            f.seed = Some(head.seed_value());
            f.expect = Vec::new();
        }
        Ok(List { id, feature, tests })
    }

    pub fn test(&self, id: &str) -> Option<&Test> {
        self.tests.iter().find(|t| t.id == id)
    }
}

/// Whether every face of the card draws every character of `text`, its last fallback too (the
/// lint's rule for a list's text; the card's own words may use the design face's dots, dashes and
/// arrows, which a fallback shows as stand-ins)
pub fn drawable(text: &str) -> bool {
    text.chars().all(crate::card_font::caps_has)
}

/// What is wrong with a list, one line each. `level_known` says whether a level is in the data;
/// without data, pass one that says yes.
pub fn lint(list: &List, level_known: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut bad = Vec::new();
    let mut say = |t: &str, what: String| bad.push(format!("{}.{t}: {what}", list.id));
    if !id_ok(&list.id) {
        say("", "the list's id is lowercase letters, digits and dashes".to_string());
    }
    if list.feature.trim().is_empty() || !drawable(&list.feature) {
        say("", "the feature is a name the card's font can draw".to_string());
    }
    if list.tests.is_empty() {
        say("", "it has no tests".to_string());
    }
    let mut seen = HashSet::new();
    for (n, t) in list.tests.iter().enumerate() {
        let id = t.id.as_str();
        if !id_ok(id) {
            say(id, "the id is lowercase letters, digits and dashes".to_string());
        }
        if !seen.insert(id) {
            say(id, "the id is used twice".to_string());
        }
        let (plain, width) = testrun_keys::plain_and_width(&t.title);
        if t.title.trim().is_empty() || width > TITLE_WIDTH || !drawable(&plain) {
            say(id, format!("the title is 1 to {TITLE_WIDTH} characters the card's font can draw"));
        }
        for problem in testrun_keys::lint_line(&t.title) {
            say(id, format!("the title: {problem}"));
        }
        if t.check.is_empty() || t.check.len() > CHECK_LINES {
            say(id, format!("check has 1 to {CHECK_LINES} lines, not {}", t.check.len()));
        }
        for line in &t.check {
            // A key placeholder counts for as wide as the longest key name
            let (plain, width) = testrun_keys::plain_and_width(line);
            if line.trim().is_empty() || width > CHECK_WIDTH {
                say(id, format!("a check line is 1 to {CHECK_WIDTH} characters: {line:?}"));
            } else if !drawable(&plain) {
                say(id, format!("a check line has a character the card's font cannot draw: {line:?}"));
            }
            for problem in testrun_keys::lint_line(line) {
                say(id, format!("a check line: {problem}: {line:?}"));
            }
        }
        for c in &t.covers {
            if c.trim().is_empty() || c.starts_with('/') || c.contains("..") {
                say(id, format!("covers {c:?} is a path inside the repo: not empty, no leading / and no .."));
            }
        }
        if t.hold.as_ref().is_some_and(|h| h.trim().is_empty()) {
            say(id, "hold is empty: give the reason, or leave it out".to_string());
        }
        if t.frame_tolerance.is_some_and(|f| !(0.0..=1.0).contains(&f)) {
            say(id, "frame_tolerance is 0% to 100%".to_string());
        }
        // A carried scene is the one the card before left: another setup loads the level again
        // A first card has nothing in its list to carry on: in a session it would carry on whatever
        // card of another list came before it, which nothing holds it with
        if t.keep_level && t.same_scene.is_none() && n == 0 {
            say(id, "keep_level on a list's first card carries nothing (no card before it in its list): drop it".to_string());
        }
        if t.keep_level && t.same_scene.is_none() && n > 0 && crate::testrun_order::setup_key(&list.tests[n - 1]) != crate::testrun_order::setup_key(t) {
            say(id, format!("keep_level after a card of another setup ({}) carries nothing: drop it, or give it that card's setup", list.tests[n - 1].id));
        }
        for r in &t.rules_off {
            if !RULES_OFF.contains(&r.as_str()) {
                say(id, format!("rules_off names {r:?}, which is not a rule a card may turn off ({})", RULES_OFF.join(", ")));
            }
        }
        if let Some(head) = &t.same_scene {
            if !t.own_scene_keys.is_empty() {
                say(id, format!("a follower takes its scene from its head, so it has no {}", t.own_scene_keys.join(", ")));
            }
            match list.tests[..n].iter().find(|h| h.id == *head) {
                Some(h) if h.same_scene.is_some() => say(id, format!("same_scene {head} is itself a follower: name its head")),
                Some(_) => {}
                None => say(id, format!("same_scene {head} names no earlier test in the list")),
            }
            continue;
        }
        if t.expect.len() > EXPECT_LINES {
            say(id, format!("expect has at most {EXPECT_LINES} lines, not {}", t.expect.len()));
        }
        for e in &t.expect {
            if t.team == 0 && matches!(e.kind, Kind::TeamWithin(_) | Kind::TeamStill | Kind::TeamCrouched | Kind::MembersAlive(_) | Kind::Order(_) | Kind::TeamInside | Kind::StackBothSides | Kind::NoTeamHurt | Kind::TeamAction(..)) {
                say(id, format!("expect {}: it needs a team, and team is 0", e.text));
            }
            if e.text.chars().count() > CHECK_WIDTH || !drawable(&e.text) {
                say(id, format!("expect {}: a line is up to {CHECK_WIDTH} characters the card's font can draw", e.text));
            }
        }
        if t.shell.is_none() && !level_known(&t.level) {
            say(id, format!("the level {} is not in the data", t.level));
        }
        match &t.shell {
            Some(screen) => {
                if !matches!(screen.as_str(), "main_menu" | "custom_mission" | "training" | "options" | "credits") {
                    say(id, format!("shell is main_menu, custom_mission, training, options or credits, not {screen}"));
                }
                if !t.level.is_empty() || t.mission.is_some() || t.keep_level || t.free_play {
                    say(id, "a shell card has no level, mission, keep_level or free_play".to_string());
                }
                if let Some(s) = t.steps.iter().find(|s| !s.shell_allows()) {
                    say(id, format!("a shell card's steps are pad, click, key, console and wait, not {}", s.to_line()));
                }
                if let Some(e) = t.expect.iter().find(|e| !crate::testrun_expect::shell_kind(&e.kind)) {
                    say(id, format!("expect {}: a shell card checks screen, focus and starts", e.text));
                }
            }
            None => {
                if let Some(s) = t.steps.iter().find(|s| s.shell_only()) {
                    say(id, format!("{} is a step of a shell card (shell = \"main_menu\")", s.to_line()));
                }
                if let Some(e) = t.expect.iter().find(|e| crate::testrun_expect::shell_kind(&e.kind)) {
                    say(id, format!("expect {}: only a shell card checks that", e.text));
                }
            }
        }
        let staged = t.steps.iter().any(|s| !matches!(s, Step::Wait(_)));
        if !staged && !t.free_play {
            say(id, "nothing stages the scene: add steps, or set free_play".to_string());
        }
        // Without the mission's rules the mission never ends: no won debriefing and none of its
        // music. (An aborted one still comes: the quick menu opens it whatever the rules.)
        if !t.keeps_terrorists() {
            let won_track = format!("track{:02}", crate::music::WON_TRACK);
            let ends = |e: &Expect| match &e.kind {
                Kind::Mission(_) => true,
                Kind::Music(files) => files.iter().any(|f| f.split('/').any(|f| f.split('.').next() == Some(won_track.as_str()))),
                _ => false,
            };
            for e in t.expect.iter().filter(|e| ends(e)) {
                say(id, format!("expect {}: terrorists none turns the mission's rules off, so it never ends; keep the level's terrorists and use last-terrorist", e.text));
            }
        }
        if t.team == 0 && t.steps.iter().any(|s| matches!(s, Step::Team(_) | Step::Order(_) | Step::Member { .. } | Step::Down(_) | Step::DownMe)) {
            say(id, "a step needs a team, and the card has none: say team = N".to_string());
        }
        if let Some(n) = t.steps.iter().find_map(|s| match s { Step::Team(n) | Step::Member { n, .. } | Step::Down(n) if *n > t.team => Some(*n), _ => None }) {
            say(id, format!("a step asks for a team of {n}, and the test's team is {}", t.team));
        }
        // A key pressed has to be let go
        let mut down: Vec<Input> = Vec::new();
        for s in &t.steps {
            if let Step::Key { input, down: d } = s {
                if *d {
                    down.push(*input);
                } else {
                    down.retain(|k| k != input);
                }
            }
        }
        for k in down {
            say(id, format!("the key {} goes down and never up", k.name()));
        }
        if let Some(Step::Terrorists { .. }) = t.steps.iter().skip(1).find(|s| matches!(s, Step::Terrorists { .. })) {
            say(id, "terrorists is given twice".to_string());
        }
    }
    bad
}

/// The id of the list a regression test is written to
pub const REGRESS_LIST: &str = "regress";

fn toml_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t"))
}

/// A regression test from a scene that failed and was fixed: a list of one test with the
/// scene's setup steps and its expect lines, in the file name it goes to. `rr --testrun-check`
/// plays it without anyone looking, and the tests run it with the data, so that the bug cannot
/// come back unseen. The test keeps the seed the scene ran with.
pub fn regress_text(list: &List, test: &Test) -> Result<(String, String), String> {
    if test.expect.is_empty() {
        return Err(format!("{}.{} has no expect lines: a regression test needs something to measure", list.id, test.id));
    }
    if test.free_play || test.steps.is_empty() || test.keep_level {
        return Err(format!("{}.{} is staged by the tester or by the test before it: only a scene its own steps set up can be fixed as a regression test", list.id, test.id));
    }
    let mut id = format!("{}-{}", list.id, test.id);
    id.truncate(40);
    let id = id.trim_end_matches('-').to_string();
    let strings = |v: &[String]| v.iter().map(|s| toml_string(s)).collect::<Vec<_>>().join(",\n  ");
    let steps: Vec<String> = test.steps.iter().map(Step::to_line).collect();
    let expect: Vec<String> = test.expect.iter().map(|e| e.text.clone()).collect();
    let text = format!(
        "# A regression test, written by rr --testrun regress from {}/{}. It is played without anyone\n\
         # looking by `rr --testrun FILE --testrun-check {REGRESS_LIST} {id}`, and by the tests with the game's data.\n\
         id = {}\nfeature = {}\n\n[[test]]\nid = {}\nrev = 1\ntitle = {}\ncheck = [\n  {}\n]\nlevel = {}\ndifficulty = {}\nteam = {}\n{}seed = {}\nsteps = [\n  {}\n]\nexpect = [\n  {}\n]\n",
        list.id, test.id, toml_string(REGRESS_LIST), toml_string("Regression tests"), toml_string(&id), toml_string(&test.title),
        strings(&test.check), toml_string(&test.level), toml_string(&format!("{:?}", test.difficulty).to_ascii_lowercase()), test.team, format!("{}{}{}", if test.plan_teams { "plan_teams = true\n" } else { "" }, test.mission.as_ref().map_or(String::new(), |m| format!("mission = {}\n", toml_string(m))), format!("{}{}{}", test.terrorists.map_or(String::new(), |n| format!("terrorists = {n}\n")), if test.hunt_safe_distance > 0 { format!("hunt_safe_distance = {}\n", test.hunt_safe_distance) } else { String::new() }, if test.hunt_uncapped { "hunt_uncapped = true\n" } else { "" })), test.seed_value(),
        strings(&steps), strings(&expect));
    Ok((format!("{id}.toml"), text))
}

/// A list that cannot be played: its name, and the first thing that is wrong with it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub list: String,
    pub error: String,
}

/// The list files a source names: a file, a folder's `.toml` files, the `RR_TEST_RUNS` folder's or
/// the `test-runs` folder here's; none when the lists are the ones built in
pub fn list_paths(source: Option<&str>) -> Option<Vec<PathBuf>> {
    let dir = |d: &Path| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(d).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
        files.sort();
        Some(files)
    };
    if let Some(s) = source {
        let p = Path::new(s);
        return if p.is_dir() { dir(p) } else { Some(vec![p.to_path_buf()]) };
    }
    if let Some(d) = std::env::var_os("RR_TEST_RUNS").map(PathBuf::from).filter(|d| d.is_dir()) {
        return dir(&d);
    }
    if Path::new("test-runs").is_dir() {
        return dir(Path::new("test-runs"));
    }
    None
}

/// The lists built into the program that a folder of lists lacks (by file name): a folder with
/// some of them missing plays without their cards
pub fn missing_builtin(source: Option<&str>) -> Vec<String> {
    let Some(files) = list_paths(source) else { return Vec::new() };
    let have: Vec<String> = files.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
    BUILTIN.iter().map(|(name, _)| name.to_string()).filter(|n| !have.contains(n)).collect()
}

/// `load_lists`, one list at a time: the lists that read, and the ones that do not (with why), so
/// one broken file does not stop the rest. An error is only a folder that cannot be listed.
pub fn load_lists_split(source: Option<&str>) -> Result<(Vec<List>, Vec<Broken>), String> {
    let Some(files) = list_paths(source) else { return load_lists(source).map(|l| (l, Vec::new())) };
    let mut lists = Vec::new();
    let mut broken = Vec::new();
    for p in files {
        let name = p.file_stem().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| List::parse(&t)) {
            Ok(l) => lists.push(l),
            Err(error) => broken.push(Broken { list: name, error }),
        }
    }
    Ok((lists, broken))
}

/// The lists with no lint problem, and the ones that have some (each with its first)
pub fn lint_split(lists: Vec<List>, level_known: &dyn Fn(&str) -> bool) -> (Vec<List>, Vec<Broken>) {
    let mut good = Vec::new();
    let mut broken = Vec::new();
    for l in lists {
        match lint(&l, level_known).into_iter().next() {
            Some(error) => broken.push(Broken { list: l.id.clone(), error }),
            None => good.push(l),
        }
    }
    (good, broken)
}

/// Where the lists are: a file, a folder, or the `test-runs` folder here (or the one
/// `RR_TEST_RUNS` names); the lists built in without any
pub fn load_lists(source: Option<&str>) -> Result<Vec<List>, String> {
    let from_text = |name: &str, text: &str| List::parse(text).map_err(|e| format!("{name}: {e}"));
    let dir = |d: &Path| -> Result<Vec<List>, String> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()))?
            .flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
        files.sort();
        files.iter().map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            from_text(&p.display().to_string(), &text)
        }).collect()
    };
    if let Some(s) = source {
        let p = Path::new(s);
        return if p.is_dir() {
            dir(p)
        } else {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{s}: {e}"))?;
            Ok(vec![from_text(s, &text)?])
        };
    }
    if let Some(d) = std::env::var_os("RR_TEST_RUNS").map(PathBuf::from).filter(|d| d.is_dir()) {
        return dir(&d);
    }
    if Path::new("test-runs").is_dir() {
        return dir(Path::new("test-runs"));
    }
    BUILTIN.iter().map(|(name, text)| from_text(name, text)).collect()
}

// ---------------------------------------------------------------------------------------------
// Results

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Skip,
    Note,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::Skip => "skip",
            Verdict::Note => "note",
        }
    }

    fn parse(s: &str) -> Option<Verdict> {
        [Verdict::Pass, Verdict::Fail, Verdict::Skip, Verdict::Note].into_iter().find(|v| v.name() == s)
    }
}

/// One line of a results file
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub list: String,
    pub test: String,
    pub rev: u32,
    pub verdict: Verdict,
    pub note: String,
    /// The mark's folder, under the marks folder, for a fail and a note
    pub mark: String,
    pub build: String,
    /// UTC, yyyymmdd-hhmmss
    pub time: String,
    /// What the scene ran with, and how it stood against its expect lines and its frame budget
    /// when the tester answered (see `Facts`); none or empty for a record that has no scene
    pub seed: Option<u64>,
    pub checks: String,
    pub perf: String,
    /// The ids of the tags the tester ticked (see `TAGS`), in `TAGS` order; written comma-joined,
    /// and left out when there are none
    pub tags: Vec<String>,
    /// Who gave the verdict when it was not the tester (`auto`); left out for the tester
    pub by: Option<String>,
}

fn json_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The strings and numbers of a flat JSON object, in the form `Record::to_line` writes
fn read_object(line: &str) -> Option<Vec<(String, String)>> {
    let mut chars = line.trim().strip_prefix('{')?.strip_suffix('}')?.chars().peekable();
    let mut out = Vec::new();
    let string = |chars: &mut std::iter::Peekable<std::str::Chars>| -> Option<String> {
        if chars.next()? != '"' {
            return None;
        }
        let mut s = String::new();
        loop {
            match chars.next()? {
                '"' => return Some(s),
                '\\' => match chars.next()? {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    'u' => {
                        let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                        s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                    }
                    c => s.push(c),
                },
                c => s.push(c),
            }
        }
    };
    loop {
        while chars.next_if(|c| c.is_whitespace() || *c == ',').is_some() {}
        if chars.peek().is_none() {
            return Some(out);
        }
        let key = string(&mut chars)?;
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.next()? != ':' {
            return None;
        }
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let value = if chars.peek() == Some(&'"') {
            string(&mut chars)?
        } else {
            let mut n = String::new();
            while let Some(c) = chars.next_if(|c| *c != ',' && !c.is_whitespace()) {
                n.push(c);
            }
            n
        };
        out.push((key, value));
    }
}

impl Record {
    pub fn to_line(&self) -> String {
        let mut line = format!("{{\"list\":{},\"test\":{},\"rev\":{},\"verdict\":{},\"note\":{},\"mark\":{},\"build\":{},\"time\":{}",
            json_string(&self.list), json_string(&self.test), self.rev, json_string(self.verdict.name()), json_string(&self.note),
            json_string(&self.mark), json_string(&self.build), json_string(&self.time));
        if let Some(seed) = self.seed {
            line.push_str(&format!(",\"seed\":{seed}"));
        }
        if !self.checks.is_empty() {
            line.push_str(&format!(",\"checks\":{}", json_string(&self.checks)));
        }
        if !self.perf.is_empty() {
            line.push_str(&format!(",\"perf\":{}", json_string(&self.perf)));
        }
        if !self.tags.is_empty() {
            line.push_str(&format!(",\"tags\":{}", json_string(&self.tags.join(","))));
        }
        if let Some(by) = &self.by {
            line.push_str(&format!(",\"by\":{}", json_string(by)));
        }
        line.push('}');
        line
    }

    pub fn from_line(line: &str) -> Option<Record> {
        let o = read_object(line)?;
        let get = |k: &str| o.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        Some(Record {
            list: get("list")?,
            test: get("test")?,
            rev: get("rev")?.parse().ok()?,
            verdict: Verdict::parse(&get("verdict")?)?,
            note: get("note").unwrap_or_default(),
            mark: get("mark").unwrap_or_default(),
            build: get("build").unwrap_or_default(),
            time: get("time").unwrap_or_default(),
            seed: get("seed").and_then(|s| s.parse().ok()),
            checks: get("checks").unwrap_or_default(),
            perf: get("perf").unwrap_or_default(),
            tags: get("tags").map(|t| t.split(',').filter(|t| !t.is_empty()).map(str::to_string).collect()).unwrap_or_default(),
            by: get("by").filter(|b| !b.is_empty()),
        })
    }
}

impl Record {
    /// A results line that does not read whole (torn, or damaged by hand) but still says which
    /// card it answered, at which rev, with which verdict: the verdict is kept, so the card is
    /// not asked again. Nothing else of the line is trusted.
    pub fn salvage(line: &str) -> Option<Record> {
        let text = |key: &str| -> Option<String> {
            let at = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
            let rest = &line[at..];
            Some(rest[..rest.find('"')?].to_string())
        };
        let rev = {
            let at = line.find("\"rev\":")? + 6;
            let digits: String = line[at..].chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()?
        };
        Some(Record {
            list: text("list")?,
            test: text("test")?,
            rev,
            verdict: Verdict::parse(&text("verdict")?)?,
            note: String::new(),
            mark: String::new(),
            build: text("build").unwrap_or_default(),
            time: text("time").unwrap_or_default(),
            seed: None,
            checks: String::new(),
            perf: String::new(),
            tags: Vec::new(),
            by: None,
        })
    }
}

/// What is wrong with the lines of a results file (`name`): each line that does not read whole,
/// and whether its verdict was kept
pub fn damage_report(name: &str, text: &str) -> Vec<String> {
    text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && Record::from_line(l).is_none()).map(|(i, l)| {
        let kept = if Record::salvage(l).is_some() { "its verdict is kept" } else { "it could not be read and is left out" };
        format!("results {name}: line {} is damaged; {kept}", i + 1)
    }).collect()
}

/// `yyyymmdd-hhmmss`, UTC, for the seconds since the epoch
pub fn utc_stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    // Civil date from days since 1970-01-01
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub fn now_stamp() -> String {
    utc_stamp(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// The folder results, marks and sessions are kept in: `rogue-reborn/test-runs` under
/// `$XDG_DATA_HOME`, or `~/.local/share`
pub fn data_dir() -> Option<PathBuf> {
    data_dir_for(|name| std::env::var_os(name))
}

fn data_dir_for(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    crate::gamedata::user_data_dir_for(var)
}

/// Where a list's results go
pub fn results_file(root: &Path, list: &str) -> PathBuf {
    root.join("test-runs").join("results").join(format!("{list}.jsonl"))
}

pub fn marks_dir(root: &Path) -> PathBuf {
    root.join("test-runs").join("marks")
}

/// Every record of a results file that can be read; none if there is no file
pub fn read_records(path: &Path) -> Vec<Record> {
    std::fs::read_to_string(path).map(|t| t.lines().filter_map(|l| Record::from_line(l).or_else(|| if l.trim().is_empty() { None } else { Record::salvage(l) })).collect()).unwrap_or_default()
}

/// Adds a record, and has it on disk before it returns
pub fn append_record(path: &Path, record: &Record) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", record.to_line())?;
    file.sync_all()
}

/// What the last verdict at the test's current rev was (a note changes nothing)
pub fn last_verdict(test: &Test, records: &[Record]) -> Option<Verdict> {
    records.iter().rev().find(|r| r.test == test.id && r.rev == test.rev && r.verdict != Verdict::Note).map(|r| r.verdict)
}

/// A test is done when its last verdict at its current rev is a pass. Raising the rev plays it again.
pub fn done(test: &Test, records: &[Record]) -> bool {
    last_verdict(test, records) == Some(Verdict::Pass)
}

/// The tests of a list still to play
pub fn pending<'a>(list: &'a List, records: &[Record]) -> Vec<&'a Test> {
    list.tests.iter().filter(|t| !done(t, records)).collect()
}

/// One test to play
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub list: String,
    pub test: String,
}

/// Every list's pending tests, in the order a session plays them (see `session`)
pub fn queue(lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    session(lists, &pending_entries(lists, records), &|_| false).0
}

/// Every list's pending tests, in the lists' order, less the cards that failed at their rev: a
/// fail stays failed until something changes (the pack says so), so no pack serves it again
pub fn pending_entries(lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    lists.iter().flat_map(|l| {
        let r = records(&l.id);
        // A shell card is played hidden (`rr --testrun-check LIST TEST`), not in a tester's game
        pending(l, &r).into_iter().filter(|t| t.shell.is_none() && last_verdict(t, &r) != Some(Verdict::Fail)).map(|t| Entry { list: l.id.clone(), test: t.id.clone() }).collect::<Vec<_>>()
    }).collect()
}

/// The cards a session without a pack does not serve because they failed at their rev: they
/// count as held, "failed; waiting for a fix"
pub fn failed_waiting(lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    lists.iter().flat_map(|l| {
        let r = records(&l.id);
        l.tests.iter().filter(|t| t.shell.is_none() && t.hold.is_none() && last_verdict(t, &r) == Some(Verdict::Fail)).map(|t| Entry { list: l.id.clone(), test: t.id.clone() }).collect::<Vec<_>>()
    }).collect()
}

/// What the summary says of a card a session does not serve because it failed
pub const FAILED_WAITING: &str = "failed; waiting for a fix";

fn entry_test<'a>(lists: &'a [List], e: &Entry) -> Option<&'a Test> {
    lists.iter().find(|l| l.id == e.list)?.test(&e.test)
}

/// The cards a session plays, and the cards it holds back. `entries` bring their predecessors
/// (the cards a carried card and a follower need), then every card that is held (its `hold`, or
/// `held` says so) or carries on a held card is taken out, and what is left is put in the
/// session's order: by level and setup, so a loaded level is used again.
pub fn session(lists: &[List], entries: &[Entry], held: &dyn Fn(&Entry) -> bool) -> (Vec<Entry>, Vec<Entry>) {
    let (queue, out, _) = session_full(lists, entries, held);
    (queue, out)
}

/// `session`, and the cards in its queue that are only there to stage another (the predecessors
/// of a kept card that were not asked for): they are played with no verdict asked
pub fn session_full(lists: &[List], entries: &[Entry], held: &dyn Fn(&Entry) -> bool) -> (Vec<Entry>, Vec<Entry>, Vec<Entry>) {
    let all = crate::testrun_order::with_predecessors(lists, entries);
    // A card no list has cannot be staged: it is held back, never queued
    let is_held = |e: &Entry| held(e) || entry_test(lists, e).is_none_or(|t| t.hold.is_some());
    let (keep, out): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(|e| !crate::testrun_order::chain_held(lists, e, &is_held));
    // A predecessor that is not asked for (it passed) stays only when a kept card needs it
    let needed = |c: &Entry| {
        entries.contains(c) || keep.iter().any(|k| {
            let mut at = crate::testrun_order::predecessor(lists, k);
            while let Some(p) = at {
                if p == *c {
                    return true;
                }
                at = crate::testrun_order::predecessor(lists, &p);
            }
            false
        })
    };
    let keep: Vec<Entry> = keep.iter().filter(|c| needed(c)).cloned().collect();
    let setup: Vec<Entry> = keep.iter().filter(|c| !entries.contains(c)).cloned().collect();
    (crate::testrun_order::session_order(lists, &keep), out, setup)
}

/// The session pack the coordinator builds for a build (`tools/testrun_pack.py`): the cards to
/// serve with their freshness word (`new`, `changed`, `recheck`), the cards that passed by
/// themselves, and the cards held back with why
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pack {
    pub build: String,
    /// When it was made, UTC `yyyymmdd-hhmmss` as a record's `time`
    pub made: String,
    pub serve: Vec<(Entry, String)>,
    pub auto: Vec<Entry>,
    pub held: Vec<(Entry, String)>,
}

/// Where the pack is: `pack.txt` beside the results
pub fn pack_file(root: &Path) -> PathBuf {
    root.join("test-runs").join("pack.txt")
}

/// A pack's text: `# pack <build> <made>`, then a line a card: `serve L/T new|changed|recheck`,
/// `auto L/T`, `held L/T <why>`. Blank lines and other `#` lines are skipped.
pub fn read_pack(text: &str) -> Result<Pack, String> {
    let mut pack: Option<Pack> = None;
    let entry = |name: &str| -> Option<Entry> {
        let (list, test) = name.split_once('/')?;
        (!list.is_empty() && !test.is_empty()).then(|| Entry { list: list.to_string(), test: test.to_string() })
    };
    let mut n = 0;
    for (i, line) in text.lines().enumerate() {
        n = i + 1;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(p) = pack.as_mut() else {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                ["#", "pack", build, made] => pack = Some(Pack { build: build.to_string(), made: made.to_string(), ..Pack::default() }),
                _ => return Err(format!("line {n}: a pack begins with \"# pack <build> <made>\"")),
            }
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (name, word) = rest.trim().split_once(' ').map_or((rest.trim(), ""), |(a, b)| (a, b.trim()));
        let Some(e) = entry(name) else { return Err(format!("line {n}: {name:?} is not LIST/TEST")) };
        match kind {
            "serve" if ["new", "changed", "recheck"].contains(&word) => p.serve.push((e, word.to_string())),
            "serve" => return Err(format!("line {n}: a served card is new, changed or recheck, not {word:?}")),
            "auto" if word.is_empty() => p.auto.push(e),
            "held" => p.held.push((e, word.to_string())),
            _ => return Err(format!("line {n}: a line is serve, auto or held, not {line:?}")),
        }
    }
    pack.ok_or_else(|| format!("line {}: a pack begins with \"# pack <build> <made>\"", n.max(1)))
}

/// The pack a session with no list plays: none without a pack file (`text`); for another build,
/// or a pack that cannot be read, the line to say instead
pub fn pack_for(text: Option<&str>, build: &str) -> Result<Option<Pack>, String> {
    let Some(text) = text else { return Ok(None) };
    let pack = read_pack(text).map_err(|e| format!("pack.txt: {e}: playing every list's pending cards"))?;
    if pack.build != build {
        return Err(format!("the pack is for build {}: playing every list's pending cards", pack.build));
    }
    Ok(Some(pack))
}

/// A tester's session as it is read from the data folder
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionPlan {
    /// The pack played, when there is one for this build and no list is named
    pub pack: Option<Pack>,
    /// The cards to play, in order
    pub queue: Vec<Entry>,
    /// How many cards are held back for the coordinator
    pub held: usize,
    /// How many of the held cards failed and wait for a fix (counted in `held`; with no pack)
    pub failed: usize,
    /// The queue's cards that only stage another: played with no verdict asked
    pub setup: Vec<Entry>,
    /// Why a pack there is not played, to say
    pub said: Option<String>,
}

/// A tester's session from the data folder `root`: with no list named, the pack for `build` when
/// there is one (its cards not answered since it was made), else every list's pending cards; and
/// how many cards are held back. A restart for the session's next level reads it again the same
/// way, so the pack's words and counts go on to the end of the session.
pub fn plan_session(lists: &[List], root: &Path, list_named: bool, build: &str) -> SessionPlan {
    let records = |id: &str| read_records(&results_file(root, id));
    let (pack, said) = if list_named {
        (None, None)
    } else {
        match pack_for(std::fs::read_to_string(pack_file(root)).ok().as_deref(), build) {
            Ok(p) => (p, None),
            Err(why) => (None, Some(why)),
        }
    };
    let (queue, held, failed, setup) = match &pack {
        Some(p) => {
            let (queue, out, setup) = pack_session_full(p, lists, &records);
            (queue, out.iter().filter(|e| !p.held.iter().any(|(h, _)| h == *e)).count() + p.held.len(), 0, setup)
        }
        None => {
            let (queue, out, setup) = session_full(lists, &pending_entries(lists, &records), &|_| false);
            let failed = failed_waiting(lists, &records).len();
            (queue, out.len() + failed, failed, setup)
        }
    };
    SessionPlan { pack, queue, held, failed, setup, said }
}

/// Whether a card was answered (a pass, a fail or a skip; a note is not an answer) after `since`
fn answered_since(e: &Entry, records: &[Record], since: &str, rev: Option<u32>) -> bool {
    // An answer given at another rev is not an answer to this card as it is now
    records.iter().any(|r| r.list == e.list && r.test == e.test && rev.is_none_or(|v| r.rev == v) && r.verdict != Verdict::Note && r.time.as_str() > since)
}

/// The pack's cards still to serve (those not answered since it was made), with their
/// predecessors, less what is held or carries on what is held (by a card's `hold` or by the
/// pack), in the session's order
pub fn pack_queue(pack: &Pack, lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    pack_session(pack, lists, records).0
}

/// `pack_queue`, and the cards it holds back
pub fn pack_session(pack: &Pack, lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> (Vec<Entry>, Vec<Entry>) {
    let (queue, out, _) = pack_session_full(pack, lists, records);
    (queue, out)
}

/// `pack_session`, and the queue's cards that only stage another (see `session_full`)
pub fn pack_session_full(pack: &Pack, lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> (Vec<Entry>, Vec<Entry>, Vec<Entry>) {
    let mut by_list: Vec<(String, Vec<Record>)> = Vec::new();
    let mut serve: Vec<Entry> = Vec::new();
    for (e, _) in &pack.serve {
        if !by_list.iter().any(|(l, _)| *l == e.list) {
            by_list.push((e.list.clone(), records(&e.list)));
        }
        let r = &by_list.iter().find(|(l, _)| *l == e.list).unwrap().1;
        if !answered_since(e, r, &pack.made, entry_test(lists, e).map(|t| t.rev)) {
            serve.push(e.clone());
        }
    }
    session_full(lists, &serve, &|e| pack.held.iter().any(|(h, _)| h == e))
}

/// How fresh a card is for the tester, for its card's head: the pack's word for it when it has
/// one (`new`, `changed`, `recheck`); without, new when it has no verdict at its rev, and to
/// check again after a fix when the last one was a fail. `records` are its list's.
pub fn freshness(test: &Test, records: &[Record], pack_word: Option<&str>) -> Option<&'static str> {
    if let Some(word) = pack_word {
        return match word {
            "new" => Some("new"),
            "changed" => Some("changed since you passed it"),
            "recheck" => Some("re-check after a fix"),
            _ => None,
        };
    }
    match last_verdict(test, records) {
        None => Some("new"),
        Some(Verdict::Fail) => Some("re-check after a fix"),
        _ => None,
    }
}

/// The queue as one word for the command line of a restart, and back
pub fn queue_word(queue: &[Entry], at: usize) -> String {
    queue_word_with(queue, at, &[])
}

/// `queue_word`, with the cards that only stage another marked (`~list/test`)
pub fn queue_word_with(queue: &[Entry], at: usize, setup: &[Entry]) -> String {
    let items: Vec<String> = queue.iter().map(|e| format!("{}{}/{}", if setup.contains(e) { "~" } else { "" }, e.list, e.test)).collect();
    format!("{}@{at}", items.join(","))
}

/// The cards a queue word marks as only staging another
pub fn parse_queue_setup(word: &str) -> Vec<Entry> {
    let Some((items, _)) = word.rsplit_once('@') else { return Vec::new() };
    items.split(',').filter_map(|s| {
        let (list, test) = s.strip_prefix('~')?.split_once('/')?;
        Some(Entry { list: list.to_string(), test: test.to_string() })
    }).collect()
}

/// A restart's queue, brought up to date with what the lists and results say now: the cards after
/// the one to stage that are answered at their rev (by another game), or that no list has, are
/// dropped, and so are staging cards nothing left needs. The cards up to `at` stay as they are.
pub fn refresh_queue(lists: &[List], queue: Vec<Entry>, at: usize, setup: &[Entry], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    let mut kept: Vec<Entry> = Vec::new();
    let mut needed: Vec<Entry> = Vec::new();
    for (i, e) in queue.iter().enumerate().rev() {
        if i <= at {
            kept.push(e.clone());
            continue;
        }
        let Some(test) = entry_test(lists, e) else { continue };
        if setup.contains(e) {
            if needed.contains(e) {
                kept.push(e.clone());
            }
            continue;
        }
        if last_verdict(test, &records(&e.list)).is_some() {
            continue;
        }
        let mut at = crate::testrun_order::predecessor(lists, e);
        while let Some(p) = at {
            needed.push(p.clone());
            at = crate::testrun_order::predecessor(lists, &p);
        }
        kept.push(e.clone());
    }
    kept.reverse();
    kept
}

pub fn parse_queue_word(word: &str) -> Option<(Vec<Entry>, usize)> {
    let (items, at) = word.rsplit_once('@')?;
    let queue = items.split(',').filter(|s| !s.is_empty()).map(|s| {
        let (list, test) = s.trim_start_matches('~').split_once('/')?;
        Some(Entry { list: list.to_string(), test: test.to_string() })
    }).collect::<Option<Vec<_>>>()?;
    Some((queue, at.parse().ok()?))
}

/// The counts a summary card gives for the queued tests of a list
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub pass: usize,
    pub fail: usize,
    pub skip: usize,
    /// Notes the player wrote, not counting what followed a fail
    pub notes: usize,
    pub left: usize,
}

pub fn counts(list: &List, tests: &[&str], records: &[Record]) -> Counts {
    let mut c = Counts::default();
    for t in tests.iter().filter_map(|id| list.test(id)) {
        match last_verdict(t, records) {
            Some(Verdict::Pass) => c.pass += 1,
            Some(Verdict::Fail) => c.fail += 1,
            Some(Verdict::Skip) => c.skip += 1,
            _ => c.left += 1,
        }
        let fail_marks: Vec<&str> = records.iter().filter(|r| r.test == t.id && r.rev == t.rev && r.verdict == Verdict::Fail).map(|r| r.mark.as_str()).collect();
        c.notes += records.iter().filter(|r| r.test == t.id && r.rev == t.rev && r.verdict == Verdict::Note && !fail_marks.contains(&r.mark.as_str())).count();
    }
    c
}

// ---------------------------------------------------------------------------------------------
// The note box and the tag panel

/// The tags a fail (or a note) is given: the id the results keep and the label the card shows, in
/// the card's order. Keys 1 to 9 tick them in this order.
pub const TAGS: [(&str, &str); 9] = [
    ("setup", "Card setup broke"),
    ("teammates", "Teammates in the way"),
    ("missing-asset", "Missing texture or model"),
    ("not-original", "Not like the original"),
    ("wrong-effect", "Wrong effect or sound"),
    ("placement", "Placement or spacing off"),
    ("readability", "Hard to read or too small"),
    ("polish", "Looks cheap or needs polish"),
    ("idea", "Idea or feature request"),
];

/// The tag a scene that would not set up is given: the card is at fault, not the feature
const SETUP_TAG: usize = 0;

/// The on-screen keyboard's keys, a row each, and its last row of keys that do more than type
pub const KEYBOARD: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZ0123", "456789.,?!"];
pub const KEYBOARD_ACTIONS: [&str; 3] = ["SPACE", "DEL", "SAVE"];

/// What a key of the on-screen keyboard did
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPress {
    Typed,
    Erased,
    /// Done with the keyboard
    Save,
}

/// The box a fail or a note opens. On a fail it is the tag panel: the fail is recorded when it
/// closes, with the tags ticked and the note typed. On a note it is kept on the card when it
/// closes, and the verdict carries it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteBox {
    pub text: String,
    /// Whether a fail opened it (the tag panel), or a note
    pub fail: bool,
    /// The on-screen keyboard's cursor (row, column), while it is open
    pub keys: Option<(usize, usize)>,
    /// The ticked tags, a bit each in `TAGS` order
    pub tags: u16,
    /// The tag the pad's cursor is on
    pub cursor: usize,
}

impl NoteBox {
    pub fn typed(&mut self, ch: char) {
        if !ch.is_control() && self.text.chars().count() < NOTE_WIDTH {
            self.text.push(ch);
        }
    }

    pub fn erase(&mut self) {
        self.text.pop();
    }

    /// Ticks the tag `i` (0 is the first), or takes its tick off
    pub fn toggle(&mut self, i: usize) {
        if i < TAGS.len() {
            self.tags ^= 1 << i;
        }
    }

    pub fn ticked(&self, i: usize) -> bool {
        self.tags & (1 << i) != 0
    }

    /// Moves the tag cursor, round the ends
    pub fn step(&mut self, by: isize) {
        self.cursor = (self.cursor as isize + by).rem_euclid(TAGS.len() as isize) as usize;
    }

    /// The ids of the ticked tags, in `TAGS` order
    pub fn tag_ids(&self) -> Vec<String> {
        TAGS.iter().enumerate().filter(|(i, _)| self.ticked(*i)).map(|(_, (id, _))| id.to_string()).collect()
    }

    /// The note as it is written down
    pub fn note(&self) -> &str {
        self.text.trim()
    }

    /// Nothing typed and nothing ticked
    pub fn is_empty(&self) -> bool {
        self.note().is_empty() && self.tags == 0
    }

    /// How many keys a row of the on-screen keyboard has
    fn row_len(row: usize) -> usize {
        KEYBOARD.get(row).map_or(KEYBOARD_ACTIONS.len(), |r| r.len())
    }

    /// Opens the on-screen keyboard, or closes it
    pub fn toggle_keys(&mut self) {
        self.keys = if self.keys.is_some() { None } else { Some((0, 0)) };
    }

    /// Moves the keyboard's cursor, round the edges
    pub fn move_keys(&mut self, dx: isize, dy: isize) {
        let Some((row, col)) = self.keys else { return };
        let row = (row as isize + dy).rem_euclid(KEYBOARD.len() as isize + 1) as usize;
        let col = col.min(Self::row_len(row) - 1);
        let col = (col as isize + dx).rem_euclid(Self::row_len(row) as isize) as usize;
        self.keys = Some((row, col));
    }

    /// Presses the key under the cursor
    pub fn press_key(&mut self) -> Option<KeyPress> {
        let (row, col) = self.keys?;
        Some(match KEYBOARD.get(row) {
            Some(keys) => {
                self.typed(keys.as_bytes()[col] as char);
                KeyPress::Typed
            }
            None => match KEYBOARD_ACTIONS[col] {
                "SPACE" => {
                    self.typed(' ');
                    KeyPress::Typed
                }
                "DEL" => {
                    self.erase();
                    KeyPress::Erased
                }
                _ => KeyPress::Save,
            },
        })
    }

    /// The keyboard as lines of text, three columns a key, with the cursor's key in brackets
    pub fn keyboard_lines(&self) -> Vec<String> {
        let Some((row, col)) = self.keys else { return Vec::new() };
        let cell = |r: usize, c: usize, text: &str| if (r, c) == (row, col) { format!("[{text}]") } else { format!(" {text} ") };
        let mut lines: Vec<String> = KEYBOARD.iter().enumerate().map(|(r, keys)| keys.chars().enumerate().map(|(c, k)| cell(r, c, &k.to_string())).collect()).collect();
        lines.push(KEYBOARD_ACTIONS.iter().enumerate().map(|(c, a)| cell(KEYBOARD.len(), c, a)).collect::<Vec<_>>().join(""));
        lines
    }
}

// ---------------------------------------------------------------------------------------------
// Keys and the pad's card mode

/// What the player asked of the run
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Pass,
    Fail,
    Note,
    Skip,
    Redo,
    Back,
    /// Enter (`pad: false`), or the pad's A in the box (`pad: true`)
    NoteSave { pad: bool },
    NoteCancel,
    NoteErase,
    /// A key 1 to 9 ticks its tag (0 is the first)
    ToggleTag(usize),
    /// The pad opens the on-screen keyboard, or closes it
    Keys,
    /// The pad moves the keyboard's cursor (columns, rows), or with it closed, the tag cursor
    Move(isize, isize),
    /// The picker opens, or with it open, closes
    Pick,
    /// The picker's choice moves by this many cards
    PickMove(isize),
    /// The picker's filter goes on (1) or back (-1)
    PickFilter(isize),
    /// The picker's Backspace
    PickErase,
    /// The picker plays the card it has chosen
    PickGo,
}

/// How many cards the picker lists at once
///
/// ours: 12, which with its header and hints is a card of 18 lines, taller than a test's own
/// (about 10) and still clear of the window's edges at 480 units high.
pub const PICK_ROWS: usize = 12;

/// How far the picker's page keys (and the pad's d-pad left and right) move the choice
pub const PICK_PAGE: isize = 10;

/// What a key or a pad button means to a run
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    /// Not the run's: it goes on to the game
    Pass,
    /// The run's, and nothing comes of it
    Swallow,
    /// A command, and whether the pad gave it
    Cmd(Cmd, bool),
    /// The key that hides the card went down or up
    Hide(bool),
}

/// The run's keys: Ctrl with a digit (the NumPad's or the top row's), the pad's View held with a
/// face button, and the pad's card mode
#[derive(Clone, Copy, Debug, Default)]
pub struct Control {
    view: bool,
    /// The pad's card mode: View + Menu turns it on or off, and a verdict ends it. While it is on
    /// the face buttons and the d-pad give the verdicts, and the rest of the pad does nothing.
    pub card_mode: bool,
    /// Left and Right Ctrl held: the keyboard's verdict keys count only with one of them, so the
    /// game keeps the NumPad and the digits
    ctrl: [bool; 2],
    /// The digit the NumPad verdict key just pressed types, which is not typed
    eat: Option<char>,
    /// A Shift key is held: Tab in the picker goes back a filter
    shift: bool,
}

impl Control {
    /// Whether a typed character is the one a verdict key made, and so not typed
    pub fn eats(&mut self, ch: char) -> bool {
        self.eat.take() == Some(ch)
    }

    /// The window lost focus, or the pad went: nothing stays held, and card mode is over
    pub fn let_go(&mut self) {
        *self = Control::default();
    }

    /// A key or button went down (`repeat`: it is held and repeating) or up. `note_open`: the
    /// tag panel or the note box is open, and takes the keys and the pad.
    pub fn key(&mut self, input: Input, down: bool, repeat: bool, note_open: bool) -> Handled {
        self.key_in(input, down, repeat, note_open, false)
    }

    /// `key`, with `picker_open` too: the card picker is open and takes the keys and the pad
    pub fn key_in(&mut self, input: Input, down: bool, repeat: bool, note_open: bool, picker_open: bool) -> Handled {
        let pad = input.is_pad();
        if matches!(input, Input::LeftCtrl | Input::RightCtrl) {
            self.ctrl[(input == Input::RightCtrl) as usize] = down;
            return Handled::Pass;
        }
        let ctrl = self.ctrl.contains(&true);
        if matches!(input, Input::LeftShift | Input::RightShift) {
            self.shift = down;
            return Handled::Pass;
        }
        // The character a verdict key types comes straight after it, or not at all
        if down && !repeat {
            self.eat = None;
        }
        match input {
            Input::PadView => {
                self.view = down;
                return Handled::Swallow;
            }
            Input::PadMenu if !note_open && !picker_open => {
                if down && !repeat && self.view {
                    self.card_mode = !self.card_mode;
                }
                return Handled::Swallow;
            }
            _ => {}
        }
        // Ctrl and a digit, the NumPad's or the top row's, give a verdict anywhere, in the box too
        if ctrl {
            let cmd = match input {
                Input::Kp7 | Input::Num7 => Some((Cmd::Pass, '7')),
                Input::Kp8 | Input::Num8 => Some((Cmd::Fail, '8')),
                Input::Kp9 | Input::Num9 => Some((Cmd::Note, '9')),
                Input::Kp5 | Input::Num5 => Some((Cmd::Skip, '5')),
                Input::Kp6 | Input::Num6 => Some((Cmd::Redo, '6')),
                Input::Kp0 | Input::Num0 => Some((Cmd::Pick, '0')),
                _ => None,
            };
            if let Some((cmd, digit)) = cmd {
                if !down {
                    return Handled::Swallow;
                }
                self.eat = Some(digit);
                return if repeat { Handled::Swallow } else { Handled::Cmd(cmd, false) };
            }
        }
        // The picker: the keyboard types, searches and moves; the pad moves, filters, plays and
        // closes. Anything else is the picker's too, so nothing reaches the game.
        if picker_open {
            return match (input, down) {
                (Input::Enter | Input::KpEnter, true) if !repeat => Handled::Cmd(Cmd::PickGo, false),
                (Input::Escape, true) if !repeat => Handled::Cmd(Cmd::Pick, false),
                (Input::Backspace, true) => Handled::Cmd(Cmd::PickErase, false),
                (Input::Tab, true) if !repeat => Handled::Cmd(Cmd::PickFilter(if self.shift { -1 } else { 1 }), false),
                (Input::UpArrow, true) => Handled::Cmd(Cmd::PickMove(-1), false),
                (Input::DownArrow, true) => Handled::Cmd(Cmd::PickMove(1), false),
                (Input::PageUp, true) => Handled::Cmd(Cmd::PickMove(-PICK_PAGE), false),
                (Input::PageDown, true) => Handled::Cmd(Cmd::PickMove(PICK_PAGE), false),
                (Input::PadDUp | Input::PadLUp, true) => Handled::Cmd(Cmd::PickMove(-1), true),
                (Input::PadDDown | Input::PadLDown, true) => Handled::Cmd(Cmd::PickMove(1), true),
                (Input::PadDLeft | Input::PadLLeft, true) => Handled::Cmd(Cmd::PickMove(-PICK_PAGE), true),
                (Input::PadDRight | Input::PadLRight, true) => Handled::Cmd(Cmd::PickMove(PICK_PAGE), true),
                (Input::PadLb, true) if !repeat => Handled::Cmd(Cmd::PickFilter(-1), true),
                (Input::PadRb, true) if !repeat => Handled::Cmd(Cmd::PickFilter(1), true),
                (Input::PadA, true) if !repeat => Handled::Cmd(Cmd::PickGo, true),
                (Input::PadB | Input::PadMenu, true) if !repeat => Handled::Cmd(Cmd::Pick, true),
                _ => Handled::Swallow,
            };
        }
        if note_open {
            return match (input, down) {
                (Input::Enter | Input::KpEnter, true) if !repeat => Handled::Cmd(Cmd::NoteSave { pad: false }, false),
                (Input::Escape, true) if !repeat => Handled::Cmd(Cmd::NoteCancel, false),
                (Input::Backspace, true) => Handled::Cmd(Cmd::NoteErase, false),
                // The pad: the d-pad or the stick moves, A ticks (or presses a key of the on-screen
                // keyboard), B records the fail, X deletes on the keyboard, Y opens it, Menu leaves
                (Input::PadDUp | Input::PadLUp, true) if !repeat => Handled::Cmd(Cmd::Move(0, -1), true),
                (Input::PadDDown | Input::PadLDown, true) if !repeat => Handled::Cmd(Cmd::Move(0, 1), true),
                (Input::PadDLeft | Input::PadLLeft, true) if !repeat => Handled::Cmd(Cmd::Move(-1, 0), true),
                (Input::PadDRight | Input::PadLRight, true) if !repeat => Handled::Cmd(Cmd::Move(1, 0), true),
                (Input::PadA, true) if !repeat => Handled::Cmd(Cmd::NoteSave { pad: true }, true),
                (Input::PadB, true) if !repeat => Handled::Cmd(Cmd::Fail, true),
                (Input::PadX, true) if !repeat => Handled::Cmd(Cmd::NoteErase, true),
                (Input::PadY, true) if !repeat => Handled::Cmd(Cmd::Keys, true),
                (Input::PadMenu, true) if !repeat => Handled::Cmd(Cmd::NoteCancel, true),
                _ => Handled::Swallow,
            };
        }
        if matches!(input, Input::KpPeriod | Input::Period) && ctrl {
            return Handled::Hide(down);
        }
        // View held and a face button (or the d-pad, or LB) gives a verdict straight away, with no
        // card mode; the pad's other buttons, and every button let go, stay the game's
        if pad && self.view && !self.card_mode && down {
            let cmd = match input {
                Input::PadA => Some(Cmd::Pass),
                Input::PadB => Some(Cmd::Fail),
                Input::PadX => Some(Cmd::Note),
                Input::PadY => Some(Cmd::Skip),
                Input::PadDUp => Some(Cmd::Redo),
                Input::PadDLeft => Some(Cmd::Back),
                Input::PadLb => Some(Cmd::Pick),
                _ => None,
            };
            if let Some(cmd) = cmd {
                return if repeat { Handled::Swallow } else { Handled::Cmd(cmd, true) };
            }
        }
        if pad && self.card_mode {
            return match (input, down && !repeat) {
                (Input::PadLb, true) => Handled::Cmd(Cmd::Pick, true),
                (Input::PadA, true) => Handled::Cmd(Cmd::Pass, true),
                (Input::PadB, true) => Handled::Cmd(Cmd::Fail, true),
                (Input::PadY, true) => Handled::Cmd(Cmd::Skip, true),
                (Input::PadDUp, true) => Handled::Cmd(Cmd::Redo, true),
                (Input::PadDLeft, true) => Handled::Cmd(Cmd::Back, true),
                // X is not the run's
                (Input::PadX, _) => Handled::Pass,
                _ => Handled::Swallow,
            };
        }
        if ctrl && input == Input::Delete {
            return if down && !repeat { Handled::Cmd(Cmd::Back, false) } else { Handled::Swallow };
        }
        Handled::Pass
    }
}

// ---------------------------------------------------------------------------------------------
// The run

/// Seconds a list error stays on the card before the next test starts
pub const ERROR_SECONDS: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// The level loads and the steps run
    SettingUp,
    /// The card asks its question
    Showing,
    /// The tag panel (after a fail) or the note box
    Note(NoteBox),
    /// The card picker, over the card or the summary it was opened from
    Picker(Picker),
    /// The scene could not be staged: why, and when it was said
    Error { reason: String, since: f32 },
    /// A list is done, or the last
    Summary,
    /// The run is over: the keys are the game's again
    Over,
}

/// What the client does for the run
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Write this record
    Record(Record),
    /// Take a mark, in a folder of this name
    Mark(String),
    /// Stage the scene of the queue's entry at this place
    Stage(usize),
    /// The queue's entry at this place is shown on the scene that is up, as it is (a follower
    /// after its head): nothing is staged, and the scene's auto-checks stay the head's
    Share(usize),
}

pub struct Run {
    pub lists: Vec<List>,
    /// Lists that could not be played, which the first card says; it goes on a key
    pub broken: Vec<Broken>,
    /// The queue's cards that only stage another: played with no verdict asked, and never recorded
    pub setup: Vec<Entry>,
    /// The files the lists were read from, so a card's list is read again before it is staged;
    /// none for lists that are built in
    pub files: Option<Vec<PathBuf>>,
    pub queue: Vec<Entry>,
    pub at: usize,
    pub phase: Phase,
    /// The pad in use, whose buttons the card names; none for the keyboard. The client sets it
    /// each frame (`set_pad`).
    pub pad: Option<PadLabels>,
    /// A note kept on the card: the verdict carries it, and a card left without one writes it as
    /// a note record
    pub pending: Option<NoteBox>,
    pub build: String,
    /// What the scene looks like now against its expect lines and budget, for the card and the
    /// records (the client keeps it up to date)
    pub scene: SceneInfo,
    /// The pack's served cards, each with its freshness word (`new`, `changed`, `recheck`); empty
    /// without a pack
    pub fresh: Vec<(Entry, String)>,
    /// The cards that passed by themselves, which the summary counts
    pub auto: Vec<Entry>,
    /// How many cards were held back for the coordinator, which the summary says
    pub held: usize,
    /// How many of them failed and wait for a fix
    pub failed: usize,
    /// The cards the picker lists, which the client keeps up to date (`pick_items`)
    pub picks: Vec<PickItem>,
    /// The phase the picker was opened from, which closing it goes back to
    picked_from: Option<Phase>,
    /// The pad is on the card (its card mode), which the client sets before it asks for the card;
    /// a preview (`armed`) holds it on
    pub armed: bool,
    hold_armed: bool,
    marks: u32,
    last_mark: Option<String>,
    /// The tester left the run from its last summary: the game closes, which ends the session
    pub left: bool,
}

/// How the scene being played stands: what its records carry, and what its card shows
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneInfo {
    pub seed: Option<u64>,
    /// Each expect line and where it stands
    pub checks: Vec<(String, Check)>,
    pub perf: String,
    /// The card's line for a scene under its frame budget
    pub slow: Option<String>,
    /// While the scene is set up: the scripted seconds still to run (a wait, a walk), whether they are being run
    /// through quickly, the step now under way, and whether setup has taken far longer than its script says
    pub setup_left: Option<f32>,
    pub fast: bool,
    pub step: String,
    pub stuck: bool,
}

impl SceneInfo {
    /// The results' form of the checks: `line=state` joined by `;`
    pub fn checks_text(&self) -> String {
        self.checks.iter().map(|(l, c)| format!("{l}={}", c.name())).collect::<Vec<_>>().join(";")
    }
}

impl Run {
    /// A run over `queue`, from entry `at`. `marks` is how many marks there are already.
    pub fn new(lists: Vec<List>, queue: Vec<Entry>, at: usize, build: &str, marks: u32) -> Run {
        let phase = if at < queue.len() { Phase::SettingUp } else { Phase::Over };
        Run { lists, broken: Vec::new(), setup: Vec::new(), files: None, queue, at, phase, pad: None, pending: None, build: build.to_string(), scene: SceneInfo::default(), fresh: Vec::new(), auto: Vec::new(), held: 0, failed: 0, picks: Vec::new(), picked_from: None, armed: false, hold_armed: false, marks, last_mark: None, left: false }
    }

    /// The session's pack (its freshness words and auto-passed cards) and how many cards it holds back
    pub fn take_session(&mut self, plan: &SessionPlan) {
        (self.fresh, self.auto) = plan.pack.as_ref().map_or((Vec::new(), Vec::new()), |p| (p.serve.clone(), p.auto.clone()));
        self.held = plan.held;
        self.failed = plan.failed;
        self.setup = plan.setup.clone();
    }

    pub fn on(&self) -> bool {
        self.phase != Phase::Over || !self.broken.is_empty()
    }

    pub fn note_open(&self) -> bool {
        matches!(self.phase, Phase::Note(_))
    }

    pub fn picker_open(&self) -> bool {
        matches!(self.phase, Phase::Picker(_))
    }

    /// The tag panel, the note box or the picker is open, and takes every key
    pub fn boxed(&self) -> bool {
        self.note_open() || self.picker_open()
    }

    /// The pad in use now, or none for the keyboard
    pub fn set_pad(&mut self, pad: Option<PadLabels>) {
        self.pad = pad;
    }

    fn entry_test(&self, i: usize) -> Option<(&List, &Test)> {
        let e = self.queue.get(i)?;
        let list = self.lists.iter().find(|l| l.id == e.list)?;
        Some((list, list.test(&e.test)?))
    }

    /// The list and test being played
    pub fn current(&self) -> Option<(&List, &Test)> {
        self.entry_test(self.at)
    }

    /// The list and test the card is about: the one being played, or in a summary the last of the list that ended
    pub fn shown(&self) -> Option<(&List, &Test)> {
        let last = self.queue.len().checked_sub(1)?;
        let shown = if self.phase == Phase::Summary { self.at.saturating_sub(1) } else { self.at };
        self.entry_test(shown.min(last))
    }

    /// The scene is staged: the card asks its question
    /// A card that only stages another is not asked about: it goes on at once
    pub fn ready(&mut self) -> Vec<Effect> {
        if self.phase == Phase::SettingUp {
            self.phase = Phase::Showing;
            if self.queue.get(self.at).is_some_and(|e| self.setup.contains(e)) {
                return self.go_on();
            }
        }
        Vec::new()
    }

    fn record(&self, verdict: Verdict, note: &str, tags: Vec<String>, mark: &str) -> Option<Record> {
        // A card that only stages another has no answer of the tester's
        if self.queue.get(self.at).is_some_and(|e| self.setup.contains(e)) {
            return None;
        }
        let (list, test) = self.current()?;
        Some(Record { list: list.id.clone(), test: test.id.clone(), rev: test.rev, verdict, note: note.to_string(), mark: mark.to_string(), build: self.build.clone(), time: now_stamp(),
            seed: self.scene.seed, checks: self.scene.checks_text(), perf: self.scene.perf.clone(), tags, by: None })
    }

    /// A verdict's record, with the note and tags of a box (and its mark) when there is one
    fn verdict(&self, verdict: Verdict, note: Option<&NoteBox>) -> Option<Effect> {
        let mark = note.and(self.last_mark.clone()).unwrap_or_default();
        let (text, tags) = note.map_or((String::new(), Vec::new()), |n| (n.note().to_string(), n.tag_ids()));
        self.record(verdict, &text, tags, &mark).map(Effect::Record)
    }

    /// The next mark's folder name
    fn new_mark(&mut self) -> String {
        self.marks += 1;
        let (list, test) = self.current().map(|(l, t)| (l.id.clone(), t.id.clone())).unwrap_or_default();
        format!("{:04}-{list}-{test}", self.marks)
    }

    /// A note kept on the card is written down as a note, when the card is left without a verdict
    fn flush_pending(&mut self) -> Vec<Effect> {
        match self.pending.take() {
            Some(note) if !note.is_empty() => self.verdict(Verdict::Note, Some(&note)).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// The scene could not be staged: it is skipped with the reason, which the card shows
    pub fn failed(&mut self, reason: &str, now: f32) -> Vec<Effect> {
        let out: Vec<Effect> = self.record(Verdict::Skip, reason, Vec::new(), "").into_iter().map(Effect::Record).collect();
        self.phase = Phase::Error { reason: reason.to_string(), since: now };
        out
    }

    /// Time passing: a list error goes after a few seconds
    pub fn tick(&mut self, now: f32) -> Vec<Effect> {
        match &self.phase {
            Phase::Error { since, .. } if now - since >= ERROR_SECONDS => self.advance(false),
            _ => Vec::new(),
        }
    }

    /// Whether any key goes on from the card it is on (a list error or a summary)
    pub fn any_key(&mut self) -> Vec<Effect> {
        match self.phase {
            Phase::Error { .. } => self.advance(false),
            Phase::Summary => {
                if self.at >= self.queue.len() {
                    self.phase = Phase::Over;
                    self.left = true;
                    Vec::new()
                } else {
                    self.phase = Phase::SettingUp;
                    vec![Effect::Stage(self.at)]
                }
            }
            _ => Vec::new(),
        }
    }

    /// The next test, or the summary when there is none. `shown` says the scene of the card left
    /// was up: a follower of it is then shown on it at once, without its auto-checks (the first
    /// card shown on a scene carries them), and anything else is staged.
    fn advance(&mut self, shown: bool) -> Vec<Effect> {
        let before = self.current().map(|(_, t)| t.clone());
        self.at += 1;
        self.skip_held();
        let Some((_, next)) = self.current() else {
            self.phase = Phase::Summary;
            return Vec::new();
        };
        if shown && before.is_some_and(|b| crate::testrun_order::follow(&b, next) == crate::testrun_order::Follow::SameScene) {
            self.phase = Phase::Showing;
            self.scene.checks.clear();
            return vec![Effect::Share(self.at)];
        }
        self.phase = Phase::SettingUp;
        vec![Effect::Stage(self.at)]
    }

    /// A hold added to a list file while the game runs takes effect: the next card's list is
    /// read again, and a card that is held now, or carries on a held card, is passed over
    fn skip_held(&mut self) {
        while let Some(e) = self.queue.get(self.at).cloned() {
            if let Some(fresh) = self.reread(&e.list) {
                if let Some(i) = self.lists.iter().position(|l| l.id == fresh.id) {
                    self.lists[i] = fresh;
                }
            }
            let held = |c: &Entry| entry_test(&self.lists, c).is_some_and(|t| t.hold.is_some());
            if !crate::testrun_order::chain_held(&self.lists, &e, &held) {
                break;
            }
            self.at += 1;
        }
    }

    /// The list `id` as its file says now; none when the lists were not read from files or it
    /// does not read
    fn reread(&self, id: &str) -> Option<List> {
        self.files.as_ref()?.iter().find_map(|p| {
            let list = List::parse(&std::fs::read_to_string(p).ok()?).ok()?;
            (list.id == id).then_some(list)
        })
    }

    /// The card is left without a verdict, its scene played to its end (a check's card played
    /// only to stage the one after it, `--after`): the next card, or the summary. A note kept on
    /// the card is dropped unwritten: in a check nobody types one.
    pub fn go_on(&mut self) -> Vec<Effect> {
        self.pending = None;
        let shown = self.phase == Phase::Showing;
        self.advance(shown)
    }

    /// A key or a pad button, through `control`: whether the run takes it, and what comes of it. A
    /// verdict, or a scene staged again, ends the pad's card mode, so the next scene's pad is the game's.
    pub fn key(&mut self, control: &mut Control, input: Input, down: bool, repeat: bool) -> (Handled, Vec<Effect>) {
        // The broken lists' card goes on any key (Skip is one), and the run carries on under it
        if !self.broken.is_empty() && !matches!(input, Input::Escape | Input::Grave | Input::LeftCtrl | Input::RightCtrl) {
            if down && !repeat {
                self.broken.clear();
            }
            return (Handled::Swallow, Vec::new());
        }
        // A verdict ends the pad's card mode, so at the summary LB opens the picker by itself
        let handled = if self.phase == Phase::Summary && input == Input::PadLb && down && !repeat {
            Handled::Cmd(Cmd::Pick, true)
        } else {
            control.key_in(input, down, repeat, self.note_open(), self.picker_open())
        };
        let effects = match handled {
            Handled::Cmd(cmd, pad) => self.command(cmd, pad),
            _ => Vec::new(),
        };
        if effects.iter().any(|e| matches!(e, Effect::Stage(_)) || matches!(e, Effect::Record(r) if r.verdict != Verdict::Note)) {
            control.card_mode = false;
        }
        (handled, effects)
    }

    /// A typed character, through `control`: whether the run takes it (into the box, or the digit
    /// of a verdict key, which is not typed)
    pub fn typed_with(&mut self, control: &mut Control, ch: char) -> bool {
        if control.eats(ch) {
            return true;
        }
        if let Phase::Picker(p) = &mut self.phase {
            p.typed(ch);
            return true;
        }
        if self.note_open() {
            self.typed(ch);
            return true;
        }
        false
    }

    /// The mouse wheel, in the picker: up moves the choice up. Whether the picker took it.
    pub fn wheel(&mut self, y: f32) -> bool {
        match &mut self.phase {
            Phase::Picker(p) => {
                p.step(if y > 0.0 { -1 } else { 1 });
                true
            }
            _ => false,
        }
    }

    pub fn command(&mut self, cmd: Cmd, pad: bool) -> Vec<Effect> {
        let phase = std::mem::replace(&mut self.phase, Phase::Over);
        match phase {
            Phase::Showing => self.showing(cmd),
            Phase::Note(note) => self.noting(note, cmd, pad),
            Phase::Picker(picker) => self.picking(picker, cmd),
            // A scene that will not set up can be left: skipped, or reported as stuck
            Phase::SettingUp => self.setting_up(cmd),
            // The summary's cards can be looked through, to play one again
            Phase::Summary if cmd == Cmd::Pick => {
                self.open_picker(Phase::Summary);
                Vec::new()
            }
            other => {
                self.phase = other;
                Vec::new()
            }
        }
    }

    /// The picker opens over `from`, on the level of the card shown
    fn open_picker(&mut self, from: Phase) {
        let level = self.shown().map(|(_, t)| t.level.clone()).unwrap_or_default();
        self.picked_from = Some(from);
        self.phase = Phase::Picker(Picker::new(self.picks.clone(), &level));
    }

    fn picking(&mut self, mut picker: Picker, cmd: Cmd) -> Vec<Effect> {
        match cmd {
            Cmd::Pick => {
                self.phase = self.picked_from.take().unwrap_or(Phase::Showing);
                return Vec::new();
            }
            Cmd::PickMove(n) => picker.step(n),
            Cmd::PickFilter(n) => picker.cycle(n),
            Cmd::PickErase => picker.erase(),
            Cmd::PickGo => {
                if let Some(entry) = picker.chosen().cloned() {
                    return self.jump(&entry);
                }
            }
            _ => {}
        }
        self.phase = Phase::Picker(picker);
        Vec::new()
    }

    /// Plays `e` now: a card in the queue after this one moves up to this place, one before it is
    /// played again from where it stands, and one that is not queued (an auto-passed card, one the
    /// session left out) is put here. A note kept on the card is written first. The scene is staged.
    pub fn jump(&mut self, e: &Entry) -> Vec<Effect> {
        if self.lists.iter().find(|l| l.id == e.list).and_then(|l| l.test(&e.test)).is_none() {
            return Vec::new();
        }
        let out = self.flush_pending();
        match self.queue.iter().position(|q| q == e) {
            Some(i) if i < self.at => self.at = i,
            Some(i) => {
                let card = self.queue.remove(i);
                let at = self.at.min(self.queue.len());
                self.queue.insert(at, card);
            }
            None => {
                let at = self.at.min(self.queue.len());
                self.queue.insert(at, e.clone());
            }
        }
        self.picked_from = None;
        self.phase = Phase::SettingUp;
        out.into_iter().chain([Effect::Stage(self.at)]).collect()
    }

    /// The control file's skip: a note kept on the card, or one being written, is written as a
    /// note first
    pub fn control_skip(&mut self) -> Vec<Effect> {
        if let Phase::Note(note) = &self.phase {
            self.pending = Some(note.clone());
            self.phase = Phase::Showing;
        }
        let mut out = self.flush_pending();
        out.extend(self.command(Cmd::Skip, false));
        out
    }

    /// The control file's mark, once the card asks its question: a note record with `text`, at once
    pub fn mark_note(&mut self, text: &str) -> Vec<Effect> {
        if self.phase != Phase::Showing {
            return Vec::new();
        }
        let name = self.new_mark();
        let mut out = vec![Effect::Mark(name.clone())];
        out.extend(self.record(Verdict::Note, text, Vec::new(), &name).map(Effect::Record));
        out
    }

    /// Shows a phase of the card without anyone giving keys (`--testrun-preview`): `showing`,
    /// `fail` (the tag panel, with two tags ticked), `note` (a note box with a note), `summary`, or
    /// `picker` (`picker:failed` and the like open it on that filter, `picker:all:stairs` with a search)
    pub fn preview(&mut self, phase: &str) {
        if let Some(rest) = phase.strip_prefix("picker") {
            let mut words = rest.strip_prefix(':').unwrap_or("").splitn(2, ':');
            let filter = words.next().and_then(crate::testrun_picker::Filter::parse);
            let search = words.next().unwrap_or("");
            self.open_picker(Phase::Showing);
            if let Phase::Picker(p) = &mut self.phase {
                p.filter = filter.unwrap_or(p.filter);
                search.chars().for_each(|c| p.typed(c));
            }
            return;
        }
        self.phase = match phase {
            "showing" => Phase::Showing,
            // The card with the pad on it
            "armed" => {
                self.hold_armed = true;
                Phase::Showing
            }
            "keys" => Phase::Note(NoteBox { fail: true, text: "arm goes through the door".to_string(), keys: Some((1, 2)), ..NoteBox::default() }),
            "fail" => Phase::Note(NoteBox { fail: true, tags: 1 << 1 | 1 << 5, cursor: 1, ..NoteBox::default() }),
            "note" => Phase::Note(NoteBox { text: "too dark by the door".to_string(), ..NoteBox::default() }),
            "summary" => {
                self.at = (self.at + 1).min(self.queue.len());
                Phase::Summary
            }
            _ => return,
        };
    }

    fn setting_up(&mut self, cmd: Cmd) -> Vec<Effect> {
        self.phase = Phase::SettingUp;
        let mut out = Vec::new();
        match cmd {
            Cmd::Skip => {
                out.extend(self.record(Verdict::Skip, "skipped during setup", Vec::new(), "").map(Effect::Record));
                out.extend(self.advance(false));
            }
            // A scene that will not set up is the card's fault: a fail with the setup tag, at once
            Cmd::Fail => {
                let name = self.new_mark();
                let step = if self.scene.step.is_empty() { String::new() } else { format!(", at step {}", self.scene.step) };
                out.push(Effect::Mark(name.clone()));
                out.extend(self.record(Verdict::Fail, &format!("stuck in setup{step}"), vec![TAGS[SETUP_TAG].0.to_string()], &name).map(Effect::Record));
                self.last_mark = Some(name);
                out.extend(self.advance(false));
            }
            Cmd::Redo => out.push(Effect::Stage(self.at)),
            _ => {}
        }
        out
    }

    fn showing(&mut self, cmd: Cmd) -> Vec<Effect> {
        self.phase = Phase::Showing;
        let mut out = Vec::new();
        match cmd {
            // A note kept on the card goes on the verdict
            Cmd::Pass | Cmd::Skip => {
                let note = self.pending.take();
                out.extend(self.verdict(if cmd == Cmd::Pass { Verdict::Pass } else { Verdict::Skip }, note.as_ref()));
                out.extend(self.advance(true));
            }
            // The tag panel, or the note box; a note kept on the card opens in it, with its mark
            Cmd::Fail | Cmd::Note => {
                let note = match self.pending.take() {
                    Some(note) => note,
                    None => {
                        let name = self.new_mark();
                        out.push(Effect::Mark(name.clone()));
                        self.last_mark = Some(name);
                        NoteBox::default()
                    }
                };
                self.phase = Phase::Note(NoteBox { fail: cmd == Cmd::Fail, keys: None, ..note });
            }
            Cmd::Pick => self.open_picker(Phase::Showing),
            Cmd::Redo => {
                out.extend(self.flush_pending());
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            Cmd::Back if self.at > 0 => {
                out.extend(self.flush_pending());
                self.at -= 1;
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            _ => {}
        }
        out
    }

    /// The verdict, with what the box holds, and the next card
    fn close(&mut self, verdict: Verdict, note: &NoteBox) -> Vec<Effect> {
        let mut out: Vec<Effect> = self.verdict(verdict, Some(note)).into_iter().collect();
        out.extend(self.advance(true));
        out
    }

    /// The note box closes with no verdict: kept on the card, unless there is nothing in it
    fn keep(&mut self, note: NoteBox) {
        self.pending = (!note.is_empty()).then_some(NoteBox { keys: None, fail: false, ..note });
        self.phase = Phase::Showing;
    }

    fn noting(&mut self, mut note: NoteBox, cmd: Cmd, pad: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        match cmd {
            // The pad's A: a key of the on-screen keyboard while it is open. Its SAVE goes back to
            // the tags (it gives no verdict), and from a note box keeps the note on the card.
            Cmd::NoteSave { pad: true } if note.keys.is_some() => match note.press_key() {
                Some(KeyPress::Save) if !note.fail => self.keep(note),
                Some(KeyPress::Save) => {
                    note.keys = None;
                    self.phase = Phase::Note(note);
                }
                _ => self.phase = Phase::Note(note),
            },
            // The pad's A ticks the tag under the cursor
            Cmd::NoteSave { pad: true } => {
                note.toggle(note.cursor);
                self.phase = Phase::Note(note);
            }
            // Enter: the panel records its fail; a note box is kept on the card
            Cmd::NoteSave { pad: false } if note.fail => out.extend(self.close(Verdict::Fail, &note)),
            Cmd::NoteSave { pad: false } => self.keep(note),
            // The pad's B closes the on-screen keyboard first
            Cmd::Fail if pad && note.keys.is_some() => {
                note.keys = None;
                self.phase = Phase::Note(note);
            }
            // A verdict key: the verdict, with the note and the tags, in one record
            Cmd::Pass => out.extend(self.close(Verdict::Pass, &note)),
            Cmd::Fail => out.extend(self.close(Verdict::Fail, &note)),
            Cmd::Skip => out.extend(self.close(Verdict::Skip, &note)),
            // Escape, or the pad's Menu: the panel's fail with nothing; a note box is dropped
            Cmd::NoteCancel if note.fail => out.extend(self.close(Verdict::Fail, &NoteBox::default())),
            Cmd::NoteCancel => self.phase = Phase::Showing,
            // From the panel the fail is recorded and the scene played again; from a note box the
            // note is written down first
            Cmd::Redo => {
                if note.fail {
                    out.extend(self.verdict(Verdict::Fail, Some(&note)));
                } else {
                    self.pending = Some(note);
                    out.extend(self.flush_pending());
                }
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            // The pad's X deletes on the on-screen keyboard only: it ticks nothing
            Cmd::NoteErase if pad && note.keys.is_none() => self.phase = Phase::Note(note),
            Cmd::NoteErase => {
                note.erase();
                self.phase = Phase::Note(note);
            }
            Cmd::ToggleTag(i) => {
                note.toggle(i);
                self.phase = Phase::Note(note);
            }
            Cmd::Move(dx, dy) if note.keys.is_some() => {
                note.move_keys(dx, dy);
                self.phase = Phase::Note(note);
            }
            // Up and left step back through the tags, down and right on
            Cmd::Move(dx, dy) => {
                note.step(dx + dy);
                self.phase = Phase::Note(note);
            }
            Cmd::Keys => {
                note.toggle_keys();
                self.phase = Phase::Note(note);
            }
            _ => self.phase = Phase::Note(note),
        }
        out
    }

    /// A typed character goes into the box, when it is open. A digit 1 to 9 ticks its tag in the
    /// panel, and in a note box until something is typed.
    pub fn typed(&mut self, ch: char) {
        if let Phase::Note(note) = &mut self.phase {
            match ch.to_digit(10) {
                Some(d @ 1..=9) if note.fail || note.text.is_empty() => note.toggle(d as usize - 1),
                _ => note.typed(ch),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The picker's cards

/// Every card of every list that a tester plays (a shell card is played hidden), for the picker.
/// `records` gives a list's results, `fresh` the pack's word for a card and `auto` the cards that
/// passed by themselves. A card is failed when its last verdict at its rev is a fail, changed
/// when the pack says so or, with no word, when it has no verdict at its rev and a pass at an
/// earlier one, and auto when it is in `auto` or its last verdict was given by the auto-check.
pub fn pick_items(lists: &[List], records: &dyn Fn(&str) -> Vec<Record>, fresh: &[(Entry, String)], auto: &[Entry]) -> Vec<PickItem> {
    let mut out = Vec::new();
    for l in lists {
        let r = records(&l.id);
        for t in l.tests.iter().filter(|t| t.shell.is_none()) {
            let entry = Entry { list: l.id.clone(), test: t.id.clone() };
            let word = fresh.iter().find(|(f, _)| *f == entry).map(|(_, w)| w.as_str());
            let last = last_verdict(t, &r);
            let changed = match word {
                Some(w) => matches!(w, "changed" | "recheck"),
                None => last.is_none() && r.iter().any(|x| x.test == t.id && x.rev < t.rev && x.verdict == Verdict::Pass),
            };
            let by_auto = r.iter().rev().find(|x| x.test == t.id && x.rev == t.rev && x.verdict != Verdict::Note).is_some_and(|x| x.by.as_deref() == Some("auto"));
            let title = testrun_keys::resolve(&t.title, &|c| testrun_keys::label(&testrun_keys::default_inputs(c), None));
            out.push(PickItem { auto: by_auto || auto.contains(&entry), failed: last == Some(Verdict::Fail), changed, level: t.level.clone(), title, entry });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The card

/// How long the card says a mark was made, or failed
pub const MARK_SECONDS: f32 = 3.0;

/// What the card says of the mark just made: for `MARK_SECONDS`, then it goes
#[derive(Clone, Debug)]
pub struct MarkSay {
    pub text: String,
    pub ok: bool,
    at: std::time::Instant,
}

impl MarkSay {
    /// A mark made, named as the results keep it (`0145-list-test`): the line gives its number
    pub fn made(name: &str, now: std::time::Instant) -> MarkSay {
        let number = name.split('-').next().unwrap_or(name);
        MarkSay { text: format!("Marked {number}"), ok: true, at: now }
    }

    pub fn failed(reason: &str, now: std::time::Instant) -> MarkSay {
        MarkSay { text: format!("Mark failed: {reason}"), ok: false, at: now }
    }

    pub fn expired(&self, now: std::time::Instant) -> bool {
        now.saturating_duration_since(self.at).as_secs_f32() >= MARK_SECONDS
    }

    /// The line the card shows, in the card's own tones: a good one, or a warning
    pub fn line(&self) -> CardLine {
        CardLine::new(self.text.clone(), if self.ok { Tone::Good } else { Tone::Warn })
    }
}

/// The card for lists that could not be played: which, and the first thing wrong, in plain words
pub fn broken_card(broken: &[Broken], pad: Option<PadLabels>) -> Card {
    let mut lines = vec![CardLine::new(if broken.len() == 1 { "A test list is broken" } else { "Some test lists are broken" }, Tone::Warn)];
    if let Some(first) = broken.first() {
        lines.push(CardLine::new(format!("List {}: {}", first.list, first.error), Tone::Plain));
    }
    if broken.len() > 1 {
        lines.push(CardLine::new(format!("and {} more", broken.len() - 1), Tone::Status));
    }
    lines.push(CardLine::new("It is left out; the rest are played", Tone::Plain));
    lines.push(CardLine::new("", Tone::Divider));
    lines.push(CardLine::new("Skip, or any key, goes on", Tone::Hint));
    Card { lines, corner: Corner::default(), pad, armed: false }
}

/// How wide a row of the on-screen keyboard may be, in characters. The card itself wraps its
/// lines by their measured width (testrun_card.rs).
pub const CARD_COLS: usize = 38;

/// What a card line is, which says how the card draws it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The line under the title: the feature, where the card is in its list, the level
    Head,
    Title,
    /// A line the tester checks, with a bullet
    Check,
    /// A plain line of text (the summary's)
    Plain,
    /// The row of controls, and the quieter row under it
    Control,
    Hint,
    /// What is under way: the setup, a note kept
    Status,
    /// Setup over its script, a slow scene, a list error
    Warn,
    /// A game check that holds, one that does not, and one not settled yet
    Good,
    Bad,
    Pending,
    /// The header over the game checks
    Section,
    /// A tag of the tag panel: whether it is ticked, and whether the pad's cursor is on it
    Tag { ticked: bool, cursor: bool },
    /// The note being written (empty: the field shows what it is for)
    Field,
    /// A row of the on-screen keyboard, and the key the cursor is on
    Keys { cursor: Option<usize> },
    /// A card in the picker, and whether it is the chosen one
    Pick { chosen: bool },
    /// A rule between the card's parts
    Divider,
    /// At a line's right: the freshness badges, the judge's badge, and counts (plain, picked out,
    /// and a failure's)
    New,
    Changed,
    Recheck,
    Judge,
    Count,
    CountHi,
    CountBad,
}

/// A piece of a card line
#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String),
    /// A key, by its name as the card shows it (`NumPad 7`, `Del`): drawn as a key cap
    Key(String),
    /// A pad's button: drawn as its picture in the pad's own printing, with its name after it where
    /// the picture alone is not enough (View, Menu, Options, Create, the d-pad's way)
    Pad(Input),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardLine {
    /// The line as plain text, keys and buttons by their names
    pub text: String,
    pub tone: Tone,
    /// The line in pieces when it has keys or buttons in it; empty when `text` is all of it
    pub spans: Vec<Span>,
    /// What stands at the line's right end: badges and counts
    pub right: Vec<(String, Tone)>,
}

impl CardLine {
    pub fn new(text: impl Into<String>, tone: Tone) -> CardLine {
        CardLine { text: text.into(), tone, spans: Vec::new(), right: Vec::new() }
    }

    /// A line of keys and words; `pad` names the pad's buttons in its text
    pub fn of(spans: Vec<Span>, tone: Tone, pad: Option<PadLabels>) -> CardLine {
        let text = spans.iter().map(|s| match s {
            Span::Text(t) | Span::Key(t) => t.clone(),
            Span::Pad(i) => testrun_keys::pad_name(*i, pad.unwrap_or(PadLabels::Xbox)),
        }).collect();
        CardLine { text, tone, spans, right: Vec::new() }
    }

    pub fn at_right(mut self, text: impl Into<String>, tone: Tone) -> CardLine {
        self.right.push((text.into(), tone));
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub lines: Vec<CardLine>,
    pub corner: Corner,
    /// The pad whose printing the buttons are pictured in; none for the keyboard
    pub pad: Option<PadLabels>,
    /// The pad is on the card (card mode, or a panel that takes the pad): its border says so
    pub armed: bool,
}

/// `text` broken into lines of at most `cols` characters at its spaces; a word longer than a line is cut
pub fn wrap(text: &str, cols: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    // Spaces between words are kept, and dropped at a break
    let mut gap = 0;
    for word in text.split(' ') {
        if word.is_empty() {
            gap += 1;
            continue;
        }
        let mut word = word.to_string();
        while word.chars().count() > cols {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let cut: String = word.chars().take(cols).collect();
            word = word.chars().skip(cols).collect();
            lines.push(cut);
        }
        let space = if line.is_empty() { 0 } else { gap + 1 };
        if line.chars().count() + space + word.chars().count() > cols {
            lines.push(std::mem::take(&mut line));
        } else {
            line.push_str(&" ".repeat(space));
        }
        line.push_str(&word);
        gap = 0;
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn t(text: &str) -> Span {
    Span::Text(text.to_string())
}

fn k(name: &str) -> Span {
    Span::Key(name.to_string())
}

fn p(input: Input) -> Span {
    Span::Pad(input)
}

/// A line's text with its `{key:command}` placeholders as keys or buttons: a pad's button when a
/// pad is in use and the command is on one of its buttons, else the key, by its name
fn key_spans(text: &str, key: &dyn Fn(&str) -> String, pad: Option<PadLabels>) -> Vec<Span> {
    match testrun_keys::pieces(text) {
        Ok(pieces) => pieces.iter().map(|piece| match piece {
            testrun_keys::Piece::Text(s) => Span::Text(s.clone()),
            testrun_keys::Piece::Key(c) => {
                let name = key(c);
                match pad.and_then(|pad| testrun_keys::pad_input(&name, pad)) {
                    Some(i) => Span::Pad(i),
                    None => Span::Key(testrun_keys::key_name(&name)),
                }
            }
        }).collect(),
        // A line that is wrong is shown as it is written, and the lint says what is wrong
        Err(_) => vec![Span::Text(text.to_string())],
    }
}

/// The card's badge for a freshness word
fn fresh_badge(word: &str) -> Option<(&'static str, Tone)> {
    match word {
        "new" => Some(("New", Tone::New)),
        "changed since you passed it" => Some(("Changed since your pass", Tone::Changed)),
        "re-check after a fix" => Some(("Re-check after fix", Tone::Recheck)),
        _ => None,
    }
}

impl Run {
    /// What the card says now, with the keys as the default bindings have them
    pub fn card(&self, records: &[Record]) -> Option<Card> {
        self.card_with(records, &|command| {
            let inputs = testrun_keys::default_inputs(command);
            testrun_keys::label(&inputs, None)
        })
    }

    /// What the card says now. `records` are the results the card reads: the shown card's list's
    /// for its freshness, and every queued list's for the summary (each record says its list);
    /// `key` names the key for a command, as the player has it bound.
    pub fn card_with(&self, records: &[Record], key: &dyn Fn(&str) -> String) -> Option<Card> {
        if !self.broken.is_empty() {
            return Some(broken_card(&self.broken, self.pad));
        }
        let last = self.queue.len().checked_sub(1)?;
        // The summary comes after the last card, which is the entry before `at`
        let shown = if self.phase == Phase::Summary { self.at.saturating_sub(1) } else { self.at };
        let (list, test) = self.shown()?;
        let pad = self.pad;
        let armed = self.armed || self.hold_armed || self.boxed();
        let mut lines: Vec<CardLine> = Vec::new();
        let place: Vec<usize> = self.queue.iter().enumerate().filter(|(_, e)| e.list == list.id && !self.setup.contains(e)).map(|(i, _)| i).collect();
        let number = place.iter().position(|&i| i == shown.min(last)).map_or(1, |n| n + 1);
        // Where the card is: what it is about, its place in its list, its level
        let at = |what: &str| {
            let mut s = format!("{what} \u{b7} {number} of {}", place.len());
            if !test.level.is_empty() {
                s.push_str(&format!(" \u{b7} {}", test.level));
            }
            s
        };
        // The meta line, with how fresh the card is and who judges it at its right
        let own: Vec<Record> = records.iter().filter(|r| r.list == list.id && r.test == test.id).cloned().collect();
        let word = self.queue.get(shown.min(last)).and_then(|e| self.fresh.iter().find(|(f, _)| f == e)).map(|(_, w)| w.as_str());
        let mut meta = CardLine::new(at(&list.feature), Tone::Head);
        if let Some((badge, tone)) = freshness(test, &own, word).and_then(fresh_badge) {
            meta = meta.at_right(badge, tone);
        }
        match test.judge {
            Judge::Eyes => meta = meta.at_right("Watch", Tone::Judge),
            Judge::Ears => meta = meta.at_right("Listen", Tone::Judge),
            Judge::None => {}
        }
        let title = CardLine::of(key_spans(&test.title, key, pad), Tone::Title, pad);
        let line = |spans: Vec<Span>, tone: Tone| CardLine::of(spans, tone, pad);
        let divider = || CardLine::new("", Tone::Divider);
        match &self.phase {
            Phase::SettingUp => {
                lines.extend([title, meta]);
                if self.scene.stuck {
                    lines.push(CardLine::new("Setup is over its script", Tone::Warn).at_right("Stuck?", Tone::Warn));
                } else {
                    let what = if self.scene.fast { "Setting up, fast forward" } else { "Setting up" };
                    let status = CardLine::new(what, Tone::Status);
                    lines.push(match self.scene.setup_left {
                        Some(left) => status.at_right(format!("{:.0} s left", left.ceil()), Tone::Count),
                        None => status,
                    });
                }
                lines.push(divider());
                match pad {
                    Some(_) if armed => lines.push(line(vec![p(Input::PadY), t(" Skip   "), p(Input::PadB), t(" Report stuck")], Tone::Control)),
                    Some(_) => {
                        // Only the buttons of what was used last: the keyboard's keys still work
                        lines.push(line(vec![t("Hold "), p(Input::PadView), t(": "), p(Input::PadY), t(" Skip   "), p(Input::PadB), t(" Report stuck")], Tone::Control));
                    }
                    None => lines.push(line(vec![t("Ctrl + "), k("5"), t(" Skip   "), k("8"), t(" Report stuck")], Tone::Control)),
                }
            }
            Phase::Showing => {
                lines.extend([title, meta]);
                for c in &test.check {
                    lines.push(line(key_spans(c, key, pad), Tone::Check));
                }
                // The game checks, each with where it stands
                if !self.scene.checks.is_empty() {
                    let met = self.scene.checks.iter().filter(|(_, c)| *c == Check::Pass).count();
                    let failed = self.scene.checks.iter().filter(|(_, c)| *c == Check::Fail).count();
                    let mut count = format!("{met} of {} met", self.scene.checks.len());
                    if failed > 0 {
                        count.push_str(&format!(" \u{b7} {failed} failed"));
                    }
                    lines.push(divider());
                    lines.push(CardLine::new("Game checks", Tone::Section).at_right(count, if failed > 0 { Tone::CountBad } else { Tone::Count }));
                    for (text, state) in &self.scene.checks {
                        let tone = match state {
                            Check::Pass => Tone::Good,
                            Check::Fail => Tone::Bad,
                            Check::Pending => Tone::Pending,
                        };
                        lines.push(CardLine::new(text.replace('_', " "), tone));
                    }
                }
                if let Some(slow) = &self.scene.slow {
                    lines.push(CardLine::new(slow.clone(), Tone::Warn));
                }
                // A note kept on the card, which the verdict carries
                if let Some(note) = &self.pending {
                    let head = match note.tag_ids().len() {
                        0 => "Note kept".to_string(),
                        1 => "Note kept, 1 tag".to_string(),
                        n => format!("Note kept, {n} tags"),
                    };
                    let text = if note.note().is_empty() { head } else { format!("{head}: {}", note.note()) };
                    lines.push(CardLine::new(text, Tone::Status));
                }
                lines.push(divider());
                match pad {
                    Some(_) if armed => {
                        lines.push(line(vec![p(Input::PadA), t(" Pass   "), p(Input::PadB), t(" Fail   "), p(Input::PadY), t(" Skip   "), p(Input::PadLb), t(" Cards")], Tone::Control));
                        lines.push(line(vec![p(Input::PadDUp), t(" Redo   "), p(Input::PadDLeft), t(" Back   "), p(Input::PadView), t(" + "), p(Input::PadMenu), t(" to play")], Tone::Hint));
                    }
                    Some(_) => {
                        // Only the buttons of what was used last: the keyboard's keys still work
                        lines.push(line(vec![t("Hold "), p(Input::PadView), t(": "), p(Input::PadA), t(" Pass  "), p(Input::PadB), t(" Fail  "), p(Input::PadX), t(" Note  "), p(Input::PadY), t(" Skip")], Tone::Control));
                        lines.push(line(vec![t("Hold "), p(Input::PadView), t(": "), p(Input::PadDUp), t(" Redo   "), p(Input::PadDLeft), t(" Back   "), p(Input::PadLb), t(" Cards")], Tone::Hint));
                    }
                    None => {
                        lines.push(line(vec![t("Ctrl + "), k("7"), t(" Pass  "), k("8"), t(" Fail  "), k("9"), t(" Note  "), k("5"), t(" Skip")], Tone::Control));
                        lines.push(line(vec![t("Ctrl + "), k("6"), t(" Redo   "), k("Del"), t(" Back   hold "), k("."), t(" hide   "), k("0"), t(" Cards")], Tone::Hint));
                    }
                }
            }
            Phase::Note(note) => {
                lines.push(title);
                if let Some((row, col)) = note.keys {
                    // The on-screen keyboard: a row of keys a line, the cursor's key picked out
                    lines.push(CardLine::new(at("Write the note"), Tone::Head));
                    let texts = note.keyboard_lines();
                    let rows: Vec<Vec<String>> = KEYBOARD.iter().map(|r| r.chars().map(|c| c.to_string()).collect()).chain([KEYBOARD_ACTIONS.iter().map(|a| keyboard_action(a).to_string()).collect()]).collect();
                    for (r, keys) in rows.iter().enumerate() {
                        let cursor = (r == row).then_some(col);
                        let spans = keys.iter().map(|key| Span::Key(key.clone())).collect();
                        lines.push(CardLine { text: texts[r].clone(), tone: Tone::Keys { cursor }, spans, right: Vec::new() });
                    }
                    lines.push(CardLine::new(note.text.clone(), Tone::Field));
                    lines.push(divider());
                    let pad = Some(pad.unwrap_or(PadLabels::Xbox));
                    lines.push(CardLine::of(vec![p(Input::PadDUp), t("\u{2193}\u{2190}\u{2192} Move   "), p(Input::PadA), t(" Press   "), p(Input::PadX), t(" Delete   "), p(Input::PadB), t(" Close")], Tone::Control, pad));
                    lines.push(CardLine::new(if note.fail { "Save goes back to the tags" } else { "Save keeps the note" }, Tone::Hint));
                } else {
                    // The tags, each with its key, ticked or not, the pad's cursor on one
                    let picked = note.tag_ids().len();
                    let mut head = CardLine::new(at(if note.fail { "Pick what is wrong" } else { "Tags if you want" }), Tone::Head);
                    head = if picked == 0 { head.at_right("none picked", Tone::Count) } else { head.at_right(format!("{picked} picked"), Tone::CountHi) };
                    lines.push(head);
                    for (i, (_, label)) in TAGS.iter().enumerate() {
                        let tone = Tone::Tag { ticked: note.ticked(i), cursor: pad.is_some() && i == note.cursor };
                        let mut l = line(vec![k(&(i + 1).to_string()), t(&format!(" {label}"))], tone);
                        l.text = label.to_string();
                        lines.push(l);
                    }
                    lines.push(divider());
                    lines.push(CardLine::new(note.text.clone(), Tone::Field));
                    lines.push(divider());
                    let fail = match picked {
                        0 => " Fail".to_string(),
                        1 => " Fail + 1 tag".to_string(),
                        n => format!(" Fail + {n} tags"),
                    };
                    match pad {
                        Some(_) => {
                            lines.push(line(vec![p(Input::PadDUp), t("\u{2193} Move   "), p(Input::PadA), t(" Tick   "), p(Input::PadB), t(&fail)], Tone::Control));
                            lines.push(line(vec![p(Input::PadY), t(" Note   "), p(Input::PadMenu), t(if note.fail { ": fail, no tags, no note" } else { ": drop the note" })], Tone::Hint));
                        }
                        None if note.fail => {
                            lines.push(line(vec![k("1"), t("\u{2013}"), k("9"), t(" Tick, then type a note   "), k("Enter"), t(&fail)], Tone::Control));
                            lines.push(line(vec![k("Esc"), t(": fail, no tags, no note   Ctrl + "), k("6"), t(" Redo")], Tone::Hint));
                        }
                        None => {
                            lines.push(line(vec![k("1"), t("\u{2013}"), k("9"), t(" Tick until you type   "), k("Enter"), t(" Keep it   "), k("Esc"), t(" Drop it")], Tone::Control));
                            lines.push(line(vec![t("Ctrl + "), k("7"), t(" Pass   "), k("8"), t(" Fail   "), k("5"), t(" Skip")], Tone::Hint));
                        }
                    }
                }
            }
            Phase::Picker(picker) => {
                let shown = picker.lines(PICK_ROWS);
                lines.push(CardLine::new("Pick a card", Tone::Title));
                for (i, l) in shown.into_iter().enumerate() {
                    if i == 0 {
                        // Its parts set apart with middle dots, as the meta line is; an empty search left out
                        let parts: Vec<&str> = l.text.split("   ").map(str::trim).filter(|p| !p.is_empty() && *p != "search:").collect();
                        lines.push(CardLine::new(parts.join(" \u{b7} "), Tone::Head));
                    } else {
                        // The picker's own mark for the chosen row is the card's highlight
                        let chosen = l.text.starts_with('>');
                        lines.push(CardLine::new(l.text.get(2..).unwrap_or("").to_string(), Tone::Pick { chosen }));
                    }
                }
                if lines.len() == 2 {
                    lines.push(CardLine::new("No card shows: change the filter or the search", Tone::Status));
                }
                lines.push(divider());
                match pad {
                    Some(_) => {
                        lines.push(line(vec![p(Input::PadLb), t(" "), p(Input::PadRb), t(" Filter   "), p(Input::PadA), t(" Play it   "), p(Input::PadB), t(" Close")], Tone::Control));
                        lines.push(line(vec![p(Input::PadDUp), t("\u{2193} Move   "), p(Input::PadDLeft), t("\u{2192} Ten at a time")], Tone::Hint));
                    }
                    None => {
                        lines.push(line(vec![t("Type to search   "), k("Enter"), t(" Play it   "), k("Esc"), t(" Close")], Tone::Control));
                        lines.push(line(vec![k("Tab"), t(" "), k("Shift"), t("+"), k("Tab"), t(" Filter   "), k("Backspace"), t(" Erase")], Tone::Hint));
                        lines.push(line(vec![k("Up"), t(" "), k("Down"), t(" Move   "), k("Page Up"), t(" "), k("Page Down"), t(" Ten at a time")], Tone::Hint));
                    }
                }
            }
            Phase::Error { reason, .. } => {
                lines.push(CardLine::new("List error", Tone::Warn));
                lines.push(CardLine::new(test.title.clone(), Tone::Title));
                lines.push(CardLine::new(reason.clone(), Tone::Plain));
                lines.push(divider());
                lines.push(CardLine::new("Any key goes on", Tone::Hint));
            }
            // One summary ends the session: every queued list's cards, each list counted with its
            // own records
            Phase::Summary => {
                let mut ids: Vec<&str> = Vec::new();
                for e in &self.queue {
                    if !ids.contains(&e.list.as_str()) {
                        ids.push(&e.list);
                    }
                }
                let mut c = Counts::default();
                for l in ids.iter().filter_map(|id| self.lists.iter().find(|l| l.id == *id)) {
                    let tests: Vec<&str> = self.queue.iter().filter(|e| e.list == l.id && !self.setup.contains(e)).map(|e| e.test.as_str()).collect();
                    let own: Vec<Record> = records.iter().filter(|r| r.list == l.id).cloned().collect();
                    let n = counts(l, &tests, &own);
                    (c.pass, c.fail, c.skip, c.notes, c.left) = (c.pass + n.pass, c.fail + n.fail, c.skip + n.skip, c.notes + n.notes, c.left + n.left);
                }
                lines.push(CardLine::new("Test run done", Tone::Title));
                lines.push(CardLine::new(format!("Pass {} \u{b7} Fail {} \u{b7} Skip {} \u{b7} Notes {}", c.pass, c.fail, c.skip, c.notes), Tone::Plain));
                if c.left > 0 {
                    lines.push(CardLine::new(format!("{} not answered", c.left), Tone::Warn));
                }
                if !self.auto.is_empty() {
                    lines.push(CardLine::new(format!("Auto-passed {}: open the picker's Auto filter to play one", self.auto.len()), Tone::Status));
                }
                if self.held > 0 {
                    lines.push(CardLine::new(format!("Held {} for the coordinator", self.held), Tone::Status));
                    if self.failed > 0 {
                        lines.push(CardLine::new(format!("{} of them: {FAILED_WAITING}", self.failed), Tone::Status));
                    }
                }
                match ids.as_slice() {
                    [one] => lines.push(CardLine::new(format!("Results: {one}.jsonl"), Tone::Plain)),
                    more => lines.push(CardLine::new(format!("Results: {} files in results/", more.len()), Tone::Plain)),
                }
                lines.push(divider());
                lines.push(CardLine::new(if self.at < self.queue.len() { "Enter goes on" } else { "Enter: close the game and end the session" }, Tone::Hint));
            }
            Phase::Over => return None,
        }
        Some(Card { lines, corner: test.card, pad, armed })
    }
}

/// How the on-screen keyboard's action keys are named on the card
fn keyboard_action(action: &str) -> &str {
    match action {
        "SPACE" => "Space",
        "DEL" => "Delete",
        "SAVE" => "Save",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"
# a list
id = "ai-teammates"
feature = "AI teammates"

[[test]]
id = "follow"
rev = 1
title = "Team follows you"
check = ["They come along in single file", "Nobody gets stuck"]   # two lines
level = "rm05"
steps = ["terrorists none", "pos 25000,32700,30000 90", "wait 1", "walk 6 W"]

[[test]]
id = "stairs"
rev = 2
title = "Stairs"
check = [
  "Up the stairs and down again",
]
level = "rm05"
difficulty = "hard"
team = 2
free_play = true
keep_level = true
card = "top-left"
"#;

    fn list() -> List {
        List::parse(LIST).unwrap()
    }

    #[test]
    fn a_list_is_read_with_its_defaults() {
        let l = list();
        assert_eq!((l.id.as_str(), l.feature.as_str(), l.tests.len()), ("ai-teammates", "AI teammates", 2));
        let t = &l.tests[0];
        assert_eq!((t.rev, t.team, t.difficulty, t.card, t.free_play, t.keep_level), (1, 0, Difficulty::Medium, Corner::TopRight, false, false));
        assert_eq!(t.steps, [Step::Terrorists { keep: false }, Step::Pos { at: [25000.0, 32700.0, 30000.0], yaw: 90.0 }, Step::Wait(1.0), Step::Walk { secs: 6.0, keys: "W".to_string() }]);
        let t = &l.tests[1];
        assert_eq!((t.rev, t.team, t.difficulty, t.card, t.free_play, t.keep_level), (2, 2, Difficulty::Hard, Corner::TopLeft, true, true));
        assert_eq!(t.check, ["Up the stairs and down again"]);
    }

    #[test]
    fn a_list_that_is_wrong_says_where() {
        let bad = |text: &str| List::parse(text).unwrap_err();
        assert!(bad("id = \"a\"\nfeature = \"b\"\nnonsense").contains("line 3"));
        assert!(bad("id = \"a\"\nfeature = \"b\"\nid = \"c\"").contains("given twice"));
        assert!(bad("feature = \"b\"").contains("no id"));
        assert!(bad("id = \"a\"\nfeature = \"b\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"x\"\ncheck = [\"y\"]\nlevel = \"l\"\nsteps = [\"jump\"]").contains("jump is not a step"));
        assert!(bad("id = \"a\"\nfeature = \"b\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"x\"\ncheck = [\"y\"]\nlevel = \"l\"\ncolour = \"red\"").contains("no colour"));
        assert!(bad("id = \"a\"\nfeature = \"b\"\n[other]").contains("[[test]]"));
        assert!(bad("id = \"a\nfeature = 1").contains("not closed"));
    }

    #[test]
    fn a_comment_or_a_bracket_in_a_string_is_text() {
        let l = List::parse("id = \"a\"\nfeature = \"b # c\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"x\"\ncheck = [\"y [z]\", \"q\\\"r\"]\nlevel = \"l\"\nsteps = [\"wait 1\"]").unwrap();
        assert_eq!(l.feature, "b # c");
        assert_eq!(l.tests[0].check, ["y [z]", "q\"r"]);
    }

    #[test]
    fn the_steps_that_read_where_the_player_faces_wait_for_a_pos_or_a_look_to_settle() {
        // A key (a room order on the NumPad, a shot) aims where the player's operative faces, which
        // the game takes up at its next tick: pressed in the same frame as a `look`, it aims the old way
        for s in ["order go", "team 2", "member 1 1,2,3", "key KP1 down", "key KP1 up", "key MOUSE1 down"] {
            assert!(Step::parse(s).unwrap().reads_the_view(), "{s}");
        }
        for s in ["wait 1", "look 1,2,3", "pos 1,2,3 0", "god on", "console arm mp5", "walk 2 W", "terrorists none"] {
            assert!(!Step::parse(s).unwrap().reads_the_view(), "{s}");
        }
    }

    #[test]
    fn every_step_is_read() {
        let ok = |s: &str| Step::parse(s).unwrap();
        assert_eq!(ok("wait 2.5"), Step::Wait(2.5));
        assert_eq!(ok("team 3"), Step::Team(3));
        assert_eq!(ok("terrorists keep"), Step::Terrorists { keep: true });
        assert_eq!(ok("last-terrorist 1,2,3 90"), Step::LastTerrorist { at: [1.0, 2.0, 3.0], yaw: 90.0 });
        assert!(Step::parse("last-terrorist 1,2,3").is_err());
        assert_eq!(ok("only-grenadier"), Step::OnlyGrenadier);
        assert!(Step::parse("only-grenadier 1").is_err());
        assert_eq!(ok("terrorist 1,2,3 90 aware"), Step::Terrorist { at: [1.0, 2.0, 3.0], yaw: 90.0, aware: true, investigate: false });
        assert_eq!(ok("terrorist 1,2,3 90 idle investigate"), Step::Terrorist { at: [1.0, 2.0, 3.0], yaw: 90.0, aware: false, investigate: true });
        assert_eq!(ok("terrorist 1,2,3 90"), Step::Terrorist { at: [1.0, 2.0, 3.0], yaw: 90.0, aware: false, investigate: false });
        assert_eq!(ok("hostage 1,2,-3"), Step::Hostage([1.0, 2.0, -3.0]));
        assert_eq!(ok("member 2 1,2,3"), Step::Member { n: 2, at: [1.0, 2.0, 3.0] });
        assert_eq!(ok("down 3"), Step::Down(3));
        assert_eq!(ok("down me"), Step::DownMe);
        assert_eq!(ok("down other 1 2"), Step::DownOther { team: 1, n: 2 });
        assert_eq!(ok("order go"), Step::Order(Command::Go));
        assert_eq!(ok("look 5,6,7"), Step::Look([5.0, 6.0, 7.0]));
        assert_eq!(ok("key LEFTCTRL down"), Step::Key { input: Input::LeftCtrl, down: true });
        assert_eq!(ok("walk 3 wa"), Step::Walk { secs: 3.0, keys: "WA".to_string() });
        assert_eq!(ok("console bind K use"), Step::Console("bind K use".to_string()));
        assert_eq!(ok("god off"), Step::God(false));
        for bad in ["member 0 1,2,3", "member x 1,2,3", "member 1", "down 0", "down", "down you", "", "wait", "wait 0", "wait x", "pos 1,2 3", "team x", "order dance", "key NOSUCH down", "key W sideways", "walk 3 X", "walk 0 W", "console", "god maybe", "terrorist 1,2,3 4 angry"] {
            assert!(Step::parse(bad).is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn a_card_without_team_has_none() {
        let l = list();
        assert_eq!(l.tests[0].team, 0, "no team key: nobody but the player");
        assert_eq!(l.tests[1].team, 2, "a team key is kept");
    }

    #[test]
    fn team_steps_without_a_team_ask_for_one() {
        let known = |l: &str| l == "rm05";
        let mut l = list();
        l.tests[0].steps = vec![Step::Wait(1.0), Step::Team(2)];
        let found = lint(&l, &known).join("\n");
        assert!(found.contains("say team = N"), "{found}");
        l.tests[0].steps = vec![Step::Wait(1.0)];
        for e in ["team_inside", "stack_both_sides", "no_team_hurt", "team_action 1 stacked"] {
            l.tests[0].expect = vec![Expect::parse(e).unwrap()];
            let found = lint(&l, &known).join("\n");
            assert!(found.contains("it needs a team, and team is 0"), "{e}: {found}");
        }
    }

    #[test]
    fn lint_finds_what_is_wrong() {
        let known = |l: &str| l == "rm05";
        // stairs keeps the level after a card of another team and difficulty: nothing can carry
        assert_eq!(lint(&list(), &known), ["ai-teammates.stairs: keep_level after a card of another setup (follow) carries nothing: drop it, or give it that card's setup"]);
        let mut l = list();
        (l.tests[1].team, l.tests[1].difficulty, l.tests[1].steps) = (0, Difficulty::Medium, l.tests[0].steps.clone());
        assert_eq!(lint(&l, &known), Vec::<String>::new());
        let mut l = list();
        l.tests[0].check = vec!["x".repeat(61)];
        l.tests[1].id = "follow".to_string();
        l.tests[1].level = "nowhere".to_string();
        let found = lint(&l, &known).join("\n");
        assert!(found.contains("check line is 1 to 60"), "{found}");
        assert!(found.contains("the id is used twice"), "{found}");
        assert!(found.contains("level nowhere is not in the data"), "{found}");
        let mut l = list();
        l.tests[0].check = vec![];
        l.tests[0].title = "Caf\u{3a9}".to_string();
        l.tests[0].steps = vec![Step::Wait(1.0)];
        l.tests[1].team = 0;
        l.tests[1].steps = vec![Step::Order(Command::Go)];
        l.tests[1].check = vec!["a \"quote\"".to_string(), "b".to_string(), "c".to_string(), "d".to_string()];
        let found = lint(&l, &known).join("\n");
        assert!(found.contains("check has 1 to 3 lines"), "{found}");
        assert!(found.contains("title is 1 to 50"), "{found}");
        assert!(found.contains("nothing stages the scene"), "{found}");
        assert!(found.contains("say team = N"), "{found}");
    }

    #[test]
    fn a_key_left_down_is_found() {
        let mut l = list();
        l.tests[0].steps = vec![Step::Key { input: Input::W, down: true }, Step::Key { input: Input::A, down: true }, Step::Key { input: Input::A, down: false }];
        let found = lint(&l, &|_| true).join("\n");
        assert!(found.contains("key W goes down and never up") && !found.contains("key A"), "{found}");
    }

    #[test]
    fn drawable_text_is_what_the_font_has() {
        assert!(drawable("They come along, in single file (3/4)!"));
        // What the last fallback lacks is not for a list's text: an accent, the middle dot, an arrow,
        // a quote, Greek
        for bad in ["caf\u{e9}", "a \u{b7} b", "\u{2191} Redo", "a \"b\"", "a*b", "\u{2026}", "\u{3a9}", "\u{1f600}"] {
            assert!(!drawable(bad), "{bad}");
        }
    }

    fn rec(test: &str, rev: u32, verdict: Verdict) -> Record {
        Record { list: "ai-teammates".to_string(), test: test.to_string(), rev, verdict, note: String::new(), mark: String::new(), build: "b".to_string(), time: "20261206-010203".to_string(), seed: None, checks: String::new(), perf: String::new(), tags: Vec::new(), by: None }
    }

    #[test]
    fn a_test_is_done_when_its_last_verdict_at_its_rev_is_a_pass() {
        let l = list();
        let pend = |r: &[Record]| pending(&l, r).iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        assert_eq!(pend(&[]), ["follow", "stairs"]);
        let mut r = vec![rec("follow", 1, Verdict::Pass)];
        assert_eq!(pend(&r), ["stairs"]);
        // A note alone changes nothing
        r.push(rec("follow", 1, Verdict::Note));
        assert_eq!(pend(&r), ["stairs"]);
        // A later fail, or skip, undoes the pass
        r.push(rec("follow", 1, Verdict::Fail));
        assert_eq!(pend(&r), ["follow", "stairs"]);
        r.push(rec("follow", 1, Verdict::Pass));
        r.push(rec("follow", 1, Verdict::Skip));
        assert_eq!(pend(&r), ["follow", "stairs"]);
        // A pass at another rev does not count, and raising the rev plays it again
        let r = vec![rec("follow", 1, Verdict::Pass), rec("stairs", 1, Verdict::Pass)];
        assert_eq!(pend(&r), ["stairs"]);
    }

    #[test]
    fn a_record_goes_to_a_line_and_back() {
        let r = Record { note: "it said \"no\"\nand\ttwice \\ \u{1}".to_string(), mark: "0001-x-y".to_string(), ..rec("follow", 3, Verdict::Fail) };
        let line = r.to_line();
        assert!(!line.contains('\n'));
        assert_eq!(Record::from_line(&line), Some(r));
        assert_eq!(Record::from_line("not json"), None);
        assert_eq!(Record::from_line("{\"list\":\"a\"}"), None);
    }

    #[test]
    fn the_results_file_keeps_every_line_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = results_file(dir.path(), "ai-teammates");
        assert!(read_records(&path).is_empty());
        append_record(&path, &rec("follow", 1, Verdict::Pass)).unwrap();
        append_record(&path, &rec("stairs", 2, Verdict::Fail)).unwrap();
        let back = read_records(&path);
        assert_eq!(back.iter().map(|r| (r.test.as_str(), r.verdict)).collect::<Vec<_>>(), [("follow", Verdict::Pass), ("stairs", Verdict::Fail)]);
        assert!(path.ends_with("test-runs/results/ai-teammates.jsonl"));
    }

    #[test]
    fn the_time_is_utc() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        assert_eq!(utc_stamp(1_796_583_365), "20261206-185605");
        assert_eq!(utc_stamp(951_782_399), "20000228-235959");
        assert_eq!(utc_stamp(951_782_400), "20000229-000000");
    }

    #[test]
    fn the_data_folder_follows_the_xdg_rules() {
        let with = |vars: &'static [(&'static str, &'static str)]| data_dir_for(move |n| vars.iter().find(|(k, _)| *k == n).map(|(_, v)| std::ffi::OsString::from(v)));
        assert_eq!(with(&[("XDG_DATA_HOME", "/x/data"), ("HOME", "/h")]), Some(PathBuf::from("/x/data/rogue-reborn")));
        assert_eq!(with(&[("HOME", "/h")]), Some(PathBuf::from("/h/.local/share/rogue-reborn")));
        assert_eq!(with(&[("XDG_DATA_HOME", "relative"), ("HOME", "/h")]), Some(PathBuf::from("/h/.local/share/rogue-reborn")));
        assert_eq!(with(&[]), None);
    }

    #[test]
    fn the_queue_is_the_pending_tests_of_every_list_and_goes_through_a_word() {
        let l = list();
        let lists = vec![l];
        let q = queue(&lists, &|_| vec![rec("follow", 1, Verdict::Pass)]);
        assert_eq!(q, [Entry { list: "ai-teammates".to_string(), test: "stairs".to_string() }]);
        let word = queue_word(&q, 0);
        assert_eq!(word, "ai-teammates/stairs@0");
        assert_eq!(parse_queue_word(&word), Some((q, 0)));
        assert_eq!(parse_queue_word("nothing"), None);
        assert_eq!(parse_queue_word("a@x"), None);
    }

    #[test]
    fn the_note_box_takes_text_and_tags() {
        let mut n = NoteBox::default();
        assert!(n.is_empty());
        "stuck at \u{7}door".chars().for_each(|c| n.typed(c));
        assert_eq!(n.text, "stuck at door");
        n.erase();
        assert_eq!(n.text, "stuck at doo");
        n.toggle(5);
        n.toggle(1);
        assert_eq!(n.tag_ids(), ["teammates", "placement"], "in the tags' order, not the order ticked");
        n.toggle(1);
        assert_eq!(n.tag_ids(), ["placement"]);
        n.toggle(TAGS.len());
        assert_eq!(n.tag_ids(), ["placement"], "no tag past the last");
        // The cursor goes round
        n.step(-1);
        assert_eq!(n.cursor, TAGS.len() - 1);
        n.step(2);
        assert_eq!(n.cursor, 1);
    }

    #[test]
    fn the_tags_are_nine_in_the_cards_order() {
        assert_eq!(TAGS.map(|(id, _)| id), ["setup", "teammates", "missing-asset", "not-original", "wrong-effect", "placement", "readability", "polish", "idea"]);
        assert_eq!(TAGS[1].1, "Teammates in the way");
        // The card's font draws each (how wide each row is, the card measures: testrun_card.rs)
        assert!(TAGS.iter().all(|(_, l)| drawable(l)));
    }

    #[test]
    fn the_on_screen_keyboard_types_with_a_cursor() {
        let mut n = NoteBox::default();
        assert!(n.press_key().is_none() && n.keyboard_lines().is_empty());
        n.toggle_keys();
        assert_eq!(n.keys, Some((0, 0)));
        assert_eq!(n.keyboard_lines()[0], "[A] B  C  D  E  F  G  H  I  J ");
        assert_eq!(n.press_key(), Some(KeyPress::Typed));
        n.move_keys(1, 0);
        n.move_keys(0, 1);
        assert_eq!(n.press_key(), Some(KeyPress::Typed));
        assert_eq!(n.text, "AL");
        // The cursor goes round the edges
        n.move_keys(-2, 0);
        assert_eq!(n.keys, Some((1, 9)));
        n.keys = Some((0, 0));
        n.move_keys(0, -1);
        assert_eq!(n.keys, Some((4, 0)), "up from the top is the action row");
        assert_eq!(n.press_key(), Some(KeyPress::Typed));
        assert_eq!(n.text, "AL ");
        n.move_keys(1, 0);
        assert_eq!(n.press_key(), Some(KeyPress::Erased));
        assert_eq!(n.text, "AL");
        // Down from the action row's last key comes to a key that exists
        n.keys = Some((4, 2));
        n.move_keys(0, 1);
        assert_eq!(n.keys, Some((0, 2)));
        n.keys = Some((3, 9));
        n.move_keys(0, 1);
        assert_eq!(n.keys, Some((4, 2)), "the action row has three keys");
        assert_eq!(n.press_key(), Some(KeyPress::Save));
        let lines = NoteBox { keys: Some((4, 2)), ..NoteBox::default() }.keyboard_lines();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], " SPACE  DEL [SAVE]");
        assert!(lines.iter().all(|l| l.chars().count() <= CARD_COLS && drawable(&l.replace(['[', ']'], ""))), "{lines:?}");
    }

    #[test]
    fn the_pad_types_a_note_on_the_keyboard_in_the_tag_panel() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, true);
        // Y opens the keyboard; A presses A; RIGHT, DOWN then A presses L
        run.command(Cmd::Keys, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.keys.is_some()));
        run.command(Cmd::NoteSave { pad: true }, true);
        run.command(Cmd::Move(1, 0), true);
        run.command(Cmd::Move(0, 1), true);
        run.command(Cmd::NoteSave { pad: true }, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.text == "AL" && n.tags == 0), "{:?}", run.phase);
        // The card shows the keyboard with its cursor
        let card = run.card(&[]).unwrap();
        assert!(card.lines.iter().any(|l| l.text.contains("[L]")), "{card:?}");
        // X erases on the keyboard
        run.command(Cmd::NoteErase, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.text == "A"));
        // Its SAVE goes back to the tags and records nothing: up, up to the action row, right to SAVE
        run.command(Cmd::Move(0, -1), true);
        run.command(Cmd::Move(0, -1), true);
        run.command(Cmd::Move(1, 0), true);
        let e = run.command(Cmd::NoteSave { pad: true }, true);
        assert!(e.is_empty(), "{e:?}");
        assert!(matches!(&run.phase, Phase::Note(n) if n.fail && n.keys.is_none() && n.text == "A"), "{:?}", run.phase);
        // B with the keyboard open closes it; with it closed, B records the fail with the note
        run.command(Cmd::Keys, true);
        assert!(run.command(Cmd::Fail, true).is_empty());
        assert!(matches!(&run.phase, Phase::Note(n) if n.keys.is_none()));
        let r = full(&run.command(Cmd::Fail, true));
        assert_eq!((r.len(), r[0].verdict, r[0].note.as_str()), (1, Verdict::Fail, "A"));
    }

    #[test]
    fn the_verdict_keys_are_the_runs_and_the_rest_the_games() {
        let mut c = Control::default();
        // Without Right Ctrl the NumPad is the game's
        for key in [Input::Kp7, Input::Kp8, Input::Kp9, Input::Kp5, Input::Kp6, Input::Delete, Input::KpPeriod] {
            assert_eq!(c.key(key, true, false, false), Handled::Pass, "{key:?}");
        }
        assert_eq!(c.key(Input::RightCtrl, true, false, false), Handled::Pass);
        assert_eq!(c.key(Input::Kp7, true, false, false), Handled::Cmd(Cmd::Pass, false));
        assert_eq!(c.key(Input::Kp7, false, false, false), Handled::Swallow);
        assert_eq!(c.key(Input::Kp7, true, true, false), Handled::Swallow);
        assert_eq!(c.key(Input::Kp8, true, false, false), Handled::Cmd(Cmd::Fail, false));
        assert_eq!(c.key(Input::Kp9, true, false, false), Handled::Cmd(Cmd::Note, false));
        assert_eq!(c.key(Input::Kp5, true, false, false), Handled::Cmd(Cmd::Skip, false));
        assert_eq!(c.key(Input::Kp6, true, false, false), Handled::Cmd(Cmd::Redo, false));
        assert_eq!(c.key(Input::Delete, true, false, false), Handled::Cmd(Cmd::Back, false));
        assert_eq!(c.key(Input::KpPeriod, true, false, false), Handled::Hide(true));
        assert_eq!(c.key(Input::KpPeriod, false, false, false), Handled::Hide(false));
        // Letting go of it, or losing focus, gives the NumPad back
        c.key(Input::RightCtrl, false, false, false);
        assert_eq!(c.key(Input::Kp7, true, false, false), Handled::Pass);
        c.key(Input::RightCtrl, true, false, false);
        c.let_go();
        assert_eq!(c.key(Input::Kp8, true, false, false), Handled::Pass);
        c.key(Input::RightCtrl, true, false, false);
        for game in [Input::W, Input::Mouse1, Input::Space, Input::Num1, Input::Escape, Input::PadA, Input::PadDUp] {
            assert_eq!(c.key(game, true, false, false), Handled::Pass, "{game:?}");
        }
    }

    #[test]
    fn either_ctrl_with_either_row_of_digits_gives_the_verdicts() {
        let mut c = Control::default();
        // Without Ctrl the digits are the game's
        for key in [Input::Num7, Input::Num8, Input::Num5, Input::Num0, Input::Period] {
            assert_eq!(c.key(key, true, false, false), Handled::Pass, "{key:?}");
        }
        assert_eq!(c.key(Input::LeftCtrl, true, false, false), Handled::Pass, "Ctrl itself stays the game's");
        for (key, cmd) in [(Input::Num7, Cmd::Pass), (Input::Num8, Cmd::Fail), (Input::Num9, Cmd::Note), (Input::Num5, Cmd::Skip), (Input::Num6, Cmd::Redo), (Input::Num0, Cmd::Pick), (Input::Kp7, Cmd::Pass), (Input::Delete, Cmd::Back)] {
            assert_eq!(c.key(key, true, false, false), Handled::Cmd(cmd, false), "{key:?}");
            assert_eq!(c.key(key, false, false, false), Handled::Swallow, "{key:?} up");
        }
        assert_eq!(c.key(Input::Period, true, false, false), Handled::Hide(true));
        c.key(Input::Num9, true, false, false);
        assert!(c.eats('9'), "the digit typed with Ctrl is not typed");
        // One Ctrl let go while the other is held still counts
        c.key(Input::RightCtrl, true, false, false);
        c.key(Input::LeftCtrl, false, false, false);
        assert_eq!(c.key(Input::Num7, true, false, false), Handled::Cmd(Cmd::Pass, false));
        c.key(Input::RightCtrl, false, false, false);
        assert_eq!(c.key(Input::Num7, true, false, false), Handled::Pass);
    }

    #[test]
    fn view_held_with_a_face_button_gives_the_verdict_straight_away() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::PadView, true, false, false), Handled::Swallow);
        for (button, cmd) in [(Input::PadA, Cmd::Pass), (Input::PadB, Cmd::Fail), (Input::PadX, Cmd::Note), (Input::PadY, Cmd::Skip), (Input::PadDUp, Cmd::Redo), (Input::PadDLeft, Cmd::Back), (Input::PadLb, Cmd::Pick)] {
            assert_eq!(c.key(button, true, false, false), Handled::Cmd(cmd, true), "{button:?}");
            assert_eq!(c.key(button, true, true, false), Handled::Swallow, "{button:?} held");
            assert_eq!(c.key(button, false, false, false), Handled::Pass, "{button:?} let go reaches the game");
        }
        assert!(!c.card_mode, "no card mode needed");
        // The other buttons stay the game's, and View let go gives the face buttons back
        assert_eq!(c.key(Input::PadRt, true, false, false), Handled::Pass);
        c.key(Input::PadView, false, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass);
        // The note box and the picker keep the pad, View held or not
        c.key(Input::PadView, true, false, false);
        assert_eq!(c.key_in(Input::PadX, true, false, true, false), Handled::Cmd(Cmd::NoteErase, true), "X deletes in the box");
        assert_eq!(c.key_in(Input::PadA, true, false, false, true), Handled::Cmd(Cmd::PickGo, true));
    }

    #[test]
    fn the_pad_turns_card_mode_on_with_view_and_menu() {
        let mut c = Control::default();
        // Menu alone, or a face button alone, is the game's (the menu goes nowhere)
        assert_eq!(c.key(Input::PadMenu, true, false, false), Handled::Swallow);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass);
        c.key(Input::PadView, true, false, false);
        assert_eq!(c.key(Input::PadRt, true, false, false), Handled::Pass, "View alone is not card mode");
        c.key(Input::PadMenu, true, false, false);
        assert!(c.card_mode);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Cmd(Cmd::Pass, true));
        assert_eq!(c.key(Input::PadB, true, false, false), Handled::Cmd(Cmd::Fail, true));
        assert_eq!(c.key(Input::PadY, true, false, false), Handled::Cmd(Cmd::Skip, true));
        assert_eq!(c.key(Input::PadDUp, true, false, false), Handled::Cmd(Cmd::Redo, true));
        assert_eq!(c.key(Input::PadDLeft, true, false, false), Handled::Cmd(Cmd::Back, true));
        assert_eq!(c.key(Input::PadRt, true, false, false), Handled::Swallow, "no shots in card mode");
        // Card mode stays when View is let go, and View + Menu again ends it
        c.key(Input::PadView, false, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Cmd(Cmd::Pass, true));
        c.key(Input::PadView, true, false, false);
        c.key(Input::PadMenu, true, false, false);
        assert!(!c.card_mode);
        c.key(Input::PadView, false, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass);
    }

    #[test]
    fn the_note_box_takes_every_key() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::W, true, false, true), Handled::Swallow);
        assert_eq!(c.key(Input::Kp7, true, false, true), Handled::Swallow, "a bare NumPad 7 types a 7");
        assert_eq!(c.key(Input::Kp6, true, false, true), Handled::Swallow, "a bare NumPad 6 types a 6");
        assert_eq!(c.key(Input::Enter, true, false, true), Handled::Cmd(Cmd::NoteSave { pad: false }, false));
        assert_eq!(c.key(Input::Escape, true, false, true), Handled::Cmd(Cmd::NoteCancel, false));
        assert_eq!(c.key(Input::Backspace, true, true, true), Handled::Cmd(Cmd::NoteErase, false));
        // The pad: the d-pad steps the cursor, A ticks, B fails, Y the keyboard, Menu a bare fail
        assert_eq!(c.key(Input::PadDLeft, true, false, true), Handled::Cmd(Cmd::Move(-1, 0), true));
        assert_eq!(c.key(Input::PadDRight, true, false, true), Handled::Cmd(Cmd::Move(1, 0), true));
        assert_eq!(c.key(Input::PadA, true, false, true), Handled::Cmd(Cmd::NoteSave { pad: true }, true));
        assert_eq!(c.key(Input::PadB, true, false, true), Handled::Cmd(Cmd::Fail, true));
        assert_eq!(c.key(Input::PadY, true, false, true), Handled::Cmd(Cmd::Keys, true));
        assert_eq!(c.key(Input::PadMenu, true, false, true), Handled::Cmd(Cmd::NoteCancel, true));
        // The verdict keys with Right Ctrl
        c.key(Input::RightCtrl, true, false, true);
        assert_eq!(c.key(Input::Kp7, true, false, true), Handled::Cmd(Cmd::Pass, false));
        assert_eq!(c.key(Input::Kp8, true, false, true), Handled::Cmd(Cmd::Fail, false));
        assert_eq!(c.key(Input::Kp5, true, false, true), Handled::Cmd(Cmd::Skip, false));
        assert_eq!(c.key(Input::Kp8, true, true, true), Handled::Swallow, "a held key does not repeat");
    }

    fn two_lists() -> Run {
        let a = list();
        let mut b = list();
        b.id = "other".to_string();
        b.feature = "Other".to_string();
        let queue = vec![
            Entry { list: "ai-teammates".to_string(), test: "follow".to_string() },
            Entry { list: "ai-teammates".to_string(), test: "stairs".to_string() },
            Entry { list: "other".to_string(), test: "follow".to_string() },
        ];
        Run::new(vec![a, b], queue, 0, "build", 0)
    }

    fn records(effects: &[Effect]) -> Vec<(String, Verdict, String)> {
        effects.iter().filter_map(|e| match e { Effect::Record(r) => Some((r.test.clone(), r.verdict, r.mark.clone())), _ => None }).collect()
    }

    /// Every record among the effects
    fn full(effects: &[Effect]) -> Vec<Record> {
        effects.iter().filter_map(|e| match e { Effect::Record(r) => Some(r.clone()), _ => None }).collect()
    }

    /// A key or a button down and up, as the client sends it to the run
    fn press(run: &mut Run, c: &mut Control, input: Input) -> Vec<Effect> {
        let (_, mut e) = run.key(c, input, true, false);
        e.extend(run.key(c, input, false, false).1);
        e
    }

    /// Right Ctrl held while a key goes down and up
    fn ctrl(run: &mut Run, c: &mut Control, input: Input) -> Vec<Effect> {
        run.key(c, Input::RightCtrl, true, false);
        let e = press(run, c, input);
        run.key(c, Input::RightCtrl, false, false);
        e
    }

    fn card_mode(run: &mut Run, c: &mut Control) {
        run.key(c, Input::PadView, true, false);
        run.key(c, Input::PadMenu, true, false);
        run.key(c, Input::PadMenu, false, false);
        run.key(c, Input::PadView, false, false);
        assert!(c.card_mode);
    }

    fn typing(run: &mut Run, c: &mut Control, text: &str) {
        for ch in text.chars() {
            run.typed_with(c, ch);
        }
    }

    fn panel(run: &Run) -> NoteBox {
        match &run.phase {
            Phase::Note(n) => n.clone(),
            other => panic!("no box: {other:?}"),
        }
    }

    #[test]
    fn a_fail_with_tags_is_one_record_in_one_step() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Fail, false);
        assert!(full(&e).is_empty() && e.iter().any(|e| matches!(e, Effect::Mark(_))), "{e:?}");
        run.typed('2');
        run.typed('6');
        let e = run.command(Cmd::Fail, false);
        let r = full(&e);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!((r[0].verdict, r[0].tags.clone(), r[0].mark.as_str()), (Verdict::Fail, vec!["teammates".to_string(), "placement".to_string()], "0001-ai-teammates-follow"));
        assert!(e.contains(&Effect::Stage(1)));
        assert_eq!((run.at, &run.phase), (1, &Phase::SettingUp));
        // Enter records it too
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('1');
        let r = full(&run.command(Cmd::NoteSave { pad: false }, false));
        assert_eq!((r.len(), r[0].verdict, r[0].tags.clone()), (1, Verdict::Fail, vec!["setup".to_string()]));
    }

    #[test]
    fn a_fail_opens_the_tag_panel_and_a_second_fail_records_it() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        let e = ctrl(&mut run, &mut c, Input::Kp8);
        assert!(full(&e).is_empty(), "the first fail writes nothing");
        assert!(panel(&run).fail && run.note_open());
        // Its 8 is not a tag
        typing(&mut run, &mut c, "8");
        assert_eq!(panel(&run).tags, 0);
        typing(&mut run, &mut c, "3");
        let r = full(&ctrl(&mut run, &mut c, Input::Kp8));
        assert_eq!((r.len(), r[0].verdict, r[0].tags.clone()), (1, Verdict::Fail, vec!["missing-asset".to_string()]));
        assert_eq!(run.at, 1);
    }

    #[test]
    fn b_then_b_is_a_fail_with_no_tags() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        card_mode(&mut run, &mut c);
        assert!(full(&press(&mut run, &mut c, Input::PadB)).is_empty());
        let r = full(&press(&mut run, &mut c, Input::PadB));
        assert_eq!((r.len(), r[0].verdict, r[0].tags.len(), r[0].note.as_str()), (1, Verdict::Fail, 0, ""));
        assert!(!c.card_mode, "a verdict ends card mode");
    }

    #[test]
    fn the_pad_keeps_x_out_of_tags() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        card_mode(&mut run, &mut c);
        assert_eq!(run.key(&mut c, Input::PadX, true, false).0, Handled::Pass, "X is the game's");
        press(&mut run, &mut c, Input::PadB);
        press(&mut run, &mut c, Input::PadX);
        press(&mut run, &mut c, Input::PadDDown);
        press(&mut run, &mut c, Input::PadX);
        assert_eq!(panel(&run).tags, 0, "X ticks nothing");
    }

    #[test]
    fn a_note_then_a_fail_is_one_record_and_no_second_box() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        let e = ctrl(&mut run, &mut c, Input::Kp9);
        assert!(e.iter().any(|e| matches!(e, Effect::Mark(_))) && full(&e).is_empty());
        typing(&mut run, &mut c, "too dark");
        let e = press(&mut run, &mut c, Input::Enter);
        assert!(full(&e).is_empty(), "the note is kept on the card");
        assert_eq!(run.phase, Phase::Showing);
        assert_eq!(run.pending.as_ref().map(|n| n.text.as_str()), Some("too dark"));
        // The card says a note is kept
        assert!(run.card(&[]).unwrap().lines.iter().any(|l| l.text.contains("too dark")));
        // The fail opens the panel with the note in it, and a second fail records both
        let e = ctrl(&mut run, &mut c, Input::Kp8);
        assert!(full(&e).is_empty() && !e.iter().any(|e| matches!(e, Effect::Mark(_))), "no second mark: {e:?}");
        assert_eq!(panel(&run).text, "too dark");
        assert!(run.pending.is_none());
        let r = full(&ctrl(&mut run, &mut c, Input::Kp8));
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!((r[0].verdict, r[0].note.as_str(), r[0].mark.as_str()), (Verdict::Fail, "too dark", "0001-ai-teammates-follow"));
    }

    #[test]
    fn a_pass_carries_the_pending_note_and_its_tags() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        ctrl(&mut run, &mut c, Input::Kp9);
        assert!(run.typed_with(&mut c, '9') && panel(&run).tags == 0, "the 9 NumPad 9 types is not a tag");
        typing(&mut run, &mut c, "9ok");
        press(&mut run, &mut c, Input::Enter);
        let r = full(&ctrl(&mut run, &mut c, Input::Kp7));
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!((r[0].verdict, r[0].note.as_str(), r[0].tags.clone(), r[0].mark.as_str()), (Verdict::Pass, "ok", vec!["idea".to_string()], "0001-ai-teammates-follow"));
        assert!(run.pending.is_none());
    }

    #[test]
    fn a_verdict_key_in_the_box_records_and_is_not_typed() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        ctrl(&mut run, &mut c, Input::Kp9);
        typing(&mut run, &mut c, "dark");
        run.key(&mut c, Input::RightCtrl, true, false);
        let (_, e) = run.key(&mut c, Input::Kp7, true, false);
        assert!(run.typed_with(&mut c, '7'), "the 7 is the run's");
        let r = full(&e);
        assert_eq!((r.len(), r[0].verdict, r[0].note.as_str()), (1, Verdict::Pass, "dark"));
        assert_eq!(run.at, 1);
        // A verdict key from the card eats its digit too, so a fail's 8 is not a tag
        run.key(&mut c, Input::Kp7, false, false);
        run.ready();
        run.key(&mut c, Input::Kp8, true, false);
        run.typed_with(&mut c, '8');
        assert_eq!(panel(&run).tags, 0);
        // The digit is eaten only right after its key: another key down forgets it
        let mut c2 = Control::default();
        c2.key(Input::RightCtrl, true, false, false);
        c2.key(Input::Kp7, true, false, false);
        c2.key(Input::W, true, false, false);
        assert!(!c2.eats('7'));
    }

    #[test]
    fn digits_pick_tags_until_the_note_has_text() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Note, false);
        run.typed('3');
        assert_eq!(panel(&run).tags, 1 << 2);
        run.typed('a');
        run.typed('9');
        let n = panel(&run);
        assert_eq!((n.text.as_str(), n.tags), ("a9", 1 << 2));
        // In the panel the digits are always tags, and letters the note
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        "a9".chars().for_each(|ch| run.typed(ch));
        let n = panel(&run);
        assert_eq!((n.text.as_str(), n.tag_ids()), ("a", vec!["idea".to_string()]));
    }

    #[test]
    fn the_pad_gives_a_verdict_in_card_mode() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        run.key(&mut c, Input::PadView, true, false);
        run.key(&mut c, Input::PadMenu, true, false);
        run.key(&mut c, Input::PadView, false, false);
        assert!(c.card_mode);
        let e = press(&mut run, &mut c, Input::PadB);
        assert!(full(&e).is_empty() && e.iter().any(|e| matches!(e, Effect::Mark(_))));
        assert!(panel(&run).fail, "B opens the tag panel");
        press(&mut run, &mut c, Input::PadDDown);
        press(&mut run, &mut c, Input::PadA);
        assert_eq!(panel(&run).tag_ids(), ["teammates"]);
        // Right steps the cursor too, and the stick
        press(&mut run, &mut c, Input::PadDRight);
        assert_eq!(panel(&run).cursor, 2);
        press(&mut run, &mut c, Input::PadLUp);
        assert_eq!(panel(&run).cursor, 1);
        let r = full(&press(&mut run, &mut c, Input::PadB));
        assert_eq!((r.len(), r[0].verdict, r[0].tags.clone()), (1, Verdict::Fail, vec!["teammates".to_string()]));
        assert!(!c.card_mode, "the verdict ends card mode");
        assert_eq!(run.key(&mut c, Input::PadA, true, false).0, Handled::Pass, "the next scene's pad is the game's");
        // A passes, Y skips
        run.ready();
        card_mode(&mut run, &mut c);
        let r = full(&press(&mut run, &mut c, Input::PadA));
        assert_eq!((r[0].test.as_str(), r[0].verdict), ("stairs", Verdict::Pass));
        assert!(!c.card_mode);
        run.any_key();
        run.ready();
        card_mode(&mut run, &mut c);
        let r = full(&press(&mut run, &mut c, Input::PadY));
        assert_eq!((r[0].list.as_str(), r[0].verdict), ("other", Verdict::Skip));
    }

    #[test]
    fn menu_in_the_panel_records_a_bare_fail() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        card_mode(&mut run, &mut c);
        press(&mut run, &mut c, Input::PadB);
        press(&mut run, &mut c, Input::PadA);
        let r = full(&press(&mut run, &mut c, Input::PadMenu));
        assert_eq!((r.len(), r[0].verdict, r[0].tags.len()), (1, Verdict::Fail, 0));
        assert!(!run.note_open() && !c.card_mode);
    }

    #[test]
    fn y_in_the_panel_adds_a_note_to_the_fail() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        card_mode(&mut run, &mut c);
        press(&mut run, &mut c, Input::PadB);
        press(&mut run, &mut c, Input::PadDDown);
        press(&mut run, &mut c, Input::PadA);
        press(&mut run, &mut c, Input::PadY);
        assert!(panel(&run).keys.is_some(), "Y opens the on-screen keyboard");
        // A presses its keys now: A, then B (right one)
        press(&mut run, &mut c, Input::PadA);
        press(&mut run, &mut c, Input::PadDRight);
        press(&mut run, &mut c, Input::PadA);
        assert_eq!(panel(&run).tag_ids(), ["teammates"], "the keyboard's A ticks nothing");
        // B closes the keyboard, B again records the fail with its tag and note
        assert!(full(&press(&mut run, &mut c, Input::PadB)).is_empty());
        let r = full(&press(&mut run, &mut c, Input::PadB));
        assert_eq!((r.len(), r[0].note.as_str(), r[0].tags.clone()), (1, "AB", vec!["teammates".to_string()]));
    }

    #[test]
    fn without_card_mode_the_pads_buttons_are_the_games() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        for b in [Input::PadA, Input::PadB, Input::PadX, Input::PadY, Input::PadDUp] {
            let (h, e) = run.key(&mut c, b, true, false);
            assert_eq!((h, e.len()), (Handled::Pass, 0), "{b:?}");
        }
        assert_eq!(run.phase, Phase::Showing);
    }

    #[test]
    fn losing_the_pad_leaves_card_mode_and_the_box_takes_keys() {
        let mut run = two_lists();
        let mut c = Control::default();
        run.ready();
        card_mode(&mut run, &mut c);
        press(&mut run, &mut c, Input::PadB);
        c.let_go();
        assert!(!c.card_mode);
        let r = full(&press(&mut run, &mut c, Input::Enter));
        assert_eq!((r.len(), r[0].verdict), (1, Verdict::Fail));
    }

    #[test]
    fn a_pending_note_is_kept_when_the_card_is_left() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Note, false);
        run.typed('x');
        run.command(Cmd::NoteSave { pad: false }, false);
        let e = run.command(Cmd::Redo, false);
        let r = full(&e);
        assert_eq!((r.len(), r[0].verdict, r[0].note.as_str(), r[0].mark.as_str()), (1, Verdict::Note, "x", "0001-ai-teammates-follow"));
        assert!(e.contains(&Effect::Stage(0)) && run.pending.is_none());
        // Back does the same
        run.ready();
        run.command(Cmd::Pass, false);
        run.ready();
        run.command(Cmd::Note, false);
        run.typed('y');
        run.command(Cmd::NoteSave { pad: false }, false);
        let e = run.command(Cmd::Back, false);
        assert_eq!(full(&e).iter().map(|r| (r.verdict, r.note.as_str())).collect::<Vec<_>>(), [(Verdict::Note, "y")]);
        assert!(e.contains(&Effect::Stage(0)));
        // An empty box keeps nothing
        run.ready();
        run.command(Cmd::Note, false);
        run.command(Cmd::NoteSave { pad: false }, false);
        assert!(run.pending.is_none());
    }

    #[test]
    fn a_control_skip_keeps_a_pending_note_as_a_note() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Note, false);
        run.typed('x');
        run.command(Cmd::NoteSave { pad: false }, false);
        let r = full(&run.control_skip());
        assert_eq!(r.iter().map(|r| (r.verdict, r.note.as_str())).collect::<Vec<_>>(), [(Verdict::Note, "x"), (Verdict::Skip, "")]);
        // An open box too
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('4');
        let r = full(&run.control_skip());
        assert_eq!(r.iter().map(|r| (r.verdict, r.tags.clone())).collect::<Vec<_>>(), [(Verdict::Note, vec!["not-original".to_string()]), (Verdict::Skip, vec![])]);
    }

    #[test]
    fn the_control_files_mark_is_a_note_record_at_once() {
        let mut run = two_lists();
        run.ready();
        let e = run.mark_note("marked by the control file");
        assert_eq!(e[0], Effect::Mark("0001-ai-teammates-follow".to_string()));
        let r = full(&e);
        assert_eq!((r.len(), r[0].verdict, r[0].note.as_str(), r[0].mark.as_str()), (1, Verdict::Note, "marked by the control file", "0001-ai-teammates-follow"));
        assert_eq!((run.at, &run.phase), (0, &Phase::Showing));
        assert!(run.pending.is_none());
    }

    #[test]
    fn a_record_with_tags_and_by_goes_to_a_line_and_back() {
        let r = Record { tags: vec!["teammates".to_string(), "placement".to_string()], by: Some("auto".to_string()), ..rec("follow", 3, Verdict::Fail) };
        let line = r.to_line();
        assert!(line.contains(",\"tags\":\"teammates,placement\"") && line.contains(",\"by\":\"auto\""), "{line}");
        assert_eq!(Record::from_line(&line), Some(r));
        // Neither is written when there is none
        let plain = rec("follow", 3, Verdict::Fail).to_line();
        assert!(!plain.contains("tags") && !plain.contains("\"by\""), "{plain}");
    }

    #[test]
    fn an_old_results_file_reads_and_counts_as_before() {
        let mut l = list();
        let mut third = l.tests[0].clone();
        third.id = "third".to_string();
        l.tests.push(third);
        let text = r#"{"list":"ai-teammates","test":"stairs","rev":2,"verdict":"fail","note":"","mark":"0003-ai-teammates-stairs","build":"d434eaf","time":"20261207-201500","seed":5,"checks":"no_stuck=pass","perf":"median 8.0ms fps 125 budget 60 ok"}
{"list":"ai-teammates","test":"stairs","rev":2,"verdict":"note","note":"STUCK: at the door","mark":"0003-ai-teammates-stairs","build":"d434eaf","time":"20261207-201512","seed":5}
{"list":"ai-teammates","test":"follow","rev":1,"verdict":"pass","note":"","mark":"","build":"d434eaf","time":"20261207-201601"}
{"list":"ai-teammates","test":"third","rev":1,"verdict":"skip","note":"skipped during setup","mark":"","build":"d434eaf","time":"20261207-201700"}
"#;
        let records: Vec<Record> = text.lines().filter_map(Record::from_line).collect();
        assert_eq!(records.len(), 4);
        assert!(records.iter().all(|r| r.tags.is_empty() && r.by.is_none()));
        assert_eq!(counts(&l, &["follow", "stairs", "third"], &records), Counts { pass: 1, fail: 1, skip: 1, notes: 0, left: 0 });
        assert!(done(&l.tests[0], &records) && !done(&l.tests[1], &records) && !done(&l.tests[2], &records));
        // And each is written back as the line it was
        for (line, r) in text.lines().zip(&records) {
            assert_eq!(r.to_line(), line);
        }
    }

    #[test]
    fn the_card_hints_name_the_pad_in_use() {
        use testrun_keys::PadLabels::*;
        let mut run = two_lists();
        run.ready();
        let hints = |run: &Run| run.card(&[]).unwrap().lines.iter().filter(|l| matches!(l.tone, Tone::Hint | Tone::Control)).map(|l| l.text.clone()).collect::<Vec<_>>().join(" | ");
        // Until the pad is on the card, View held with a face button
        run.set_pad(Some(Steam));
        assert_eq!(hints(&run), "Hold View: A Pass  B Fail  X Note  Y Skip | Hold View: D-pad up Redo   D-pad left Back   LB Cards");
        run.armed = true;
        assert!(hints(&run).contains("A Pass") && hints(&run).contains("D-pad up Redo") && hints(&run).contains("View + Options to play"), "{}", hints(&run));
        assert!(run.card(&[]).unwrap().armed);
        run.set_pad(Some(PlayStation));
        assert!(hints(&run).contains("Cross Pass") && hints(&run).contains("Create + Options to play"), "{}", hints(&run));
        run.armed = false;
        assert_eq!(hints(&run), "Hold Create: Cross Pass  Circle Fail  Square Note  Triangle Skip | Hold Create: D-pad up Redo   D-pad left Back   L1 Cards");
        assert!(!run.card(&[]).unwrap().armed);
        run.set_pad(Some(Xbox));
        assert_eq!(hints(&run), "Hold View: A Pass  B Fail  X Note  Y Skip | Hold View: D-pad up Redo   D-pad left Back   LB Cards");
        run.set_pad(None);
        assert!(hints(&run).contains("Ctrl + 7 Pass  8 Fail  9 Note  5 Skip"), "{}", hints(&run));
        // In the panel too, which takes the pad
        run.command(Cmd::Fail, false);
        run.set_pad(Some(PlayStation));
        assert!(hints(&run).contains("Cross Tick") && hints(&run).contains("Circle Fail") && hints(&run).contains("Triangle Note"), "{}", hints(&run));
        assert!(run.card(&[]).unwrap().armed, "the panel has the pad");
        run.set_pad(None);
        assert!(hints(&run).contains("1\u{2013}9 Tick") && hints(&run).contains("Esc: fail, no tags, no note"), "Esc drops a typed note too: {}", hints(&run));
        run.set_pad(Some(Xbox));
        assert!(hints(&run).contains("Menu: fail, no tags, no note"), "{}", hints(&run));
    }

    #[test]
    fn every_tag_and_hint_is_drawable_by_the_new_font() {
        assert!(TAGS.iter().all(|(_, l)| drawable(l)));
        for pad in [None, Some(PadLabels::Steam), Some(PadLabels::Xbox), Some(PadLabels::PlayStation)] {
            for phase in ["setup", "showing", "armed", "fail", "keys", "note", "summary", "picker"] {
                let mut r = two_lists();
                r.set_pad(pad);
                r.scene.checks = vec![("order hold".to_string(), Check::Pass), ("no_stuck".to_string(), Check::Fail)];
                if phase != "setup" {
                    r.ready();
                    r.preview(phase);
                }
                let card = r.card(&[]).unwrap();
                // The design face draws all of the card's own words; the last fallback, what stands in
                let caps = crate::card_font::Face::Caps;
                let texts = card.lines.iter().flat_map(|l| std::iter::once(l.text.clone()).chain(l.right.iter().map(|(t, _)| t.clone())).chain(l.spans.iter().filter_map(|s| if let Span::Key(k) = s { Some(k.clone()) } else { None })));
                for t in texts {
                    assert!(t.chars().all(crate::card_font::design_has), "{phase} {pad:?}: {t:?}");
                    assert!(caps.shown(&t).chars().all(crate::card_font::caps_has), "{phase} {pad:?}: {t:?}");
                }
            }
        }
    }

    /// Whether a word is in capitals: three letters or more, none small
    fn shouts(word: &str) -> bool {
        let letters: Vec<char> = word.chars().filter(|c| c.is_ascii_alphabetic()).collect();
        letters.len() >= 3 && letters.iter().all(|c| c.is_ascii_uppercase())
    }

    #[test]
    fn the_card_text_is_mixed_case() {
        assert!(shouts("NOTE:") && !shouts("Note") && !shouts("LB") && !shouts("rm05"));
        for pad in [None, Some(PadLabels::Steam), Some(PadLabels::Xbox), Some(PadLabels::PlayStation)] {
            for phase in ["setup", "stuck", "showing", "armed", "fail", "keys", "note", "summary", "picker", "error"] {
                let mut r = two_lists();
                r.set_pad(pad);
                r.scene.checks = vec![("order hold".to_string(), Check::Pass)];
                r.scene.slow = Some(crate::testrun_perf::perf_of(&[25.0]).unwrap().card_line(60.0));
                r.pending = Some(NoteBox { text: "a note".to_string(), tags: 1, ..NoteBox::default() });
                match phase {
                    "setup" => r.scene.setup_left = Some(12.0),
                    "stuck" => r.scene.stuck = true,
                    "error" => r.phase = Phase::Error { reason: "the level would not load".to_string(), since: 0.0 },
                    _ => {
                        r.ready();
                        r.preview(phase);
                    }
                }
                let card = r.card(&[rec("follow", 1, Verdict::Fail)]).unwrap();
                for l in &card.lines {
                    let words = l.text.split(' ').chain(l.right.iter().flat_map(|(t, _)| t.split(' ')));
                    // The keyboard's own key caps are letters; everything else is in mixed case
                    if matches!(l.tone, Tone::Keys { .. }) {
                        continue;
                    }
                    for w in words {
                        assert!(!shouts(w), "{phase} {pad:?}: {:?} in {:?}", w, l.text);
                    }
                }
            }
        }
    }

    #[test]
    fn the_card_shows_a_watch_or_listen_badge_from_the_judge() {
        let badges = |judge: Judge| {
            let mut run = two_lists();
            run.lists[0].tests[0].judge = judge;
            run.ready();
            let card = run.card(&[rec("follow", 1, Verdict::Pass)]).unwrap();
            assert_eq!(card.lines[1].tone, Tone::Head);
            card.lines[1].right.clone()
        };
        assert_eq!(badges(Judge::Eyes), [("Watch".to_string(), Tone::Judge)]);
        assert_eq!(badges(Judge::Ears), [("Listen".to_string(), Tone::Judge)]);
        assert_eq!(badges(Judge::None), []);
        // Beside the freshness badge
        let mut run = two_lists();
        run.lists[0].tests[0].judge = Judge::Ears;
        run.ready();
        assert_eq!(run.card(&[]).unwrap().lines[1].right, [("New".to_string(), Tone::New), ("Listen".to_string(), Tone::Judge)]);
    }

    #[test]
    fn the_tag_panel_shows_the_tags_the_cursor_and_the_note() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('2');
        run.typed('h');
        run.typed('i');
        let card = run.card(&[]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!((text[0], card.lines[0].tone), ("Team follows you", Tone::Title));
        assert_eq!(text[1], "Pick what is wrong \u{b7} 1 of 2 \u{b7} rm05");
        assert_eq!(card.lines[1].right, [("1 picked".to_string(), Tone::CountHi)]);
        assert_eq!(&text[2..11], TAGS.map(|(_, l)| l));
        assert_eq!(card.lines[3].tone, Tone::Tag { ticked: true, cursor: false });
        assert_eq!(card.lines[3].spans[0], Span::Key("2".to_string()));
        assert!(card.lines[2..11].iter().all(|l| !matches!(l.tone, Tone::Tag { cursor: true, .. })), "the keyboard has no cursor");
        assert!(card.lines.iter().any(|l| l.tone == Tone::Field && l.text == "hi"), "{text:?}");
        assert!(card.armed, "the panel has the keys and the pad");
        // The pad's cursor
        run.set_pad(Some(PadLabels::Xbox));
        let card = run.card(&[]).unwrap();
        assert_eq!(card.lines[2].tone, Tone::Tag { ticked: false, cursor: true });
    }

    #[test]
    fn the_preview_shows_each_phase() {
        let mut run = two_lists();
        run.ready();
        run.preview("fail");
        assert!(matches!(&run.phase, Phase::Note(n) if n.fail && n.tag_ids() == ["teammates", "placement"]));
        run.preview("note");
        assert!(matches!(&run.phase, Phase::Note(n) if !n.fail && !n.text.is_empty()));
        run.preview("showing");
        assert_eq!(run.phase, Phase::Showing);
        run.preview("summary");
        assert_eq!(run.phase, Phase::Summary);
        assert_eq!(run.card(&[]).unwrap().lines[0].text, "Test run done");
        run.preview("armed");
        assert!(run.phase == Phase::Showing && run.card(&[]).unwrap().armed);
        run.preview("keys");
        assert!(matches!(&run.phase, Phase::Note(n) if n.fail && n.keys.is_some()));
        assert!(run.card(&[]).unwrap().lines.iter().any(|l| l.tone == (Tone::Keys { cursor: Some(2) })));
    }

    #[test]
    fn setup_can_be_skipped_or_reported_stuck() {
        let mut run = two_lists();
        // Skip: a Skip record with the reason, then the next scene
        let effects = run.command(Cmd::Skip, false);
        let notes = |effects: &[Effect]| -> Vec<Record> { effects.iter().filter_map(|e| match e { Effect::Record(r) => Some(r.clone()), _ => None }).collect() };
        let r = notes(&effects);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].test.as_str(), r[0].verdict, r[0].note.as_str()), ("follow", Verdict::Skip, "skipped during setup"));
        assert!(effects.iter().any(|e| matches!(e, Effect::Stage(1))), "the next card is staged");
        assert_eq!(run.at, 1);
        // Fail: a mark, and a Fail record with the step, tagged a card bug, then the next card
        run.scene.step = "wait 50".to_string();
        let effects = run.command(Cmd::Fail, false);
        assert!(effects.iter().any(|e| matches!(e, Effect::Mark(_))));
        let r = notes(&effects);
        assert_eq!((r[0].verdict, r[0].note.as_str(), r[0].tags.clone()), (Verdict::Fail, "stuck in setup, at step wait 50", vec!["setup".to_string()]));
        assert!(!r[0].mark.is_empty() && !run.note_open());
        // The next card is of another list: it is staged, the summary waits for the end
        assert_eq!((run.at, &run.phase), (2, &Phase::SettingUp));
        assert!(effects.contains(&Effect::Stage(2)));
        // The other keys still do nothing in setup
        let mut run = two_lists();
        assert!(run.command(Cmd::Note, false).is_empty() && run.command(Cmd::Pass, false).is_empty());
        assert_eq!(run.phase, Phase::SettingUp);
        // A redo stages the scene again
        assert!(matches!(run.command(Cmd::Redo, false)[..], [Effect::Stage(0)]));
    }

    #[test]
    fn verdicts_before_the_scene_is_up_are_ignored() {
        let mut run = two_lists();
        assert_eq!(run.phase, Phase::SettingUp);
        assert!(run.command(Cmd::Pass, false).is_empty());
        assert_eq!((run.at, &run.phase), (0, &Phase::SettingUp));
        run.ready();
        assert_eq!(run.phase, Phase::Showing);
    }

    #[test]
    fn a_pass_goes_on_and_the_last_card_ends_in_a_summary() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Pass, false);
        assert_eq!(records(&e), [("follow".to_string(), Verdict::Pass, String::new())]);
        assert!(e.contains(&Effect::Stage(1)));
        assert_eq!((run.at, &run.phase), (1, &Phase::SettingUp));
        run.ready();
        let e = run.command(Cmd::Skip, false);
        assert_eq!(records(&e)[0].1, Verdict::Skip);
        // The next test is of another list: it comes up at once, the one summary is at the end
        assert_eq!((run.at, &run.phase), (2, &Phase::SettingUp));
        assert!(e.contains(&Effect::Stage(2)));
        run.ready();
        run.command(Cmd::Pass, false);
        assert_eq!(run.phase, Phase::Summary);
        assert!(!run.left);
        assert!(run.any_key().is_empty());
        assert!(!run.on());
        assert!(run.left, "leaving the last summary closes the game");
    }

    #[test]
    fn a_fail_takes_its_mark_and_records_with_its_note_when_the_panel_closes() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Fail, true);
        assert_eq!(e, [Effect::Mark("0001-ai-teammates-follow".to_string())]);
        assert!(run.note_open());
        run.typed('o');
        run.typed('k');
        let e = run.command(Cmd::NoteSave { pad: false }, false);
        assert_eq!(records(&e), [("follow".to_string(), Verdict::Fail, "0001-ai-teammates-follow".to_string())]);
        assert_eq!(full(&e)[0].note, "ok", "the note is on the fail, with no second record");
        assert!(e.contains(&Effect::Stage(1)));
        assert_eq!(run.at, 1);
    }

    #[test]
    fn escape_in_the_panel_is_a_bare_fail_and_in_a_note_box_drops_it() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('3');
        run.typed('x');
        let e = run.command(Cmd::NoteCancel, false);
        let r = full(&e);
        assert_eq!((r.len(), r[0].verdict, r[0].tags.len(), r[0].note.as_str()), (1, Verdict::Fail, 0, ""));
        assert!(e.contains(&Effect::Stage(1)));
        run.ready();
        let e = run.command(Cmd::Note, false);
        assert!(e.iter().any(|e| matches!(e, Effect::Mark(_))) && records(&e).is_empty(), "a note is written when the card is left");
        run.typed('x');
        assert!(run.command(Cmd::NoteCancel, false).is_empty());
        assert_eq!((run.at, &run.phase, run.pending.is_none()), (1, &Phase::Showing, true));
        run.command(Cmd::Note, false);
        run.typed('x');
        let e = run.command(Cmd::NoteSave { pad: false }, false);
        assert!(records(&e).is_empty());
        assert_eq!((run.at, &run.phase), (1, &Phase::Showing), "a note stays on the test");
        assert!(run.pending.is_some());
        // Opened again, it is the same note, and its mark is not taken twice
        let e = run.command(Cmd::Note, false);
        assert!(e.is_empty() && panel(&run).text == "x" && run.pending.is_none());
    }

    #[test]
    fn a_redo_from_the_panel_records_the_fail_and_stages_the_scene_again() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('2');
        run.typed('x');
        let e = run.command(Cmd::Redo, false);
        let r = full(&e);
        assert_eq!((r.len(), r[0].verdict, r[0].note.as_str(), r[0].tags.clone()), (1, Verdict::Fail, "x", vec!["teammates".to_string()]));
        assert!(e.contains(&Effect::Stage(0)), "{e:?}");
        assert_eq!((run.at, &run.phase), (0, &Phase::SettingUp));
    }

    #[test]
    fn right_ctrl_numpad_6_redoes_from_the_box_and_its_six_is_not_typed() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::Kp6, true, false, true), Handled::Swallow, "a bare NumPad 6 is a 6");
        assert!(!c.eats('6'));
        c.key(Input::RightCtrl, true, false, true);
        assert_eq!(c.key(Input::Kp6, true, false, true), Handled::Cmd(Cmd::Redo, false));
        assert!(c.eats('6'), "the 6 the key types is eaten");
        assert!(!c.eats('6'), "only that one");
        assert_eq!(c.key(Input::PadDUp, true, false, true), Handled::Cmd(Cmd::Move(0, -1), true), "D-pad up moves in the box");
    }

    #[test]
    fn redo_and_back_stage_a_scene_again() {
        let mut run = two_lists();
        run.ready();
        assert_eq!(run.command(Cmd::Redo, false), [Effect::Stage(0)]);
        assert_eq!(run.phase, Phase::SettingUp);
        run.ready();
        assert!(run.command(Cmd::Back, false).is_empty(), "nothing before the first");
        run.command(Cmd::Pass, false);
        run.ready();
        assert_eq!(run.command(Cmd::Back, false), [Effect::Stage(0)]);
        assert_eq!(run.at, 0);
    }

    #[test]
    fn a_scene_that_cannot_be_staged_is_a_skip_with_the_reason_then_the_next() {
        let mut run = two_lists();
        let e = run.failed("no way to the spot", 10.0);
        let r = records(&e);
        assert_eq!((r[0].1, run.phase.clone()), (Verdict::Skip, Phase::Error { reason: "no way to the spot".to_string(), since: 10.0 }));
        match &e[0] { Effect::Record(r) => assert_eq!(r.note, "no way to the spot"), _ => panic!() }
        assert!(run.tick(12.0).is_empty());
        assert_eq!(run.tick(15.5), [Effect::Stage(1)]);
        // A key does the same; the next test is of another list, and comes up at once
        run.failed("again", 20.0);
        assert_eq!(run.any_key(), [Effect::Stage(2)]);
        assert_eq!((run.at, &run.phase), (2, &Phase::SettingUp));
    }

    #[test]
    fn the_summary_counts_the_lists_queued_tests() {
        let l = list();
        let r = vec![rec("follow", 1, Verdict::Pass), Record { mark: "m1".to_string(), ..rec("stairs", 2, Verdict::Fail) },
            Record { mark: "m1".to_string(), note: "why".to_string(), ..rec("stairs", 2, Verdict::Note) }, Record { mark: "m2".to_string(), ..rec("follow", 1, Verdict::Note) }];
        let c = counts(&l, &["follow", "stairs"], &r);
        assert_eq!(c, Counts { pass: 1, fail: 1, skip: 0, notes: 1, left: 0 });
        assert_eq!(counts(&l, &["follow", "stairs"], &[]).left, 2);
    }

    #[test]
    fn the_card_says_what_to_check() {
        let mut run = two_lists();
        let card = run.card(&[]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text, ["Team follows you", "AI teammates \u{b7} 1 of 2 \u{b7} rm05", "Setting up", "", "Ctrl + 5 Skip   8 Report stuck"]);
        assert_eq!(card.lines.iter().map(|l| l.tone).collect::<Vec<_>>(), [Tone::Title, Tone::Head, Tone::Status, Tone::Divider, Tone::Control]);
        assert_eq!(card.lines[1].right, [("New".to_string(), Tone::New), ("Watch".to_string(), Tone::Judge)]);
        assert_eq!(card.lines[4].spans[1], Span::Key("5".to_string()));
        run.scene.setup_left = Some(41.2);
        run.scene.fast = true;
        let card = run.card(&[]).unwrap();
        assert_eq!((card.lines[2].text.as_str(), &card.lines[2].right[..]), ("Setting up, fast forward", &[("42 s left".to_string(), Tone::Count)][..]));
        run.scene.fast = false;
        assert_eq!(run.card(&[]).unwrap().lines[2].text, "Setting up");
        run.scene.stuck = true;
        let card = run.card(&[]).unwrap();
        assert_eq!((card.lines[2].text.as_str(), card.lines[2].tone), ("Setup is over its script", Tone::Warn));
        run.scene = SceneInfo::default();
        run.ready();
        let card = run.card(&[]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(&text[..4], ["Team follows you", "AI teammates \u{b7} 1 of 2 \u{b7} rm05", "They come along in single file", "Nobody gets stuck"]);
        assert_eq!(card.lines[2].tone, Tone::Check);
        assert_eq!(text[5], "Ctrl + 7 Pass  8 Fail  9 Note  5 Skip", "{text:?}");
        assert_eq!((card.corner, card.pad, card.armed), (Corner::TopRight, None, false));
        // With a pad in use, its buttons
        run.command(Cmd::Pass, true);
        run.ready();
        run.set_pad(Some(testrun_keys::PadLabels::Xbox));
        let card = run.card(&[]).unwrap();
        assert!(card.lines.iter().any(|l| l.text == "Hold View: A Pass  B Fail  X Note  Y Skip"), "{card:?}");
        assert_eq!(card.pad, Some(testrun_keys::PadLabels::Xbox));
        // The second test's card sits where it says
        assert_eq!(card.corner, Corner::TopLeft);
    }

    #[test]
    fn the_card_in_the_note_box_and_the_summary() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Note, false);
        run.typed('h');
        run.typed('i');
        let card = run.card(&[]).unwrap();
        assert_eq!(card.lines[0].text, "Team follows you");
        assert!(card.lines[1].text.starts_with("Tags if you want"));
        assert!(card.lines.iter().any(|l| l.tone == Tone::Field && l.text == "hi"), "{card:?}");
        run.command(Cmd::NoteCancel, false);
        run.command(Cmd::Fail, false);
        run.command(Cmd::NoteCancel, false);
        run.ready();
        run.command(Cmd::Pass, false);
        run.ready();
        run.command(Cmd::Pass, false);
        let card = run.card(&[rec("follow", 1, Verdict::Pass)]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text[0], "Test run done");
        assert_eq!(text[1], "Pass 1 \u{b7} Fail 0 \u{b7} Skip 0 \u{b7} Notes 0");
        assert!(text.contains(&"2 not answered") && text.contains(&"Enter: close the game and end the session"), "{text:?}");
    }

    #[test]
    fn text_wraps_at_spaces() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), Vec::<String>::new());
        assert_eq!(wrap("a  b", 4), ["a  b"]);
        assert_eq!(wrap("one  two", 6), ["one", "two"]);
        assert_eq!(wrap("  a", 4), ["a"]);
    }

    #[test]
    fn a_test_continues_the_one_before_only_when_it_says_so() {
        let l = list();
        let (a, b) = (&l.tests[0], &l.tests[1]);
        assert!(!b.continues(a), "different team, and the first keeps no terrorists");
        let mut c = a.clone();
        c.keep_level = true;
        assert!(c.continues(a));
        c.level = "other".to_string();
        assert!(!c.continues(a));
    }

    const EXPECTING: &str = r#"
id = "ai-teammates"
feature = "AI teammates"
seed = 77

[[test]]
id = "hold"
rev = 2
title = "Hold, then walk away"
check = ["You see Team holds", "{key:squad hold} again: they move out to you"]
level = "rm05"
team = 3
steps = ["terrorists none", "pos 1,2,3 180", "team 3", "wait 1", "order hold", "wait 1.5", "walk 4 W"]
expect = ["order hold", "team_still after 2", "no_stuck"]
fps = 45

[[test]]
id = "other"
rev = 1
title = "Another"
check = ["x"]
level = "rm05"
steps = ["pos 1,2,3 0"]
seed = 5
"#;

    #[test]
    fn a_test_has_expect_lines_a_seed_and_a_budget() {
        let l = List::parse(EXPECTING).unwrap();
        let (a, b) = (&l.tests[0], &l.tests[1]);
        assert_eq!(a.expect.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["order hold", "team_still after 2", "no_stuck"]);
        assert_eq!((a.seed, a.fps), (Some(77), 45.0), "a test takes its list's seed");
        assert_eq!((b.seed, b.fps, b.expect.len()), (Some(5), DEFAULT_FPS, 0), "its own seed wins");
        assert_eq!(b.seed_value(), 5);
        // A seed that came from an id is a whole u64
        let big = List::parse(&EXPECTING.replace("seed = 5", "seed = 16347501490085138412")).unwrap();
        assert_eq!(big.tests[1].seed, Some(16347501490085138412));
        assert!(List::parse(&EXPECTING.replace("seed = 5", "seed = 36893488147419103232")).is_err());
        let plain = List::parse(&EXPECTING.replace("seed = 77\n", "").replace("seed = 5\n", "")).unwrap();
        assert_eq!(plain.tests[0].seed, None);
        assert_eq!(plain.tests[0].seed_value(), fnv("hold"));
        for bad in ["expect = [\"fly\"]", "expect = [\"team_within\"]", "seed = 1\nseed = 2", "fps = 0", "fps = 5000"] {
            let text = EXPECTING.replace("fps = 45", bad);
            assert!(List::parse(&text).is_err(), "{bad}");
        }
        let e = List::parse(&EXPECTING.replace("expect = [\"order hold\"", "expect = [\"order sideways\"")).unwrap_err();
        assert!(e.contains("hold: expect 1 (order sideways)"), "{e}");
    }

    #[test]
    fn the_lint_checks_the_keys_the_expects_and_the_card_width() {
        let known = |_: &str| true;
        let l = List::parse(EXPECTING).unwrap();
        assert_eq!(lint(&l, &known), Vec::<String>::new());
        let mut l = l;
        l.tests[0].check = vec!["F (pad d-pad up) again: they move out".to_string()];
        let found = lint(&l, &known).join("\n");
        assert!(found.contains("the key name F is written out"), "{found}");
        // A placeholder takes the room of the longest key name
        l.tests[0].check = vec![format!("{}{{key:squad hold}}", "x".repeat(50))];
        assert!(lint(&l, &known).join("\n").contains("check line is 1 to 60"));
        l.tests[0].check = vec![format!("{}{{key:squad hold}}", "x".repeat(49))];
        assert!(lint(&l, &known).is_empty());
        l.tests[0].check = vec!["Press {key:fly}".to_string()];
        assert!(lint(&l, &known).join("\n").contains("not a command a key can be bound to"));
        l.tests[0].check = vec!["ok".to_string()];
        l.tests[0].team = 0;
        l.tests[0].steps = vec![Step::Wait(1.0), Step::Pos { at: [0.0; 3], yaw: 0.0 }];
        l.tests[0].expect = ["order hold", "no_stuck"].iter().map(|e| Expect::parse(e).unwrap()).collect();
        assert!(lint(&l, &known).join("\n").contains("expect order hold: it needs a team"));
        l.tests[0].team = 3;
        l.tests[0].expect = vec![Expect::parse("no_stuck").unwrap(); EXPECT_LINES + 1];
        assert!(lint(&l, &known).join("\n").contains("expect has at most"));
    }

    // `terrorists none` turns the mission's rules off, so the mission never ends: no won
    // debriefing and none of its music can come. An aborted one still can (the quick menu's
    // ABORT MISSION opens it whatever the rules)
    #[test]
    fn the_lint_says_a_scene_without_the_missions_rules_cannot_be_won() {
        let known = |_: &str| true;
        let mut l = List::parse(EXPECTING).unwrap();
        assert!(l.tests[0].steps.contains(&Step::Terrorists { keep: false }));
        for line in ["music track05", "music track05.ogg", "mission complete", "mission failed within 8"] {
            l.tests[0].expect = vec![Expect::parse(line).unwrap()];
            assert!(lint(&l, &known).join("\n").contains("terrorists none turns the mission's rules off"), "{line}");
        }
        for line in ["music track04", "music track31/track32/track33", "no_music"] {
            l.tests[0].expect = vec![Expect::parse(line).unwrap()];
            assert_eq!(lint(&l, &known), Vec::<String>::new(), "{line}");
        }
        // With the level's terrorists (and `last-terrorist`) the rules stay on
        l.tests[0].steps.retain(|s| !matches!(s, Step::Terrorists { .. }));
        l.tests[0].expect = vec![Expect::parse("music track05").unwrap(), Expect::parse("mission complete").unwrap()];
        assert_eq!(lint(&l, &known), Vec::<String>::new());
    }

    #[test]
    fn every_step_is_written_back_as_it_was_read() {
        for line in ["wait 2.5", "pos 25000,32700.5,-30000 90", "team 3", "member 2 1,2,3", "down 3", "down me", "terrorists none", "terrorists keep",
            "terrorist 1,2,3 -60 aware", "terrorist 1,2,3 60 idle", "hostage 1,2,3", "order hold", "order go", "look 5.5,6,7", "key SPACE down", "key LEFTCTRL up",
            "walk 1.5 WA", "console bind K use", "god on", "god off"] {
            let step = Step::parse(line).unwrap();
            assert_eq!(Step::parse(&step.to_line()).unwrap(), step, "{line}");
        }
        assert_eq!(Step::parse("walk 6 w").unwrap().to_line(), "walk 6 W");
    }

    #[test]
    fn a_fixed_scene_is_written_as_a_regression_list_that_reads_back() {
        let l = List::parse(EXPECTING).unwrap();
        let (name, text) = regress_text(&l, &l.tests[0]).unwrap();
        assert_eq!(name, "ai-teammates-hold.toml");
        let back = List::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!((back.id.as_str(), back.tests.len()), (REGRESS_LIST, 1));
        let (was, now) = (&l.tests[0], &back.tests[0]);
        assert_eq!(now.id, "ai-teammates-hold");
        assert_eq!((&now.steps, &now.expect, &now.level, now.team, now.difficulty), (&was.steps, &was.expect, &was.level, was.team, was.difficulty));
        assert_eq!(now.seed, Some(77), "the scene keeps the seed it ran with");
        assert_eq!(now.check, was.check, "the card's words, placeholders and all, are kept");
        assert!(lint(&back, &|_| true).is_empty());
        // The seed a scene had from its id is written down too
        let plain = List::parse(&EXPECTING.replace("seed = 77\n", "")).unwrap();
        let (_, text) = regress_text(&plain, &plain.tests[0]).unwrap();
        assert_eq!(List::parse(&text).unwrap().tests[0].seed, Some(fnv("hold")));
        // Nothing to measure, or staged by hand: no regression test
        assert!(regress_text(&l, &l.tests[1]).unwrap_err().contains("no expect lines"));
        let mut free = l.tests[0].clone();
        free.free_play = true;
        assert!(regress_text(&l, &free).unwrap_err().contains("only a scene its own steps"));
    }

    #[test]
    fn a_record_carries_the_seed_the_checks_and_the_frame_times() {
        let r = Record { seed: Some(77), checks: "order hold=pass;no_stuck=fail".to_string(), perf: "median 8.0ms fps 125 budget 60 ok".to_string(), ..rec("follow", 3, Verdict::Fail) };
        let line = r.to_line();
        assert!(line.contains("\"seed\":77") && line.contains("\"checks\":\"order hold=pass;no_stuck=fail\""), "{line}");
        assert_eq!(Record::from_line(&line), Some(r));
        // A record with none of them is the line it always was
        let plain = rec("follow", 3, Verdict::Pass).to_line();
        assert!(!plain.contains("seed") && !plain.contains("checks") && !plain.contains("perf"), "{plain}");
        assert_eq!(Record::from_line(&plain), Some(rec("follow", 3, Verdict::Pass)));
    }

    #[test]
    fn the_card_names_the_keys_and_shows_the_checks() {
        let mut run = two_lists();
        run.lists[0].tests[0].check = vec!["Press {key:squad hold} again".to_string(), "Then {key:use}".to_string()];
        run.ready();
        // With the default bindings
        let text = |c: &Card| c.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
        let card = run.card(&[]).unwrap();
        assert_eq!(&text(&card)[2..4], ["Press F again", "Then Space"]);
        assert_eq!(card.lines[2].spans, [Span::Text("Press ".to_string()), Span::Key("F".to_string()), Span::Text(" again".to_string())]);
        // As the player has them: the pad's buttons when a pad is in use, pictured
        let name = |c: &str| if c == "use" { "CROSS".to_string() } else { "DPAD UP".to_string() };
        assert_eq!(&text(&run.card_with(&[], &name).unwrap())[2..4], ["Press D-pad up again", "Then Cross"]);
        run.set_pad(Some(PadLabels::PlayStation));
        let card = run.card_with(&[], &name).unwrap();
        assert_eq!(&text(&card)[2..4], ["Press D-pad up again", "Then Cross"]);
        assert_eq!((&card.lines[2].spans[1], &card.lines[3].spans[1]), (&Span::Pad(Input::PadDUp), &Span::Pad(Input::PadA)));
        run.set_pad(None);
        // The checks, each with where it stands
        run.scene.checks = vec![("order hold".to_string(), Check::Pass), ("team_within 400 after 6".to_string(), Check::Fail), ("no_stuck".to_string(), Check::Pending)];
        run.scene.slow = Some("Slow: 41 fps, budget 60".to_string());
        let card = run.card(&[]).unwrap();
        let lines = text(&card);
        assert_eq!(&lines[4..10], ["", "Game checks", "order hold", "team within 400 after 6", "no stuck", "Slow: 41 fps, budget 60"]);
        assert_eq!(card.lines[5].right, [("1 of 3 met \u{b7} 1 failed".to_string(), Tone::CountBad)]);
        assert_eq!(card.lines[4..10].iter().map(|l| l.tone).collect::<Vec<_>>(), [Tone::Divider, Tone::Section, Tone::Good, Tone::Bad, Tone::Pending, Tone::Warn]);
        // And the records carry them
        run.scene.seed = Some(9);
        run.scene.perf = "median 8.0ms".to_string();
        run.command(Cmd::Fail, false);
        let effects = run.command(Cmd::Fail, false);
        let rec = effects.iter().find_map(|e| match e { Effect::Record(r) => Some(r.clone()), _ => None }).unwrap();
        assert_eq!((rec.seed, rec.checks.as_str(), rec.perf.as_str()), (Some(9), "order hold=pass;team_within 400 after 6=fail;no_stuck=pending", "median 8.0ms"));
    }

    #[test]
    fn the_pad_moves_the_keyboard_with_the_stick_and_the_dpad() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::PadDUp, true, false, true), Handled::Cmd(Cmd::Move(0, -1), true));
        assert_eq!(c.key(Input::PadLDown, true, false, true), Handled::Cmd(Cmd::Move(0, 1), true));
        assert_eq!(c.key(Input::PadLLeft, true, false, true), Handled::Cmd(Cmd::Move(-1, 0), true));
        assert_eq!(c.key(Input::PadLRight, true, false, true), Handled::Cmd(Cmd::Move(1, 0), true));
        assert_eq!(c.key(Input::PadX, true, false, true), Handled::Cmd(Cmd::NoteErase, true));
        assert_eq!(c.key(Input::PadY, true, false, true), Handled::Cmd(Cmd::Keys, true));
        assert_eq!(c.key(Input::PadDUp, true, true, true), Handled::Swallow, "a held button does not repeat");
    }

    #[test]
    fn the_lists_that_come_with_the_program_are_good() {
        for (name, text) in BUILTIN {
            let list = List::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            let found = lint(&list, &|_| true);
            assert!(found.is_empty(), "{name}: {found:?}");
            assert!(!list.tests.is_empty(), "{name}");
        }
    }

    #[test]
    fn every_list_in_the_test_runs_folder_comes_with_the_program() {
        let mut missing = Vec::new();
        for entry in std::fs::read_dir("test-runs").expect("test-runs/ is beside Cargo.toml").flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".toml") && !BUILTIN.iter().any(|(n, _)| *n == name) {
                missing.push(name);
            }
        }
        missing.sort();
        assert!(missing.is_empty(), "lists in test-runs/ that BUILTIN leaves out, so an installed rr never offers them: {missing:?}");
    }

    const V2: &str = r#"
id = "v2"
feature = "V2"
judge = "ears"

[[test]]
id = "head"
rev = 1
title = "Head"
check = ["Look"]
level = "rm05"
team = 2
steps = ["terrorists none", "pos 1,2,3 4", "wait 1"]
covers = ["src/grenade.rs", "src/render/**"]
hold = "waiting on art"
frame_tolerance = "1.5%"

[[test]]
id = "tail"
rev = 1
title = "Tail"
check = ["Look again"]
same_scene = "head"
judge = "none"

[[test]]
id = "plain"
rev = 1
title = "Plain"
check = ["Look"]
level = "rm05"
judge = "eyes"
free_play = true
"#;

    /// A one-card list with `extra` lines added to the card
    fn v2_with(extra: &str) -> String {
        format!("id = \"v\"\nfeature = \"V\"\n[[test]]\nid = \"a\"\nrev = 1\ntitle = \"A\"\ncheck = [\"x\"]\nlevel = \"rm05\"\nfree_play = true\n{extra}\n")
    }

    /// The list of `v2_with`, then a card `b` that shares scene `head`, with `extra` lines
    fn v2_follower(head: &str, extra: &str) -> String {
        format!("{}[[test]]\nid = \"b\"\nrev = 1\ntitle = \"B\"\ncheck = [\"x\"]\nsame_scene = \"{head}\"\n{extra}\n", v2_with(""))
    }

    fn v2_problems(text: &str) -> String {
        lint(&List::parse(text).unwrap(), &|_| true).join("\n")
    }

    #[test]
    fn the_v2_keys_are_read_with_their_defaults() {
        let l = list();
        let t = &l.tests[0];
        assert_eq!(t.judge, Judge::Eyes);
        assert!(t.covers.is_empty());
        assert_eq!((t.hold.as_deref(), t.same_scene.as_deref(), t.frame_tolerance), (None, None, None));
        let l = List::parse(V2).unwrap();
        let t = &l.tests[0];
        assert_eq!(t.covers, ["src/grenade.rs", "src/render/**"]);
        assert_eq!((t.hold.as_deref(), t.frame_tolerance), (Some("waiting on art"), Some(0.015)));
    }

    #[test]
    fn the_lists_judge_is_the_cards_default_and_the_card_wins() {
        let l = List::parse(V2).unwrap();
        assert_eq!(l.tests[0].judge, Judge::Ears);
        assert_eq!(l.tests[1].judge, Judge::None);
        assert_eq!(l.tests[2].judge, Judge::Eyes);
        assert!(List::parse(&V2.replace("judge = \"ears\"", "judge = \"nose\"")).is_err());
    }

    #[test]
    fn a_follower_takes_its_heads_scene() {
        let l = List::parse(V2).unwrap();
        let (head, tail) = (&l.tests[0], &l.tests[1]);
        assert_eq!(tail.same_scene.as_deref(), Some("head"));
        assert_eq!((&tail.level, tail.team, &tail.steps), (&head.level, head.team, &head.steps));
        assert_eq!((tail.difficulty, tail.seed_value()), (head.difficulty, head.seed_value()));
        assert_eq!((tail.title.as_str(), tail.check.as_slice()), ("Tail", ["Look again".to_string()].as_slice()));
        assert!(tail.expect.is_empty());
        assert_eq!(lint(&l, &|_| true), Vec::<String>::new());
    }

    #[test]
    fn the_lint_finds_bad_v2_keys() {
        assert_eq!(v2_problems(&v2_with("covers = [\"src/a.rs\"]")), "");
        for bad in ["", "/etc/x", "src/../x"] {
            assert!(v2_problems(&v2_with(&format!("covers = [\"{bad}\"]"))).contains("covers"), "{bad:?}");
        }
        assert!(v2_problems(&v2_with("hold = \"\"")).contains("hold is empty"));
        assert!(v2_problems(&v2_with("same_scene = \"nowhere\"")).contains("names no earlier test"));
        // a follower of a follower, and a head that comes later
        let text = format!("{}[[test]]\nid = \"c\"\nrev = 1\ntitle = \"C\"\ncheck = [\"x\"]\nsame_scene = \"b\"\n", v2_follower("a", ""));
        let found = v2_problems(&text);
        assert!(found.contains("c: same_scene b is itself a follower"), "{found}");
        assert!(!found.contains("b: same_scene"), "{found}");
        let found = v2_problems(&format!("{}[[test]]\nid = \"c\"\nrev = 1\ntitle = \"C\"\ncheck = [\"x\"]\nlevel = \"rm05\"\nfree_play = true\n", v2_follower("c", "")));
        assert!(found.contains("b: same_scene c names no earlier test"), "{found}");
        // a follower may not set the scene's keys
        for key in ["level = \"rm05\"", "difficulty = \"hard\"", "team = 1", "steps = [\"wait 1\"]", "expect = [\"no_stuck\"]", "free_play = true", "keep_level = true", "seed = 3", "terrorists = 4", "mission = \"x\"", "plan_teams = true", "hunt_uncapped = true", "hunt_safe_distance = 10"] {
            let found = v2_problems(&v2_follower("a", key));
            assert!(found.contains("a follower takes its scene from its head") && found.contains(key.split(' ').next().unwrap()), "{key}: {found}");
        }
        // a bad tolerance or judge does not parse; a share out of range is a lint line
        for bad in ["2", "1.5", "%", "-1%", "101%", "1.%", "x%"] {
            assert!(List::parse(&v2_with(&format!("frame_tolerance = \"{bad}\""))).is_err(), "{bad}");
        }
        let mut l = List::parse(&v2_with("frame_tolerance = \"100%\"")).unwrap();
        assert_eq!(lint(&l, &|_| true), Vec::<String>::new());
        l.tests[0].frame_tolerance = Some(1.5);
        assert!(lint(&l, &|_| true).join("\n").contains("frame_tolerance"));
        assert!(List::parse(&v2_with("judge = \"smell\"")).unwrap_err().contains("judge is eyes, ears or none"));
    }

    #[test]
    fn frame_tolerance_is_a_percent() {
        let l = List::parse(&v2_with("frame_tolerance = \"1.5%\"")).unwrap();
        assert_eq!(l.tests[0].frame_tolerance, Some(0.015));
        let l = List::parse(&v2_with("frame_tolerance = \"2%\"")).unwrap();
        assert_eq!(l.tests[0].frame_tolerance, Some(0.02));
        assert!(List::parse(&v2_with("frame_tolerance = \"2\"")).is_err());
    }

    // ---- a session: the order, shared scenes, the pack, freshness

    /// A list of cards, each an id and its lines past the title and check
    fn s_list(id: &str, cards: &[(&str, &str)]) -> List {
        let mut s = format!("id = \"{id}\"\nfeature = \"S {id}\"\n");
        for (t, extra) in cards {
            s.push_str(&format!("[[test]]\nid = \"{t}\"\nrev = 1\ntitle = \"T {t}\"\ncheck = [\"c\"]\n{extra}\n"));
        }
        List::parse(&s).unwrap()
    }

    #[test]
    fn rules_off_turns_a_rule_off_for_the_card_and_the_lint_refuses_an_unknown_one() {
        let l = s_list("r", &[("on", "level = \"rm05\""), ("off", "level = \"rm05\"\nrules_off = [\"fear_and_stealth\"]"), ("bad", "level = \"rm05\"\nrules_off = [\"gravity\"]")]);
        assert!(l.tests[0].rules_off.is_empty());
        assert_eq!(l.tests[1].rules_off, ["fear_and_stealth"]);
        let said: Vec<String> = lint(&l, &|_: &str| true).into_iter().filter(|m| m.contains("rules_off")).collect();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("r.bad: rules_off names \"gravity\""), "{said:?}");
        // Another rule is another game: the cards do not share a level
        assert_ne!(crate::testrun_order::setup_key(&l.tests[0]), crate::testrun_order::setup_key(&l.tests[1]));
    }

    fn en(list: &str, test: &str) -> Entry {
        Entry { list: list.to_string(), test: test.to_string() }
    }

    fn names(q: &[Entry]) -> Vec<String> {
        q.iter().map(|e| format!("{}/{}", e.list, e.test)).collect()
    }

    fn at_time(list: &str, test: &str, verdict: Verdict, time: &str) -> Record {
        Record { list: list.to_string(), time: time.to_string(), ..rec(test, 1, verdict) }
    }

    /// A head with an auto-check, two followers, and a card of the same setup
    fn shared() -> Run {
        let a = s_list("a", &[("h", "level = \"rm05\"\nsteps = [\"wait 1\"]\nexpect = [\"no_stuck\"]"), ("f1", "same_scene = \"h\""), ("f2", "same_scene = \"h\""), ("x", "level = \"rm05\"\nsteps = [\"wait 1\"]")]);
        Run::new(vec![a], vec![en("a", "h"), en("a", "f1"), en("a", "f2"), en("a", "x")], 0, "b", 0)
    }

    #[test]
    fn the_queue_is_ordered_by_level_and_drops_held_cards() {
        let a = s_list("a", &[("a1", "level = \"rm05\""), ("a2", "level = \"cl01\""), ("a3", "level = \"rm05\"\nhold = \"new art\"")]);
        let b = s_list("b", &[("b1", "level = \"rm05\""), ("b2", "level = \"cl01\"")]);
        assert_eq!(names(&queue(&[a, b], &|_| Vec::new())), ["a/a1", "b/b1", "a/a2", "b/b2"]);
    }

    #[test]
    fn keep_level_on_a_lists_first_card_carries_nothing() {
        let card = |id: &str| format!("[[test]]\nid = \"{id}\"\nrev = 1\ntitle = \"A card\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nkeep_level = true\nfree_play = true\n");
        let l = List::parse(&format!("id = \"a\"\nfeature = \"A list\"\n{}{}", card("first"), card("second"))).unwrap();
        // The second carries on the first; the first has nothing in its list to carry on
        assert_eq!(lint(&l, &|_| true), ["a.first: keep_level on a list's first card carries nothing (no card before it in its list): drop it"]);
    }

    #[test]
    fn a_card_that_carries_on_a_held_card_is_held() {
        let a = s_list("a", &[("h", "level = \"rm05\"\nhold = \"broken\""), ("k", "level = \"rm05\"\nkeep_level = true"), ("f", "same_scene = \"h\""), ("x", "level = \"rm05\"")]);
        assert_eq!(names(&queue(std::slice::from_ref(&a), &|_| Vec::new())), ["a/x"]);
        // A held card that passed is pulled back in by a card that carries on it, and still holds it
        let passed = |_: &str| vec![at_time("a", "h", Verdict::Pass, "20261208-000000")];
        assert_eq!(names(&queue(&[a], &passed)), ["a/x"]);
    }

    #[test]
    fn a_follower_after_a_follower_is_the_same_scene() {
        let run = shared();
        let t = |i: &str| run.lists[0].test(i).unwrap().clone();
        assert_eq!(crate::testrun_order::follow(&t("f1"), &t("f2")), crate::testrun_order::Follow::SameScene);
    }

    #[test]
    fn a_follower_is_shown_on_its_heads_scene_without_staging() {
        let mut run = shared();
        run.ready();
        run.scene.checks = vec![("no_stuck".to_string(), Check::Pass)];
        let e = run.command(Cmd::Pass, false);
        assert!(e.iter().all(|e| !matches!(e, Effect::Stage(_))), "{e:?}");
        assert!(e.contains(&Effect::Share(1)), "{e:?}");
        assert_eq!((run.at, &run.phase), (1, &Phase::Showing));
        assert!(run.scene.checks.is_empty(), "only the head carries the scene's auto-checks");
        let card = run.card(&[]).unwrap();
        assert_eq!(card.lines[0].text, "T f1");
        // The second follower too, then a card of the same setup is staged again
        let e = run.command(Cmd::Pass, false);
        assert_eq!((run.at, &run.phase, e.contains(&Effect::Share(2))), (2, &Phase::Showing, true));
        let e = run.command(Cmd::Skip, false);
        assert!(e.contains(&Effect::Stage(3)), "{e:?}");
        // A head whose scene could not be staged leaves its follower to be staged
        let mut run = shared();
        run.failed("no floor", 0.0);
        assert_eq!(run.any_key(), [Effect::Stage(1)]);
        // and so does a head skipped while it was being set up
        let mut run = shared();
        assert!(run.command(Cmd::Skip, false).contains(&Effect::Stage(1)));
    }

    #[test]
    fn a_pending_note_goes_on_the_heads_verdict_when_a_follower_is_next() {
        let mut run = shared();
        run.ready();
        run.command(Cmd::Note, false);
        for ch in "dark".chars() {
            run.typed(ch);
        }
        run.command(Cmd::NoteSave { pad: false }, false);
        assert!(run.pending.is_some());
        let r = full(&run.command(Cmd::Pass, false));
        assert_eq!((r.len(), r[0].test.as_str(), r[0].note.as_str()), (1, "h", "dark"));
        assert!(run.pending.is_none(), "the follower starts clean");
        assert_eq!((run.at, &run.phase), (1, &Phase::Showing));
        let r = full(&run.command(Cmd::Pass, false));
        assert_eq!((r[0].test.as_str(), r[0].note.as_str()), ("f1", ""));
    }

    #[test]
    fn a_same_setup_card_restages_without_a_reload() {
        let a = s_list("a", &[("one", "level = \"rm05\"\nsteps = [\"terrorists none\", \"pos 1,2,3 0\"]"), ("two", "level = \"rm05\"\nsteps = [\"terrorists none\", \"pos 4,5,6 90\"]")]);
        assert_eq!(crate::testrun_order::follow(&a.tests[0], &a.tests[1]), crate::testrun_order::Follow::Reset);
        let mut run = Run::new(vec![a], vec![en("a", "one"), en("a", "two")], 0, "b", 0);
        run.ready();
        let e = run.command(Cmd::Pass, false);
        assert!(e.contains(&Effect::Stage(1)) && !e.contains(&Effect::Share(1)), "{e:?}");
    }

    #[test]
    fn one_summary_ends_the_session() {
        let mut run = two_lists();
        run.auto = vec![en("ai-teammates", "auto-one")];
        run.held = 2;
        run.ready();
        assert!(run.command(Cmd::Pass, false).contains(&Effect::Stage(1)));
        run.ready();
        // The next card is of another list: no summary between lists
        assert!(run.command(Cmd::Skip, false).contains(&Effect::Stage(2)));
        assert_eq!((run.at, &run.phase), (2, &Phase::SettingUp));
        run.ready();
        assert!(run.command(Cmd::Pass, false).iter().all(|e| !matches!(e, Effect::Stage(_))));
        assert_eq!(run.phase, Phase::Summary);
        // The same test id in two lists counts once in each
        let records = vec![rec("follow", 1, Verdict::Pass), rec("stairs", 2, Verdict::Skip), at_time("other", "follow", Verdict::Pass, "20261208-000000")];
        let card = run.card(&records).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        let all = text.join(" ");
        assert_eq!(text[0], "Test run done");
        assert_eq!(text[1], "Pass 2 \u{b7} Fail 0 \u{b7} Skip 1 \u{b7} Notes 0");
        assert!(all.contains("Auto-passed 1: open the picker's Auto filter to play one"), "{text:?}");
        assert!(all.contains("Held 2 for the coordinator"), "{text:?}");
        assert!(text.contains(&"Enter: close the game and end the session"), "{text:?}");
        assert!(text.iter().all(|t| t.chars().all(crate::card_font::design_has)), "{text:?}");
        assert!(run.any_key().is_empty());
        assert!(!run.on());
        // Nothing auto-passed or held: no lines for them
        let mut run = two_lists();
        run.preview("summary");
        run.at = run.queue.len();
        let all: Vec<String> = run.card(&[]).unwrap().lines.into_iter().map(|l| l.text).collect();
        assert!(!all.iter().any(|t| t.contains("Auto-passed") || t.contains("Held")), "{all:?}");
    }

    const PACK: &str = "# pack abc123 20261208-120000\nserve a/x new\nserve a/y changed\nserve a/z recheck\nauto a/w\nheld a/q stale: covered code changed after the card\n";

    #[test]
    fn a_pack_is_read_and_a_bad_line_says_where() {
        let p = read_pack(PACK).unwrap();
        assert_eq!((p.build.as_str(), p.made.as_str()), ("abc123", "20261208-120000"));
        let words: Vec<(String, &str)> = p.serve.iter().map(|(e, w)| (format!("{}/{}", e.list, e.test), w.as_str())).collect();
        assert_eq!(words, [("a/x".to_string(), "new"), ("a/y".to_string(), "changed"), ("a/z".to_string(), "recheck")]);
        assert_eq!(p.auto, [en("a", "w")]);
        assert_eq!(p.held, [(en("a", "q"), "stale: covered code changed after the card".to_string())]);
        for (text, want) in [("serve a/x new\n", "line 1"), ("# pack b s\nserve a/x fresh\n", "line 2"), ("# pack b s\n\nserve ax new\n", "line 3"), ("# pack b s\nplay a/x\n", "line 2"), ("", "line 1"), ("# pack b\n", "line 1")] {
            let e = read_pack(text).unwrap_err();
            assert!(e.contains(want), "{text:?}: {e}");
        }
    }

    #[test]
    fn a_pack_resumes_after_the_cards_answered_since_it_was_made() {
        let a = s_list("a", &[("x", "level = \"rm05\""), ("y", "level = \"rm05\""), ("z", "level = \"cl01\""), ("w", "level = \"rm05\""), ("q", "level = \"rm05\""), ("k", "level = \"rm05\"\nkeep_level = true"), ("v", "level = \"rm05\"")]);
        let text = format!("{PACK}serve a/k new\nserve a/v new\n");
        let p = read_pack(&text).unwrap();
        let records = |_: &str| vec![
            // answered since: a pass after the pack was made
            at_time("a", "x", Verdict::Pass, "20261208-130000"),
            // a note is not an answer
            at_time("a", "y", Verdict::Note, "20261208-130000"),
            // a fail before the pack was made is not an answer to it
            at_time("a", "z", Verdict::Fail, "20261208-110000"),
            // the auto pass the pack's tool wrote when it made the pack
            Record { by: Some("auto".to_string()), ..at_time("a", "v", Verdict::Pass, "20261208-120000") },
        ];
        // k carries on q, which the pack holds: it is held too
        assert_eq!(names(&pack_queue(&p, &[a], &records)), ["a/y", "a/v", "a/z"]);
    }

    #[test]
    fn a_reloaded_session_keeps_the_packs_words_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = s_list("a", &[("x", "level = \"rm05\""), ("y", "level = \"rm05\""), ("w", "level = \"rm05\""), ("z", "level = \"rm05\""),
            ("q", "level = \"rm05\"\nseed = 1\nhold = \"broken\""), ("k", "level = \"rm05\"\nseed = 1\nkeep_level = true")]);
        let lists = [a];
        std::fs::create_dir_all(root.join("test-runs")).unwrap();
        std::fs::write(pack_file(root), "# pack B 20261208-120000\nserve a/x new\nserve a/y changed\nauto a/w\nheld a/z stale\n").unwrap();
        let first = plan_session(&lists, root, false, "B");
        assert_eq!((names(&first.queue), first.held, first.said.is_none()), (vec!["a/x".to_string(), "a/y".to_string()], 1, true));
        // x is answered, then the game starts again for the next level: the same pack, the same count
        append_record(&results_file(root, "a"), &at_time("a", "x", Verdict::Pass, "20261208-130000")).unwrap();
        let again = plan_session(&lists, root, false, "B");
        assert_eq!((names(&again.queue), again.held, &again.pack), (vec!["a/y".to_string()], 1, &first.pack));
        let mut run = Run::new(lists.to_vec(), vec![en("a", "x"), en("a", "y")], 1, "B", 0);
        run.take_session(&again);
        run.ready();
        assert_eq!(run.card(&[]).unwrap().lines[1].right[0], ("Changed since your pass".to_string(), Tone::Changed));
        run.command(Cmd::Pass, false);
        let all: Vec<String> = run.card(&[]).unwrap().lines.into_iter().map(|l| l.text).collect();
        let all = all.join(" ");
        assert!(all.contains("Auto-passed 1:") && all.contains("Held 1 for the coordinator"), "{all}");
        // Another build's pack, or a list named: every pending card, the holds counted from the lists
        let other = plan_session(&lists, root, false, "C");
        assert_eq!((other.pack.is_none(), other.said.as_deref(), other.held), (true, Some("the pack is for build B: playing every list's pending cards"), 2));
        let named = plan_session(&lists, root, true, "B");
        assert_eq!((named.pack.is_none(), named.said.is_none(), names(&named.queue)), (true, true, vec!["a/y".to_string(), "a/w".to_string(), "a/z".to_string()]));
    }

    #[test]
    fn a_fail_stays_failed_until_the_pack_says_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let a = s_list("a", &[("x", "level = \"rm05\""), ("y", "level = \"rm05\""), ("z", "level = \"rm05\"\nhold = \"broken\"")]);
        let lists = [a];
        append_record(&results_file(root, "a"), &at_time("a", "x", Verdict::Fail, "20261208-130000")).unwrap();
        // Without a pack the failed card is not served, and is counted as held
        let plan = plan_session(&lists, root, false, "B");
        assert_eq!((names(&plan.queue), plan.held, plan.failed), (vec!["a/y".to_string()], 2, 1));
        let records = |id: &str| read_records(&results_file(root, id));
        assert_eq!(names(&failed_waiting(&lists, &records)), ["a/x"]);
        assert_eq!(FAILED_WAITING, "failed; waiting for a fix");
        // A fail at an older rev is not a fail of this one
        let mut again = lists.clone();
        again[0].tests[0].rev = 2;
        assert_eq!(names(&pending_entries(&again, &records)), ["a/x", "a/y", "a/z"]);
        // The summary says why
        let mut run = Run::new(lists.to_vec(), vec![en("a", "y")], 1, "B", 0);
        run.take_session(&plan);
        run.preview("summary");
        run.at = run.queue.len();
        let text: Vec<String> = run.card(&[]).unwrap().lines.into_iter().map(|l| l.text).collect();
        assert!(text.contains(&"1 of them: failed; waiting for a fix".to_string()), "{text:?}");
    }

    #[test]
    fn a_held_follower_does_not_bring_in_its_passed_predecessor() {
        let a = s_list("a", &[("off", "level = \"rm05\"\nsteps = [\"wait 1\"]"), ("on", "level = \"rm05\"\nkeep_level = true\nhold = \"broken\""), ("z", "level = \"cl01\"")]);
        // off passed, on is pending and held: nothing of the pair is served
        let passed = |_: &str| vec![at_time("a", "off", Verdict::Pass, "20261208-000000")];
        let (queue, out) = session(std::slice::from_ref(&a), &pending_entries(std::slice::from_ref(&a), &passed), &|_| false);
        assert_eq!(names(&queue), ["a/z"]);
        assert_eq!(names(&out), ["a/on"]);
        // A follower that is not held still pulls its passed predecessor in
        let b = s_list("a", &[("off", "level = \"rm05\"\nsteps = [\"wait 1\"]"), ("on", "level = \"rm05\"\nkeep_level = true")]);
        assert_eq!(names(&queue_of(&b, &passed)), ["a/off", "a/on"]);
        // and a pending predecessor is served
        assert_eq!(names(&queue_of(&b, &|_| Vec::new())), ["a/off", "a/on"]);
    }

    fn queue_of(l: &List, records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
        queue(std::slice::from_ref(l), records)
    }

    #[test]
    fn a_hold_added_while_the_game_runs_skips_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.toml");
        let text = |extra: &str| format!("id = \"a\"\nfeature = \"A\"\n[[test]]\nid = \"one\"\nrev = 1\ntitle = \"One\"\ncheck = [\"c\"]\nlevel = \"rm05\"\n[[test]]\nid = \"two\"\nrev = 1\ntitle = \"Two\"\ncheck = [\"c\"]\nlevel = \"rm05\"\n{extra}[[test]]\nid = \"three\"\nrev = 1\ntitle = \"Three\"\ncheck = [\"c\"]\nlevel = \"rm05\"\n");
        std::fs::write(&file, text("")).unwrap();
        let src = dir.path().display().to_string();
        let lists = load_lists(Some(&src)).unwrap();
        let mut run = Run::new(lists, vec![en("a", "one"), en("a", "two"), en("a", "three")], 0, "b", 0);
        run.files = list_paths(Some(&src));
        run.ready();
        // While card one is up, two is held in the file
        std::fs::write(&file, text("hold = \"broken\"\n")).unwrap();
        let e = run.command(Cmd::Skip, false);
        assert_eq!(run.at, 2, "{e:?}");
        assert!(e.contains(&Effect::Stage(2)), "{e:?}");
        // A file that does not read changes nothing
        std::fs::write(&file, text("")).unwrap();
        let mut run = Run::new(load_lists(Some(&src)).unwrap(), vec![en("a", "one"), en("a", "two"), en("a", "three")], 0, "b", 0);
        run.files = list_paths(Some(&src));
        std::fs::write(&file, "id = [").unwrap();
        run.ready();
        run.command(Cmd::Skip, false);
        assert_eq!(run.at, 1);
        // The same without a hold on disk: the next card is staged
        std::fs::write(&file, text("")).unwrap();
        let mut run = Run::new(load_lists(Some(&src)).unwrap(), vec![en("a", "one"), en("a", "two")], 0, "b", 0);
        run.files = list_paths(Some(&src));
        run.ready();
        run.command(Cmd::Skip, false);
        assert_eq!(run.at, 1);
    }

    #[test]
    fn a_broken_list_is_left_out_and_a_card_says_which() {
        let dir = tempfile::tempdir().unwrap();
        let good = "id = \"good\"\nfeature = \"G\"\n[[test]]\nid = \"t\"\nrev = 1\ntitle = \"Walk\"\ncheck = [\"c\"]\nlevel = \"rm05\"\nfree_play = true\n";
        std::fs::write(dir.path().join("good.toml"), good).unwrap();
        std::fs::write(dir.path().join("torn.toml"), "id = [").unwrap();
        std::fs::write(dir.path().join("worse.toml"), good.replace("good", "worse").replace("check = [\"c\"]", "check = []")).unwrap();
        let src = dir.path().display().to_string();
        let (lists, mut broken) = load_lists_split(Some(&src)).unwrap();
        assert_eq!((lists.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), broken.len(), broken[0].list.as_str()), (vec!["good", "worse"], 1, "torn"));
        let (lists, linted) = lint_split(lists, &|_| true);
        assert!(!linted.iter().any(|b| b.list == "good"), "{linted:?}");
        assert_eq!(lists.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["good"]);
        assert_eq!(linted.len(), 1);
        assert_eq!(linted[0].list, "worse");
        assert!(linted[0].error.starts_with("worse.t: "), "{}", linted[0].error);
        broken.extend(linted);
        // The card names the first list and its error, and says how to go on
        let card = broken_card(&broken, None);
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text[0], "Some test lists are broken");
        assert!(text[1].starts_with("List torn: "), "{text:?}");
        assert!(text.contains(&"and 1 more") && text.contains(&"Skip, or any key, goes on"), "{text:?}");
        assert!(text.iter().all(|t| t.chars().all(crate::card_font::design_has)), "{text:?}");
        assert_eq!(broken_card(&broken[..1], None).lines[0].text, "A test list is broken");
        // It shows over the session, ahead of the first card, and a key clears it
        let mut run = Run::new(lists, vec![en("good", "t")], 0, "b", 0);
        run.broken = broken;
        assert_eq!(run.card(&[]).unwrap().lines[0].text, "Some test lists are broken");
        let mut control = Control::default();
        assert_eq!(run.key(&mut control, Input::Kp5, true, false).0, Handled::Swallow);
        assert_eq!(run.card(&[]).unwrap().lines[0].text, "Walk");
        // Every list broken: the session is the card, not an exit; a key ends it
        let mut run = Run::new(Vec::new(), Vec::new(), 0, "b", 0);
        run.broken = vec![Broken { list: "torn".to_string(), error: "x".to_string() }];
        assert!(run.on() && run.card(&[]).is_some());
        run.key(&mut control, Input::Kp5, true, false);
        assert!(!run.on());
    }

    #[test]
    fn a_mark_is_said_on_the_card_for_three_seconds() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let m = MarkSay::made("0145-ai-teammates-follow", t0);
        assert_eq!((m.line().text.as_str(), m.line().tone), ("Marked 0145", Tone::Good));
        assert!(!m.expired(t0) && !m.expired(t0 + Duration::from_millis(2900)));
        assert!(m.expired(t0 + Duration::from_secs(3)));
        let f = MarkSay::failed("no space left", t0);
        assert_eq!((f.line().text.as_str(), f.line().tone), ("Mark failed: no space left", Tone::Warn));
        assert!(f.text.chars().all(crate::card_font::design_has));
    }

    #[test]
    fn a_passed_predecessor_is_staged_with_no_verdict_asked() {
        let a = s_list("a", &[("off", "level = \"rm05\"\nsteps = [\"wait 1\"]"), ("on", "level = \"rm05\"\nkeep_level = true"), ("z", "level = \"cl01\"")]);
        let lists = std::slice::from_ref(&a);
        let passed = |_: &str| vec![at_time("a", "off", Verdict::Pass, "20261208-000000")];
        let (queue, _, setup) = session_full(lists, &pending_entries(lists, &passed), &|_| false);
        assert_eq!((names(&queue), names(&setup)), (vec!["a/off".to_string(), "a/on".to_string(), "a/z".to_string()], vec!["a/off".to_string()]));
        let mut run = Run::new(lists.to_vec(), queue, 0, "b", 0);
        run.setup = setup;
        // The staged card goes on at once to the one that carries on it, and asks nothing
        let e = run.ready();
        assert!(e.contains(&Effect::Stage(1)) && full(&e).is_empty(), "{e:?}");
        assert_eq!(run.at, 1);
        // A skip during its setup is not the tester's skip either
        let mut run = Run::new(lists.to_vec(), vec![en("a", "off"), en("a", "on")], 0, "b", 0);
        run.setup = vec![en("a", "off")];
        let e = run.command(Cmd::Skip, false);
        assert!(full(&e).is_empty() && e.contains(&Effect::Stage(1)), "{e:?}");
        // The summary and the card's count leave it out
        let mut run = Run::new(lists.to_vec(), vec![en("a", "off"), en("a", "on")], 1, "b", 0);
        run.setup = vec![en("a", "off")];
        run.ready();
        assert!(run.card(&[]).unwrap().lines[1].text.contains("1 of 1"), "{:?}", run.card(&[]).unwrap().lines[1].text);
    }

    #[test]
    fn a_restart_word_keeps_its_staging_cards_and_drops_what_was_answered_since() {
        let a = s_list("a", &[("off", "level = \"rm05\"\nsteps = [\"wait 1\"]"), ("on", "level = \"rm05\"\nkeep_level = true"), ("x", "level = \"cl01\""), ("y", "level = \"cl01\"")]);
        let queue = vec![en("a", "x"), en("a", "off"), en("a", "on"), en("a", "y"), en("zz", "gone")];
        let word = queue_word_with(&queue, 0, &[en("a", "off")]);
        assert_eq!(word, "a/x,~a/off,a/on,a/y,zz/gone@0");
        assert_eq!(parse_queue_word(&word), Some((queue.clone(), 0)));
        assert_eq!(parse_queue_setup(&word), [en("a", "off")]);
        // Another game answered on and y; the list lost zz/gone: the staging card nothing needs goes too
        let answered = |_: &str| vec![at_time("a", "on", Verdict::Pass, "20261208-130000"), at_time("a", "y", Verdict::Fail, "20261208-130000")];
        assert_eq!(names(&refresh_queue(std::slice::from_ref(&a), queue.clone(), 0, &[en("a", "off")], &answered)), ["a/x"]);
        // Nothing answered: all stay but the card no list has
        assert_eq!(names(&refresh_queue(std::slice::from_ref(&a), queue.clone(), 0, &[en("a", "off")], &|_| Vec::new())), ["a/x", "a/off", "a/on", "a/y"]);
        // The card to stage now stays even when answered (a redo)
        assert_eq!(names(&refresh_queue(std::slice::from_ref(&a), queue, 3, &[], &answered)), ["a/x", "a/off", "a/on", "a/y"]);
    }

    #[test]
    fn a_damaged_results_line_is_reported_and_keeps_its_verdict_when_it_can() {
        let good = at_time("a", "x", Verdict::Fail, "20261208-130000").to_line();
        let torn = at_time("a", "y", Verdict::Pass, "20261208-130000").to_line();
        let torn = &torn[..torn.len() - 12];
        let text = format!("{good}\n{torn}\nnot json at all\n\n");
        let report = damage_report("a", &text);
        assert_eq!(report, ["results a: line 2 is damaged; its verdict is kept", "results a: line 3 is damaged; it could not be read and is left out"]);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.jsonl");
        std::fs::write(&file, &text).unwrap();
        let records = read_records(&file);
        assert_eq!(records.iter().map(|r| (r.test.as_str(), r.verdict)).collect::<Vec<_>>(), [("x", Verdict::Fail), ("y", Verdict::Pass)]);
        // so a card whose pass line is torn is not asked again
        let l = s_list("a", &[("y", "level = \"rm05\"")]);
        assert!(pending_entries(&[l], &|_| records.clone()).is_empty());
    }

    #[test]
    fn a_pack_answer_at_another_rev_is_not_an_answer_and_an_unknown_card_is_held() {
        let mut l = s_list("a", &[("x", "level = \"rm05\""), ("y", "level = \"rm05\"")]);
        l.tests[0].rev = 2;
        let p = read_pack("# pack B 20261208-120000\nserve a/x new\nserve a/y new\nserve a/gone new\nserve nolist/q new\n").unwrap();
        // an answer to x at rev 1 after the pack was made: x is at rev 2 now, so it is still served
        let records = |_: &str| vec![at_time("a", "x", Verdict::Pass, "20261208-130000")];
        let (queue, out) = pack_session(&p, std::slice::from_ref(&l), &records);
        assert_eq!(names(&queue), ["a/x", "a/y"]);
        assert_eq!(names(&out), ["a/gone", "nolist/q"]);
    }

    #[test]
    fn a_folder_that_lacks_a_builtin_list_says_so() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("elite.toml"), "").unwrap();
        let src = dir.path().display().to_string();
        let missing = missing_builtin(Some(&src));
        assert!(missing.contains(&"ai-teammates.toml".to_string()) && !missing.contains(&"elite.toml".to_string()), "{missing:?}");
    }

    #[test]
    fn a_pack_of_another_build_is_not_played() {
        assert_eq!(pack_for(None, "abc123"), Ok(None));
        assert_eq!(pack_for(Some(PACK), "abc123").unwrap().unwrap().build, "abc123");
        assert_eq!(pack_for(Some(PACK), "def456"), Err("the pack is for build abc123: playing every list's pending cards".to_string()));
        assert!(pack_for(Some("serve a/x new\n"), "abc123").unwrap_err().contains("line 1"));
    }

    #[test]
    fn the_head_says_how_fresh_the_card_is() {
        let l = list();
        let t = &l.tests[0];
        assert_eq!(freshness(t, &[], None), Some("new"));
        assert_eq!(freshness(t, &[rec("follow", 1, Verdict::Fail)], None), Some("re-check after a fix"));
        assert_eq!(freshness(t, &[rec("follow", 1, Verdict::Fail), rec("follow", 1, Verdict::Note)], None), Some("re-check after a fix"));
        assert_eq!(freshness(t, &[rec("follow", 1, Verdict::Pass)], None), None);
        assert_eq!(freshness(t, &[rec("follow", 1, Verdict::Skip)], None), None);
        assert_eq!(freshness(t, &[rec("follow", 0, Verdict::Pass)], None), Some("new"), "a pass at an older rev is not a verdict at this one");
        assert_eq!(freshness(t, &[], Some("new")), Some("new"));
        assert_eq!(freshness(t, &[], Some("changed")), Some("changed since you passed it"));
        assert_eq!(freshness(t, &[], Some("recheck")), Some("re-check after a fix"));
        // A badge at the right of the meta line, before the judge's
        let mut run = two_lists();
        run.ready();
        let badge = |run: &Run, records: &[Record]| {
            let card = run.card(records).unwrap();
            assert_eq!((card.lines[1].text.as_str(), card.lines[1].tone), ("AI teammates \u{b7} 1 of 2 \u{b7} rm05", Tone::Head));
            card.lines[1].right.iter().find(|(_, t)| *t != Tone::Judge).cloned()
        };
        assert_eq!(badge(&run, &[]), Some(("New".to_string(), Tone::New)));
        assert_eq!(badge(&run, &[rec("follow", 1, Verdict::Fail)]), Some(("Re-check after fix".to_string(), Tone::Recheck)));
        assert_eq!(badge(&run, &[rec("follow", 1, Verdict::Pass)]), None);
        // A record of another list with the same test id says nothing of this one
        assert_eq!(badge(&run, &[at_time("other", "follow", Verdict::Pass, "x")]), Some(("New".to_string(), Tone::New)));
        // The pack's word wins
        run.fresh = vec![(en("ai-teammates", "follow"), "changed".to_string())];
        assert_eq!(badge(&run, &[rec("follow", 1, Verdict::Pass)]), Some(("Changed since your pass".to_string(), Tone::Changed)));
    }

    // ---- the picker ----

    /// Two lists of two cards each, the first card showing, and the picker's cards ready
    fn picking() -> Run {
        let mut run = two_lists();
        run.picks = pick_items(&run.lists, &|_| Vec::new(), &[], &[]);
        run.ready();
        run
    }

    fn picker(run: &Run) -> &crate::testrun_picker::Picker {
        match &run.phase {
            Phase::Picker(p) => p,
            other => panic!("not picking: {other:?}"),
        }
    }

    #[test]
    fn the_picker_opens_from_the_card_and_closes_back() {
        let mut run = picking();
        let mut c = Control::default();
        assert!(ctrl(&mut run, &mut c, Input::Kp0).is_empty());
        assert_eq!(picker(&run).shown().len(), 4);
        assert!(run.boxed() && !run.note_open());
        // the digit NumPad 0 types is not a search
        assert!(run.typed_with(&mut c, '0') && picker(&run).search.is_empty());
        // the game's keys and the verdict keys do nothing while it is open
        assert_eq!(run.key(&mut c, Input::W, true, false).0, Handled::Swallow);
        assert!(ctrl(&mut run, &mut c, Input::Kp7).is_empty());
        assert!(matches!(run.phase, Phase::Picker(_)));
        assert!(press(&mut run, &mut c, Input::Escape).is_empty());
        assert_eq!((&run.phase, run.at), (&Phase::Showing, 0));
        // the same key closes it again
        ctrl(&mut run, &mut c, Input::Kp0);
        ctrl(&mut run, &mut c, Input::Kp0);
        assert_eq!(run.phase, Phase::Showing);
        // it opens from the summary too, and goes back to it
        run.phase = Phase::Summary;
        ctrl(&mut run, &mut c, Input::Kp0);
        assert!(matches!(run.phase, Phase::Picker(_)));
        press(&mut run, &mut c, Input::Escape);
        assert_eq!(run.phase, Phase::Summary);
        // not while the scene is being set up
        run.phase = Phase::SettingUp;
        ctrl(&mut run, &mut c, Input::Kp0);
        assert_eq!(run.phase, Phase::SettingUp);
    }

    #[test]
    fn enter_jumps_to_the_chosen_card() {
        let mut run = picking();
        let mut c = Control::default();
        ctrl(&mut run, &mut c, Input::Kp0);
        run.typed_with(&mut c, '0');
        typing(&mut run, &mut c, "other stairs");
        assert_eq!(picker(&run).chosen(), Some(&en("other", "stairs")));
        // a card that is not in the queue is put where the run is now
        let e = press(&mut run, &mut c, Input::Enter);
        assert_eq!(e, [Effect::Stage(0)]);
        assert_eq!((run.at, &run.phase), (0, &Phase::SettingUp));
        assert_eq!(run.queue, [en("other", "stairs"), en("ai-teammates", "follow"), en("ai-teammates", "stairs"), en("other", "follow")]);
        // a card later in the queue moves up to where the run is now
        run.ready();
        assert_eq!(run.jump(&en("other", "follow")), [Effect::Stage(0)]);
        assert_eq!(run.queue, [en("other", "follow"), en("other", "stairs"), en("ai-teammates", "follow"), en("ai-teammates", "stairs")]);
        // a card already played is played again from there, and the queue keeps its order
        run.at = 2;
        run.ready();
        assert_eq!(run.jump(&en("other", "stairs")), [Effect::Stage(1)]);
        assert_eq!((run.at, run.queue.len()), (1, 4));
        // a card no list has is not a place to go
        assert!(run.jump(&en("nowhere", "x")).is_empty());
        assert_eq!(run.at, 1);
    }

    #[test]
    fn a_note_kept_on_the_card_is_written_when_the_run_jumps() {
        let mut run = picking();
        run.pending = Some(NoteBox { text: "dark".to_string(), ..NoteBox::default() });
        let e = run.jump(&en("other", "stairs"));
        let notes = full(&e);
        assert_eq!((notes.len(), notes[0].verdict, notes[0].note.as_str()), (1, Verdict::Note, "dark"));
        assert!(e.contains(&Effect::Stage(0)) && run.pending.is_none());
    }

    #[test]
    fn the_pad_picks_in_card_mode() {
        let mut run = picking();
        let mut c = Control::default();
        // outside card mode the pad is the game's
        assert_eq!(run.key(&mut c, Input::PadLb, true, false).0, Handled::Pass);
        card_mode(&mut run, &mut c);
        press(&mut run, &mut c, Input::PadLb);
        assert!(matches!(run.phase, Phase::Picker(_)));
        // the d-pad and the stick move
        press(&mut run, &mut c, Input::PadDDown);
        press(&mut run, &mut c, Input::PadLDown);
        assert_eq!(picker(&run).at, 2);
        press(&mut run, &mut c, Input::PadDUp);
        press(&mut run, &mut c, Input::PadDUp);
        assert_eq!(picker(&run).at, 0);
        // the bumpers change the filter, and nothing failed yet
        press(&mut run, &mut c, Input::PadRb);
        assert_eq!((picker(&run).filter, picker(&run).shown().len()), (crate::testrun_picker::Filter::Failed, 0));
        assert!(press(&mut run, &mut c, Input::PadA).is_empty(), "A with no card chosen does nothing");
        assert!(matches!(run.phase, Phase::Picker(_)));
        press(&mut run, &mut c, Input::PadLb);
        assert_eq!(picker(&run).filter, crate::testrun_picker::Filter::All);
        // B closes it, and the pad stays in card mode
        press(&mut run, &mut c, Input::PadB);
        assert_eq!(run.phase, Phase::Showing);
        assert!(c.card_mode);
        // A jumps to the chosen card, which ends card mode as a verdict does
        press(&mut run, &mut c, Input::PadLb);
        press(&mut run, &mut c, Input::PadDDown);
        press(&mut run, &mut c, Input::PadDDown);
        let e = press(&mut run, &mut c, Input::PadA);
        assert_eq!(e, [Effect::Stage(0)]);
        assert_eq!((run.queue[0].clone(), run.phase.clone()), (en("other", "follow"), Phase::SettingUp));
        assert!(!c.card_mode);
    }

    #[test]
    fn typed_letters_search_in_the_picker() {
        let mut run = picking();
        let mut c = Control::default();
        // nothing is typed into a card that has no picker
        assert!(!run.typed_with(&mut c, 's'));
        ctrl(&mut run, &mut c, Input::Kp0);
        run.typed_with(&mut c, '0');
        assert!(run.typed_with(&mut c, 'S'));
        typing(&mut run, &mut c, "tairs");
        assert_eq!((picker(&run).search.as_str(), picker(&run).shown().len()), ("Stairs", 2));
        // a control character is not a search, and Backspace erases
        assert!(run.typed_with(&mut c, '\t'));
        assert_eq!(picker(&run).search, "Stairs");
        press(&mut run, &mut c, Input::Backspace);
        assert_eq!(picker(&run).search, "Stair");
        // Tab goes on through the filters, Shift+Tab back
        press(&mut run, &mut c, Input::Tab);
        assert_eq!(picker(&run).filter, crate::testrun_picker::Filter::Failed);
        run.key(&mut c, Input::LeftShift, true, false);
        press(&mut run, &mut c, Input::Tab);
        run.key(&mut c, Input::LeftShift, false, false);
        assert_eq!(picker(&run).filter, crate::testrun_picker::Filter::All);
        // the arrows and the pages move
        press(&mut run, &mut c, Input::DownArrow);
        assert_eq!(picker(&run).at, 1);
        press(&mut run, &mut c, Input::PageDown);
        assert_eq!(picker(&run).at, 1, "the last of two cards");
        press(&mut run, &mut c, Input::PageUp);
        press(&mut run, &mut c, Input::UpArrow);
        assert_eq!(picker(&run).at, 0);
    }

    #[test]
    fn the_auto_filter_pulls_back_an_auto_passed_card() {
        let mut run = two_lists();
        run.queue = vec![en("ai-teammates", "follow")];
        run.auto = vec![en("ai-teammates", "stairs")];
        run.picks = pick_items(&run.lists, &|_| Vec::new(), &[], &run.auto);
        run.ready();
        let mut c = Control::default();
        ctrl(&mut run, &mut c, Input::Kp0);
        run.typed_with(&mut c, '0');
        for _ in 0..4 {
            press(&mut run, &mut c, Input::Tab);
        }
        assert_eq!(picker(&run).filter, crate::testrun_picker::Filter::Auto);
        assert_eq!(picker(&run).shown().len(), 1);
        let e = press(&mut run, &mut c, Input::Enter);
        assert_eq!(e, [Effect::Stage(0)]);
        assert_eq!(run.queue, [en("ai-teammates", "stairs"), en("ai-teammates", "follow")]);
    }

    #[test]
    fn the_pickers_cards_say_what_is_failed_changed_and_auto() {
        let lists = vec![list()];
        // follow (rev 1) failed; stairs (rev 2) passed at rev 1 only
        let records = vec![rec("follow", 1, Verdict::Pass), rec("follow", 1, Verdict::Fail), rec("stairs", 1, Verdict::Pass)];
        let auto = [en("ai-teammates", "follow")];
        let items = pick_items(&lists, &|_| records.clone(), &[], &auto);
        let flags: Vec<(&str, bool, bool, bool)> = items.iter().map(|i| (i.entry.test.as_str(), i.failed, i.changed, i.auto)).collect();
        assert_eq!(flags, [("follow", true, false, true), ("stairs", false, true, false)]);
        assert_eq!((items[0].title.as_str(), items[0].level.as_str()), ("Team follows you", "rm05"));
        // the pack's word wins, and a card with no record is neither
        let fresh = [(en("ai-teammates", "follow"), "changed".to_string()), (en("ai-teammates", "stairs"), "new".to_string())];
        let items = pick_items(&lists, &|_| Vec::new(), &fresh, &[]);
        assert_eq!(items.iter().map(|i| i.changed).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn the_picker_card_fits_the_card() {
        let mut run = picking();
        run.picks = (0..30).map(|i| crate::testrun_picker::PickItem { entry: en("a", &format!("card{i}")), title: "A title that is far longer than the card is wide".to_string(), level: "rm05".to_string(), failed: false, changed: false, auto: false }).collect();
        let mut c = Control::default();
        ctrl(&mut run, &mut c, Input::Kp0);
        for pad in [None, Some(PadLabels::Steam), Some(PadLabels::PlayStation)] {
            run.set_pad(pad);
            let card = run.card(&[]).unwrap();
            assert!(card.lines.len() <= 20, "{}", card.lines.len());
            assert!(card.lines.iter().all(|l| l.text.chars().all(crate::card_font::design_has)), "{pad:?}");
            assert_eq!(card.lines.iter().filter(|l| l.tone == (Tone::Pick { chosen: true })).count(), 1);
        }
        run.set_pad(Some(PadLabels::Steam));
        let hints: String = run.card(&[]).unwrap().lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>().join("|");
        assert!(hints.contains("LB RB Filter") && hints.contains("A Play it"), "{hints}");
    }

    #[test]
    fn the_pad_opens_the_picker_from_the_summary_and_plays_from_there() {
        let mut run = picking();
        let mut c = Control::default();
        run.at = run.queue.len();
        run.phase = Phase::Summary;
        press(&mut run, &mut c, Input::PadLb);
        assert!(matches!(run.phase, Phase::Picker(_)), "LB opens it with no card mode");
        press(&mut run, &mut c, Input::PadB);
        assert_eq!(run.phase, Phase::Summary);
        press(&mut run, &mut c, Input::PadLb);
        for _ in 0..3 {
            press(&mut run, &mut c, Input::PadDDown);
        }
        let e = press(&mut run, &mut c, Input::PadA);
        assert_eq!(e, [Effect::Stage(3)], "the card goes on at the end of the queue");
        assert_eq!((run.queue.len(), run.queue[3].clone(), run.at), (4, en("other", "stairs"), 3));
        assert_eq!(run.phase, Phase::SettingUp);
    }

    #[test]
    fn menu_closes_the_picker_and_view_menu_leaves_card_mode_alone() {
        let mut run = picking();
        let mut c = Control::default();
        card_mode(&mut run, &mut c);
        press(&mut run, &mut c, Input::PadLb);
        run.key(&mut c, Input::PadView, true, false);
        press(&mut run, &mut c, Input::PadMenu);
        run.key(&mut c, Input::PadView, false, false);
        assert_eq!(run.phase, Phase::Showing);
        assert!(c.card_mode, "View + Menu in the picker does not turn card mode off");
    }

    #[test]
    fn the_wheel_moves_the_pickers_choice_and_nothing_else() {
        let mut run = picking();
        assert!(!run.wheel(1.0), "no picker, the wheel is the game's");
        let mut c = Control::default();
        ctrl(&mut run, &mut c, Input::Kp0);
        assert!(run.wheel(-1.0) && run.wheel(-1.0));
        assert_eq!(picker(&run).at, 2);
        assert!(run.wheel(1.0));
        assert_eq!(picker(&run).at, 1);
    }

    #[test]
    fn a_follower_picked_is_staged_on_its_heads_scene() {
        // A follower carries its head's steps and seed, so staged by itself it is the head's scene
        // (it has no expect lines of its own); the client's staging then reloads or restarts it.
        let mut run = shared();
        let head = run.lists[0].test("h").unwrap().clone();
        let e = run.jump(&en("a", "f2"));
        assert_eq!(e, [Effect::Stage(0)]);
        let (_, t) = run.current().unwrap();
        assert_eq!((t.id.as_str(), &t.steps, t.seed, t.expect.is_empty()), ("f2", &head.steps, Some(head.seed_value()), true));
    }
}
