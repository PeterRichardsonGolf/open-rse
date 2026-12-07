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
use crate::testrun_keys;

type V3 = [f32; 3];

/// The lists that come with the program, used when no folder of lists is found
pub const BUILTIN: &[(&str, &str)] = &[
    ("ai-teammates.toml", include_str!("../test-runs/ai-teammates.toml")),
    ("weapons.toml", include_str!("../test-runs/weapons.toml")),
    ("smart-commands.toml", include_str!("../test-runs/smart-commands.toml")),
    ("grenades.toml", include_str!("../test-runs/grenades.toml")),
    ("ladders.toml", include_str!("../test-runs/ladders.toml")),
    #[cfg(feature = "viewmodel")]
    ("arms.toml", include_str!("../test-runs/arms.toml")),
    ("decals.toml", include_str!("../test-runs/decals.toml")),
    ("qa.toml", include_str!("../test-runs/qa.toml")),
    ("doors.toml", include_str!("../test-runs/doors.toml")),
    ("missions.toml", include_str!("../test-runs/missions.toml")),
    ("hud.toml", include_str!("../test-runs/hud.toml")),
    ("controls.toml", include_str!("../test-runs/controls.toml")),
    ("teams.toml", include_str!("../test-runs/teams.toml")),
    ("gadgets.toml", include_str!("../test-runs/gadgets.toml")),
    ("action-bar.toml", include_str!("../test-runs/action-bar.toml")),
    ("sky.toml", include_str!("../test-runs/sky.toml")),
    ("sound.toml", include_str!("../test-runs/sound.toml")),
    ("terrorist-ai.toml", include_str!("../test-runs/terrorist-ai.toml")),
    ("menus.toml", include_str!("../test-runs/menus.toml")),
    ("night-vision.toml", include_str!("../test-runs/night-vision.toml")),
    ("looks.toml", include_str!("../test-runs/looks.toml")),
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

/// The characters the card's font draws, besides letters and digits
pub const FONT_PUNCTUATION: &str = " .,:;'!?()%/+=_<>-";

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
    /// The player's own operative is shot dead: the team takes over
    DownMe,
    /// What the level's own terrorists do: stand where its mission puts them, or are left out
    Terrorists { keep: bool },
    /// One armed terrorist, from the mission's own, at a spot, facing `yaw`; aware, or not
    Terrorist { at: V3, yaw: f32, aware: bool },
    Hostage(V3),
    /// The mission's terrorists but one are shot dead where they stand, and that one is put at a spot facing `yaw`
    /// (the mission's rules stay on, so killing it ends a mission whose condition is every terrorist)
    LastTerrorist { at: V3, yaw: f32 },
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
    pub steps: Vec<Step>,
    pub free_play: bool,
    pub keep_level: bool,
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

    /// Whether this test's scene can be staged on the level the one before it left, without
    /// loading again
    pub fn continues(&self, before: &Test) -> bool {
        self.keep_level && self.level == before.level && self.difficulty == before.difficulty && self.team == before.team && self.plan_teams == before.plan_teams && self.mission == before.mission && self.terrorists == before.terrorists
            && self.keeps_terrorists() == before.keeps_terrorists()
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
            ("down", [n]) => Step::Down(n.parse().ok().filter(|n| *n >= 1).ok_or_else(|| wrong("down <number from 1>"))?),
            ("terrorists", ["none"]) => Step::Terrorists { keep: false },
            ("terrorists", ["keep"]) => Step::Terrorists { keep: true },
            ("terrorist", [at, yaw, rest @ ..]) if rest.len() <= 1 => {
                let aware = match rest {
                    [] | ["idle"] => false,
                    ["aware"] => true,
                    _ => return Err(wrong("terrorist x,y,z yaw [aware|idle]")),
                };
                Step::Terrorist { at: point(at)?, yaw: number(yaw, "terrorist's yaw")?, aware }
            }
            ("hostage", [at]) => Step::Hostage(point(at)?),
            ("last-terrorist", [at, yaw]) => Step::LastTerrorist { at: point(at)?, yaw: number(yaw, "last-terrorist's yaw")? },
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
            ("click", [at]) => {
                let v: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
                match v[..] {
                    [x, y] if (0.0..640.0).contains(&x) && (0.0..480.0).contains(&y) => Step::Click([x, y]),
                    _ => return Err(wrong("click x,y (on the 640x480 grid)")),
                }
            }
            ("god", ["on"]) => Step::God(true),
            ("god", ["off"]) => Step::God(false),
            ("wait" | "pos" | "team" | "member" | "down" | "terrorists" | "terrorist" | "hostage" | "last-terrorist" | "order" | "look" | "key" | "walk" | "console" | "god" | "pad" | "click", _) => {
                return Err(wrong(match name {
                    "wait" => "wait <seconds>",
                    "pos" => "pos x,y,z yaw",
                    "team" => "team <number>",
                    "member" => "member <number from 1> x,y,z",
                    "down" => "down <number from 1 or me>",
                    "terrorists" => "terrorists none|keep",
                    "terrorist" => "terrorist x,y,z yaw [aware|idle]",
                    "hostage" => "hostage x,y,z",
                    "last-terrorist" => "last-terrorist x,y,z yaw",
                    "order" => "order hold|regroup|go",
                    "look" => "look x,y,z",
                    "key" => "key <NAME> down|up",
                    "walk" => "walk <seconds> <keys>",
                    "console" => "console <line>",
                    "pad" => "pad up|down|left|right|a|b|lb|rb",
                    "click" => "click x,y",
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
            Step::Terrorists { keep } => format!("terrorists {}", if *keep { "keep" } else { "none" }),
            Step::Terrorist { at, yaw, aware } => format!("terrorist {} {yaw} {}", p(at), if *aware { "aware" } else { "idle" }),
            Step::Hostage(at) => format!("hostage {}", p(at)),
            Step::LastTerrorist { at, yaw } => format!("last-terrorist {} {yaw}", p(at)),
            Step::Order(c) => format!("order {}", c.name()),
            Step::Look(at) => format!("look {}", p(at)),
            Step::Key { input, down } => format!("key {} {}", input.name(), if *down { "down" } else { "up" }),
            Step::Walk { secs, keys } => format!("walk {secs} {keys}"),
            Step::Console(line) => format!("console {line}"),
            Step::God(on) => format!("god {}", if *on { "on" } else { "off" }),
            Step::Pad(input) => format!("pad {}", PAD_BUTTONS.iter().find(|(_, i)| i == input).map_or("?", |(n, _)| n)),
            Step::Click(at) => format!("click {},{}", at[0], at[1]),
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
        matches!(self, Step::Pad(_) | Step::Click(_))
    }

    pub fn shell_allows(&self) -> bool {
        matches!(self, Step::Pad(_) | Step::Click(_) | Step::Wait(_) | Step::Key { .. } | Step::Console(_))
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
            let shell = want_str(&mut t, "shell").map_err(ctx)?;
            // A shell card plays the menus, with no level
            let level = match want_str(&mut t, "level").map_err(ctx)? {
                Some(l) => l,
                None if shell.is_some() => String::new(),
                None => return Err(ctx("it has no level".to_string())),
            };
            let difficulty = match want_str(&mut t, "difficulty").map_err(ctx)? {
                None => Difficulty::Medium,
                Some(d) => Difficulty::parse(&d).ok_or_else(|| ctx(format!("difficulty is easy, medium or hard, not {d:?}")))?,
            };
            let team = want_int(&mut t, "team").map_err(ctx)?.unwrap_or(3);
            let steps = want_strs(&mut t, "steps").map_err(ctx)?.unwrap_or_default();
            let steps = steps.iter().enumerate().map(|(i, s)| Step::parse(s).map_err(|e| ctx(format!("step {} ({s}): {e}", i + 1)))).collect::<Result<Vec<_>, _>>()?;
            let free_play = want_bool(&mut t, "free_play").map_err(ctx)?.unwrap_or(false);
            let keep_level = want_bool(&mut t, "keep_level").map_err(ctx)?.unwrap_or(false);
            let plan_teams = want_bool(&mut t, "plan_teams").map_err(ctx)?.unwrap_or(false);
            let mission = want_str(&mut t, "mission").map_err(ctx)?;
            let terrorists = want_int(&mut t, "terrorists").map_err(ctx)?;
            if terrorists.is_some_and(|n| !(1..=30).contains(&n)) {
                return Err(ctx("terrorists is 1 to 30".to_string()));
            }
            let card = match want_str(&mut t, "card").map_err(ctx)? {
                None => Corner::TopRight,
                Some(c) => Corner::parse(&c).ok_or_else(|| ctx(format!("card is top-right, top-left, bottom-right or bottom-left, not {c:?}")))?,
            };
            let expect = want_strs(&mut t, "expect").map_err(ctx)?.unwrap_or_default();
            let expect = expect.iter().enumerate().map(|(i, s)| Expect::parse(s).map_err(|e| ctx(format!("expect {} ({s}): {e}", i + 1)))).collect::<Result<Vec<_>, _>>()?;
            let seed = want_int(&mut t, "seed").map_err(ctx)?.or(list_seed);
            let fps = want_int(&mut t, "fps").map_err(ctx)?;
            no_more(&t, &name)?;
            if !(0..=MAX_TEAM as i128).contains(&team) || rev < 1 || rev > u32::MAX as i128 {
                return Err(ctx(format!("rev is 1 or more, and team is 0 to {MAX_TEAM}")));
            }
            if seed.is_some_and(|s| !(0..=u64::MAX as i128).contains(&s)) || fps.is_some_and(|f| !(1..=1000).contains(&f)) {
                return Err(ctx("seed is a number from 0, and fps is 1 to 1000".to_string()));
            }
            let fps = fps.map_or(DEFAULT_FPS, |f| f as f32);
            tests.push(Test { id: tid, rev: rev as u32, title, check, level, difficulty, team: team as usize, plan_teams, mission, terrorists: terrorists.map(|n| n as usize), steps, free_play, keep_level, card, expect, seed: seed.map(|s| s as u64), fps, shell });
        }
        Ok(List { id, feature, tests })
    }

    pub fn test(&self, id: &str) -> Option<&Test> {
        self.tests.iter().find(|t| t.id == id)
    }
}

/// Whether the card's font draws every character of `text`
pub fn drawable(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric() || FONT_PUNCTUATION.contains(c))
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
    for t in &list.tests {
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
        if t.expect.len() > EXPECT_LINES {
            say(id, format!("expect has at most {EXPECT_LINES} lines, not {}", t.expect.len()));
        }
        for e in &t.expect {
            if t.team == 0 && matches!(e.kind, Kind::TeamWithin(_) | Kind::TeamStill | Kind::TeamCrouched | Kind::MembersAlive(_) | Kind::Order(_)) {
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
        if t.team == 0 && t.steps.iter().any(|s| matches!(s, Step::Team(_) | Step::Order(_) | Step::Member { .. } | Step::Down(_) | Step::DownMe)) {
            say(id, "a step needs a team, and team is 0".to_string());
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
        strings(&test.check), toml_string(&test.level), toml_string(&format!("{:?}", test.difficulty).to_ascii_lowercase()), test.team, format!("{}{}{}", if test.plan_teams { "plan_teams = true\n" } else { "" }, test.mission.as_ref().map_or(String::new(), |m| format!("mission = {}\n", toml_string(m))), test.terrorists.map_or(String::new(), |n| format!("terrorists = {n}\n"))), test.seed_value(),
        strings(&steps), strings(&expect));
    Ok((format!("{id}.toml"), text))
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
        })
    }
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
    let dir = |name: &str| var(name).map(PathBuf::from).filter(|d| d.is_absolute());
    let base = match dir("XDG_DATA_HOME") {
        Some(d) => d,
        None => dir("HOME")?.join(".local").join("share"),
    };
    Some(base.join("rogue-reborn"))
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
    std::fs::read_to_string(path).map(|t| t.lines().filter_map(Record::from_line).collect()).unwrap_or_default()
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

/// Every list's pending tests, in order
pub fn queue(lists: &[List], records: &dyn Fn(&str) -> Vec<Record>) -> Vec<Entry> {
    lists.iter().flat_map(|l| {
        let r = records(&l.id);
        // A shell card is played hidden (`rr --testrun-check LIST TEST`), not in a tester's game
        pending(l, &r).into_iter().filter(|t| t.shell.is_none()).map(|t| Entry { list: l.id.clone(), test: t.id.clone() }).collect::<Vec<_>>()
    }).collect()
}

/// The queue as one word for the command line of a restart, and back
pub fn queue_word(queue: &[Entry], at: usize) -> String {
    let items: Vec<String> = queue.iter().map(|e| format!("{}/{}", e.list, e.test)).collect();
    format!("{}@{at}", items.join(","))
}

pub fn parse_queue_word(word: &str) -> Option<(Vec<Entry>, usize)> {
    let (items, at) = word.rsplit_once('@')?;
    let queue = items.split(',').filter(|s| !s.is_empty()).map(|s| {
        let (list, test) = s.split_once('/')?;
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
// The note box

/// The tags the pad picks a note from. The last one is no note at all.
pub const TAGS: [&str; 8] = ["LOOKS WRONG", "STUCK", "SHOOTS WRONG", "WRONG KEY", "WRONG NUMBER", "SOUND", "CRASH / FREEZE", "NO NOTE"];

/// The on-screen keyboard's keys, a row each, and its last row of keys that do more than type
pub const KEYBOARD: [&str; 4] = ["ABCDEFGHIJ", "KLMNOPQRST", "UVWXYZ0123", "456789.,?!"];
pub const KEYBOARD_ACTIONS: [&str; 4] = ["SPACE", "DEL", "SAVE", "TAGS"];

/// What a key of the on-screen keyboard did
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPress {
    Typed,
    Erased,
    /// Save the note
    Save,
    /// Back to the tags
    Tags,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteBox {
    pub text: String,
    pub tag: usize,
    /// Whether it follows a fail, which stays on Escape, or a note, which is dropped
    pub fail: bool,
    /// The on-screen keyboard's cursor (row, column), while it is open
    pub keys: Option<(usize, usize)>,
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

    pub fn pick(&mut self, step: isize) {
        self.tag = (self.tag as isize + step).rem_euclid(TAGS.len() as isize) as usize;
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
                "SAVE" => KeyPress::Save,
                _ => {
                    self.keys = None;
                    KeyPress::Tags
                }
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

    /// What is saved: the typed text, or the tag the pad picked (with what was typed); none for
    /// no note
    pub fn result(&self, pad: bool) -> Option<String> {
        let text = self.text.trim();
        let tag = (pad && self.tag != TAGS.len() - 1).then(|| TAGS[self.tag]);
        match (tag, text.is_empty()) {
            (Some(t), true) => Some(t.to_string()),
            (Some(t), false) => Some(format!("{t}: {text}")),
            (None, false) => Some(text.to_string()),
            (None, true) => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Keys and the pad's chords

/// What the player asked of the run
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Pass,
    Fail,
    Note,
    Skip,
    Redo,
    Back,
    NoteSave { pad: bool },
    NoteCancel,
    NoteErase,
    Tag(isize),
    /// The pad opens the on-screen keyboard, or closes it
    Keys,
    /// The pad moves the keyboard's cursor (columns, rows); while it is closed, nothing
    Move(isize, isize),
}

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

/// The pad's chord: hold View, press Menu, and the face buttons give verdicts until View is let go
#[derive(Clone, Copy, Debug, Default)]
pub struct Control {
    view: bool,
    chord: bool,
    /// Right Ctrl is held: the keyboard's verdict keys count only with it, so the game has the NumPad
    ctrl: bool,
    /// The note box's NumPad 6 was a redo: the character it types next is not part of the note
    eat_six: bool,
}

impl Control {
    /// Whether a typed character is the one the note box's redo key made, and so not typed
    pub fn eats(&mut self, ch: char) -> bool {
        std::mem::take(&mut self.eat_six) && ch == '6'
    }

    /// The window lost focus: a key let go elsewhere never reports, so nothing stays held
    pub fn let_go(&mut self) {
        *self = Control::default();
    }

    /// A key or button went down (`repeat`: it is held and repeating) or up
    pub fn key(&mut self, input: Input, down: bool, repeat: bool, note_open: bool) -> Handled {
        let pad = input.is_pad();
        if input == Input::RightCtrl {
            self.ctrl = down;
            return Handled::Pass;
        }
        match input {
            Input::PadView => {
                self.view = down;
                if !down {
                    self.chord = false;
                }
                return Handled::Swallow;
            }
            Input::PadMenu => {
                if down && self.view {
                    self.chord = true;
                }
                return Handled::Swallow;
            }
            _ => {}
        }
        if note_open {
            return match (input, down) {
                // A redo from the note box too: after a fail is the time to see it again
                (Input::Kp6, true) if !repeat => {
                    self.eat_six = true;
                    Handled::Cmd(Cmd::Redo, false)
                }
                (Input::PadDUp, true) if !repeat && self.chord => Handled::Cmd(Cmd::Redo, true),
                (Input::Enter | Input::KpEnter, true) if !repeat => Handled::Cmd(Cmd::NoteSave { pad: false }, false),
                (Input::Escape, true) if !repeat => Handled::Cmd(Cmd::NoteCancel, false),
                (Input::Backspace, true) => Handled::Cmd(Cmd::NoteErase, false),
                // With the on-screen keyboard open the run reads the D-pad and A and B its way
                (Input::PadDLeft, true) if !repeat => Handled::Cmd(Cmd::Tag(-1), true),
                (Input::PadDRight, true) if !repeat => Handled::Cmd(Cmd::Tag(1), true),
                (Input::PadDUp | Input::PadLUp, true) if !repeat => Handled::Cmd(Cmd::Move(0, -1), true),
                (Input::PadDDown | Input::PadLDown, true) if !repeat => Handled::Cmd(Cmd::Move(0, 1), true),
                (Input::PadLLeft, true) if !repeat => Handled::Cmd(Cmd::Move(-1, 0), true),
                (Input::PadLRight, true) if !repeat => Handled::Cmd(Cmd::Move(1, 0), true),
                (Input::PadA, true) if !repeat => Handled::Cmd(Cmd::NoteSave { pad: true }, true),
                (Input::PadB, true) if !repeat => Handled::Cmd(Cmd::NoteCancel, true),
                (Input::PadX, true) if !repeat => Handled::Cmd(Cmd::NoteErase, true),
                (Input::PadY, true) if !repeat => Handled::Cmd(Cmd::Keys, true),
                _ => Handled::Swallow,
            };
        }
        if input == Input::KpPeriod && self.ctrl {
            return Handled::Hide(down);
        }
        if pad && self.chord {
            return match (input, down && !repeat) {
                (Input::PadA, true) => Handled::Cmd(Cmd::Pass, true),
                (Input::PadB, true) => Handled::Cmd(Cmd::Fail, true),
                (Input::PadX, true) => Handled::Cmd(Cmd::Note, true),
                (Input::PadY, true) => Handled::Cmd(Cmd::Skip, true),
                (Input::PadDUp, true) => Handled::Cmd(Cmd::Redo, true),
                (Input::PadDLeft, true) => Handled::Cmd(Cmd::Back, true),
                _ => Handled::Swallow,
            };
        }
        if !self.ctrl {
            return Handled::Pass;
        }
        let cmd = match input {
            Input::Kp7 => Cmd::Pass,
            Input::Kp8 => Cmd::Fail,
            Input::Kp9 => Cmd::Note,
            Input::Kp5 => Cmd::Skip,
            Input::Kp6 => Cmd::Redo,
            Input::Delete => Cmd::Back,
            _ => return Handled::Pass,
        };
        if down && !repeat { Handled::Cmd(cmd, false) } else { Handled::Swallow }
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
    Note(NoteBox),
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
}

pub struct Run {
    pub lists: Vec<List>,
    pub queue: Vec<Entry>,
    pub at: usize,
    pub phase: Phase,
    /// Whether the last verdict came from the pad, so that the card shows its chords
    pub pad_hint: bool,
    pub build: String,
    /// What the scene looks like now against its expect lines and budget, for the card and the
    /// records (the client keeps it up to date)
    pub scene: SceneInfo,
    marks: u32,
    last_mark: Option<String>,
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
        Run { lists, queue, at, phase, pad_hint: false, build: build.to_string(), scene: SceneInfo::default(), marks, last_mark: None }
    }

    pub fn on(&self) -> bool {
        self.phase != Phase::Over
    }

    pub fn note_open(&self) -> bool {
        matches!(self.phase, Phase::Note(_))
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
    pub fn ready(&mut self) {
        if self.phase == Phase::SettingUp {
            self.phase = Phase::Showing;
        }
    }

    fn record(&self, verdict: Verdict, note: &str, mark: &str) -> Option<Record> {
        let (list, test) = self.current()?;
        Some(Record { list: list.id.clone(), test: test.id.clone(), rev: test.rev, verdict, note: note.to_string(), mark: mark.to_string(), build: self.build.clone(), time: now_stamp(),
            seed: self.scene.seed, checks: self.scene.checks_text(), perf: self.scene.perf.clone() })
    }

    /// The scene could not be staged: it is skipped with the reason, which the card shows
    pub fn failed(&mut self, reason: &str, now: f32) -> Vec<Effect> {
        let out: Vec<Effect> = self.record(Verdict::Skip, reason, "").into_iter().map(Effect::Record).collect();
        self.phase = Phase::Error { reason: reason.to_string(), since: now };
        out
    }

    /// Time passing: a list error goes after a few seconds
    pub fn tick(&mut self, now: f32) -> Vec<Effect> {
        match &self.phase {
            Phase::Error { since, .. } if now - since >= ERROR_SECONDS => self.advance(),
            _ => Vec::new(),
        }
    }

    /// Whether any key goes on from the card it is on (a list error or a summary)
    pub fn any_key(&mut self) -> Vec<Effect> {
        match self.phase {
            Phase::Error { .. } => self.advance(),
            Phase::Summary => {
                if self.at >= self.queue.len() {
                    self.phase = Phase::Over;
                    Vec::new()
                } else {
                    self.phase = Phase::SettingUp;
                    vec![Effect::Stage(self.at)]
                }
            }
            _ => Vec::new(),
        }
    }

    /// The next test, or the summary when it is of another list or there is none
    fn advance(&mut self) -> Vec<Effect> {
        let list_now = self.current().map(|(l, _)| l.id.clone());
        self.at += 1;
        let next_list = self.current().map(|(l, _)| l.id.clone());
        if next_list.is_none() || next_list != list_now {
            self.phase = Phase::Summary;
            Vec::new()
        } else {
            self.phase = Phase::SettingUp;
            vec![Effect::Stage(self.at)]
        }
    }

    pub fn command(&mut self, cmd: Cmd, pad: bool) -> Vec<Effect> {
        let phase = std::mem::replace(&mut self.phase, Phase::Over);
        match phase {
            Phase::Showing => self.showing(cmd, pad),
            Phase::Note(note) => self.noting(note, cmd, pad),
            // A scene that will not set up can be left: skipped, or reported as stuck
            Phase::SettingUp => self.setting_up(cmd, pad),
            other => {
                self.phase = other;
                Vec::new()
            }
        }
    }

    fn setting_up(&mut self, cmd: Cmd, pad: bool) -> Vec<Effect> {
        self.phase = Phase::SettingUp;
        let mut out = Vec::new();
        match cmd {
            Cmd::Skip => {
                self.pad_hint = pad;
                out.extend(self.record(Verdict::Skip, "skipped during setup", "").map(Effect::Record));
                out.extend(self.advance());
            }
            Cmd::Fail => {
                self.pad_hint = pad;
                self.marks += 1;
                let (list, test) = self.current().map(|(l, t)| (l.id.clone(), t.id.clone())).unwrap_or_default();
                let name = format!("{:04}-{list}-{test}", self.marks);
                let step = if self.scene.step.is_empty() { String::new() } else { format!(", at step {}", self.scene.step) };
                out.push(Effect::Mark(name.clone()));
                out.extend(self.record(Verdict::Fail, &format!("stuck in setup{step}"), &name).map(Effect::Record));
                self.phase = Phase::Note(NoteBox { fail: true, ..NoteBox::default() });
                self.last_mark = Some(name);
            }
            Cmd::Redo => out.push(Effect::Stage(self.at)),
            _ => {}
        }
        out
    }

    fn showing(&mut self, cmd: Cmd, pad: bool) -> Vec<Effect> {
        self.phase = Phase::Showing;
        let mut out = Vec::new();
        fn mark(run: &mut Run) -> String {
            run.marks += 1;
            let (list, test) = run.current().map(|(l, t)| (l.id.clone(), t.id.clone())).unwrap_or_default();
            format!("{:04}-{list}-{test}", run.marks)
        }
        match cmd {
            Cmd::Pass => {
                self.pad_hint = pad;
                out.extend(self.record(Verdict::Pass, "", "").map(Effect::Record));
                out.extend(self.advance());
            }
            Cmd::Skip => {
                self.pad_hint = pad;
                out.extend(self.record(Verdict::Skip, "", "").map(Effect::Record));
                out.extend(self.advance());
            }
            Cmd::Fail | Cmd::Note => {
                self.pad_hint = pad;
                let fail = cmd == Cmd::Fail;
                let name = mark(self);
                out.push(Effect::Mark(name.clone()));
                if fail {
                    out.extend(self.record(Verdict::Fail, "", &name).map(Effect::Record));
                }
                self.phase = Phase::Note(NoteBox { fail, ..NoteBox::default() });
                self.last_mark = Some(name);
            }
            Cmd::Redo => {
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            Cmd::Back if self.at > 0 => {
                self.at -= 1;
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            _ => {}
        }
        out
    }

    fn noting(&mut self, mut note: NoteBox, cmd: Cmd, pad: bool) -> Vec<Effect> {
        let mut out = Vec::new();
        let mark = self.last_mark.clone().unwrap_or_default();
        match cmd {
            // With the on-screen keyboard open, A presses its key
            Cmd::NoteSave { pad: true } if note.keys.is_some() => {
                self.pad_hint = true;
                match note.press_key() {
                    Some(KeyPress::Save) => {
                        // What was typed is the note; with nothing typed, the tag is
                        let text = note.result(note.text.trim().is_empty());
                        if let Some(text) = text {
                            out.extend(self.record(Verdict::Note, &text, &mark).map(Effect::Record));
                        }
                        if note.fail {
                            out.extend(self.advance());
                        } else {
                            self.phase = Phase::Showing;
                        }
                    }
                    _ => self.phase = Phase::Note(note),
                }
            }
            // B closes the keyboard before it drops the note
            Cmd::NoteCancel if note.keys.is_some() && pad => {
                note.keys = None;
                self.phase = Phase::Note(note);
            }
            Cmd::NoteSave { pad: by_pad } => {
                self.pad_hint = self.pad_hint || pad;
                if let Some(text) = note.result(by_pad) {
                    out.extend(self.record(Verdict::Note, &text, &mark).map(Effect::Record));
                }
                if note.fail {
                    out.extend(self.advance());
                } else {
                    self.phase = Phase::Showing;
                }
            }
            Cmd::NoteCancel => {
                if note.fail {
                    out.extend(self.advance());
                } else {
                    self.phase = Phase::Showing;
                }
            }
            // Saves what was typed, and plays the scene again
            Cmd::Redo => {
                self.pad_hint = self.pad_hint || pad;
                if let Some(text) = note.result(pad) {
                    out.extend(self.record(Verdict::Note, &text, &mark).map(Effect::Record));
                }
                self.phase = Phase::SettingUp;
                out.push(Effect::Stage(self.at));
            }
            Cmd::NoteErase => {
                note.erase();
                self.phase = Phase::Note(note);
            }
            Cmd::Tag(step) if note.keys.is_some() => {
                note.move_keys(step, 0);
                self.phase = Phase::Note(note);
            }
            Cmd::Tag(step) => {
                note.pick(step);
                self.phase = Phase::Note(note);
            }
            Cmd::Move(dx, dy) => {
                note.move_keys(dx, dy);
                self.phase = Phase::Note(note);
            }
            Cmd::Keys => {
                self.pad_hint = true;
                note.toggle_keys();
                self.phase = Phase::Note(note);
            }
            _ => self.phase = Phase::Note(note),
        }
        out
    }

    /// A typed character goes into the note box, when it is open
    pub fn typed(&mut self, ch: char) {
        if let Phase::Note(note) = &mut self.phase {
            note.typed(ch);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The card

/// How wide the card's lines are, in characters
pub const CARD_COLS: usize = 38;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Head,
    Title,
    Check,
    Hint,
    Status,
    Warn,
    /// An auto-check that holds, and one that does not
    Good,
    Bad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardLine {
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub lines: Vec<CardLine>,
    pub corner: Corner,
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

const SETUP_HINT: &str = "RCTRL + NUMPAD 5 SKIP  8 REPORT STUCK";
const SETUP_PAD_HINT: &str = "VIEW+MENU THEN Y SKIP  B REPORT STUCK";
const KEY_HINT: &str = "RCTRL + NUMPAD 7 PASS  8 FAIL  9 NOTE  5 SKIP  6 REDO  DEL BACK";
const PAD_HINT: &str = "VIEW+MENU THEN A PASS  B FAIL  X NOTE  Y SKIP  UP REDO  LEFT BACK";

impl Run {
    /// What the card says now, with the keys as the default bindings have them
    pub fn card(&self, records: &[Record]) -> Option<Card> {
        self.card_with(records, &|command| {
            let inputs = testrun_keys::default_inputs(command);
            testrun_keys::label(&inputs, None)
        })
    }

    /// What the card says now. `records` are the results of the list that the summary counts;
    /// `key` names the key for a command, as the player has it bound.
    pub fn card_with(&self, records: &[Record], key: &dyn Fn(&str) -> String) -> Option<Card> {
        let last = self.queue.len().checked_sub(1)?;
        // The summary is of the list that just ended, which is the entry before `at`
        let shown = if self.phase == Phase::Summary { self.at.saturating_sub(1) } else { self.at };
        let (list, test) = self.shown()?;
        let mut lines: Vec<CardLine> = Vec::new();
        let place: Vec<usize> = self.queue.iter().enumerate().filter(|(_, e)| e.list == list.id).map(|(i, _)| i).collect();
        let number = place.iter().position(|&i| i == shown.min(last)).map_or(1, |n| n + 1);
        let head = format!("{}  {}/{}", list.feature, number, place.len());
        let hint = if self.pad_hint { PAD_HINT } else { KEY_HINT };
        match &self.phase {
            Phase::SettingUp => {
                add(&mut lines, &head, Tone::Head);
                add(&mut lines, &test.title, Tone::Title);
                let hint = if self.pad_hint { SETUP_PAD_HINT } else { SETUP_HINT };
                if self.scene.stuck {
                    add(&mut lines, "SETUP STUCK? 5 SKIP, 8 REPORT", Tone::Status);
                } else {
                    match self.scene.setup_left {
                        Some(left) => add(&mut lines, &format!("SETTING UP: {}{:.0} S LEFT", if self.scene.fast { "FAST FORWARD, " } else { "" }, left.ceil()), Tone::Status),
                        None => add(&mut lines, "SETTING UP", Tone::Status),
                    }
                }
                add(&mut lines, hint, Tone::Hint);
            }
            Phase::Showing => {
                add(&mut lines, &head, Tone::Head);
                add(&mut lines, &testrun_keys::resolve(&test.title, key), Tone::Title);
                for c in &test.check {
                    for (i, row) in wrap(&testrun_keys::resolve(c, key), CARD_COLS - 2).into_iter().enumerate() {
                        lines.push(CardLine { text: format!("{}{row}", if i == 0 { "- " } else { "  " }), tone: Tone::Check });
                    }
                }
                // The auto-checks, each with where it stands: OK holds, NO does not, .. not yet
                for (text, state) in &self.scene.checks {
                    let (mark, tone) = match state {
                        Check::Pass => ("OK", Tone::Good),
                        Check::Fail => ("NO", Tone::Bad),
                        Check::Pending => ("..", Tone::Hint),
                    };
                    for (i, row) in wrap(text, CARD_COLS - 3).into_iter().enumerate() {
                        lines.push(CardLine { text: format!("{}{row}", if i == 0 { format!("{mark} ") } else { "   ".to_string() }), tone });
                    }
                }
                if let Some(slow) = &self.scene.slow {
                    add(&mut lines, slow, Tone::Warn);
                }
                add(&mut lines, hint, Tone::Hint);
            }
            Phase::Note(note) => {
                add(&mut lines, &format!("{}  {}", if note.fail { "FAIL" } else { "NOTE" }, test.title), Tone::Head);
                // The tail of what is typed, with a cursor
                let shown: String = note.text.chars().rev().take(CARD_COLS * 3 - 2).collect::<Vec<_>>().into_iter().rev().collect();
                add(&mut lines, &format!("{shown}_"), Tone::Title);
                if note.keys.is_some() {
                    // The on-screen keyboard: a row of keys a line, the cursor's key in brackets
                    for row in note.keyboard_lines() {
                        lines.push(CardLine { text: row, tone: Tone::Check });
                    }
                    add(&mut lines, "PAD: DPAD OR STICK MOVE  A PRESS  X DEL  Y TAGS  B BACK", Tone::Hint);
                } else {
                    add(&mut lines, &format!("TAG: {}", TAGS[note.tag]), Tone::Check);
                    let done = if note.fail { "ESC NO NOTE" } else { "ESC DROP" };
                    add(&mut lines, &format!("TYPE, ENTER SAVE  {done}  NUMPAD 6 REDO  PAD: LEFT RIGHT PICK  A SAVE  Y KEYBOARD"), Tone::Hint);
                }
            }
            Phase::Error { reason, .. } => {
                add(&mut lines, "LIST ERROR", Tone::Warn);
                add(&mut lines, &test.title, Tone::Title);
                add(&mut lines, reason, Tone::Check);
                add(&mut lines, "ANY KEY GOES ON", Tone::Hint);
            }
            Phase::Summary => {
                let tests: Vec<&str> = self.queue.iter().filter(|e| e.list == list.id).map(|e| e.test.as_str()).collect();
                let c = counts(list, &tests, records);
                add(&mut lines, &format!("{}  DONE", list.feature), Tone::Head);
                add(&mut lines, &format!("PASS {}  FAIL {}  SKIP {}  NOTES {}", c.pass, c.fail, c.skip, c.notes), Tone::Title);
                if c.left > 0 {
                    add(&mut lines, &format!("{} NOT ANSWERED", c.left), Tone::Warn);
                }
                add(&mut lines, &format!("RESULTS: {}.jsonl", list.id), Tone::Check);
                add(&mut lines, if self.at < self.queue.len() { "ANY KEY: NEXT LIST" } else { "ANY KEY: LEAVE THE RUN" }, Tone::Hint);
            }
            Phase::Over => return None,
        }
        Some(Card { lines, corner: test.card })
    }
}

fn add(lines: &mut Vec<CardLine>, text: &str, tone: Tone) {
    lines.extend(wrap(text, CARD_COLS).into_iter().map(|text| CardLine { text, tone }));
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
        assert_eq!((t.rev, t.team, t.difficulty, t.card, t.free_play, t.keep_level), (1, 3, Difficulty::Medium, Corner::TopRight, false, false));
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
        assert_eq!(ok("terrorist 1,2,3 90 aware"), Step::Terrorist { at: [1.0, 2.0, 3.0], yaw: 90.0, aware: true });
        assert_eq!(ok("terrorist 1,2,3 90"), Step::Terrorist { at: [1.0, 2.0, 3.0], yaw: 90.0, aware: false });
        assert_eq!(ok("hostage 1,2,-3"), Step::Hostage([1.0, 2.0, -3.0]));
        assert_eq!(ok("member 2 1,2,3"), Step::Member { n: 2, at: [1.0, 2.0, 3.0] });
        assert_eq!(ok("down 3"), Step::Down(3));
        assert_eq!(ok("down me"), Step::DownMe);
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
    fn lint_finds_what_is_wrong() {
        let known = |l: &str| l == "rm05";
        assert_eq!(lint(&list(), &known), Vec::<String>::new());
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
        l.tests[0].title = "Caf\u{e9}".to_string();
        l.tests[0].steps = vec![Step::Wait(1.0)];
        l.tests[1].team = 0;
        l.tests[1].steps = vec![Step::Order(Command::Go)];
        l.tests[1].check = vec!["a \"quote\"".to_string(), "b".to_string(), "c".to_string(), "d".to_string()];
        let found = lint(&l, &known).join("\n");
        assert!(found.contains("check has 1 to 3 lines"), "{found}");
        assert!(found.contains("title is 1 to 50"), "{found}");
        assert!(found.contains("nothing stages the scene"), "{found}");
        assert!(found.contains("team is 0"), "{found}");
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
        assert!(!drawable("caf\u{e9}") && !drawable("a \"b\"") && !drawable("a*b"));
    }

    fn rec(test: &str, rev: u32, verdict: Verdict) -> Record {
        Record { list: "ai-teammates".to_string(), test: test.to_string(), rev, verdict, note: String::new(), mark: String::new(), build: "b".to_string(), time: "20261206-010203".to_string(), seed: None, checks: String::new(), perf: String::new() }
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
    fn the_note_box_takes_text_or_a_tag() {
        let mut n = NoteBox::default();
        assert_eq!(n.result(false), None);
        "stuck at \u{7}door".chars().for_each(|c| n.typed(c));
        assert_eq!(n.result(false).as_deref(), Some("stuck at door"));
        n.erase();
        assert_eq!(n.result(false).as_deref(), Some("stuck at doo"));
        // The pad: a tag, with what was typed
        n.pick(1);
        assert_eq!(n.result(true).as_deref(), Some("STUCK: stuck at doo"));
        n.text.clear();
        assert_eq!(n.result(true).as_deref(), Some("STUCK"));
        n.pick(-1);
        n.pick(-1);
        assert_eq!((n.tag, n.result(true)), (TAGS.len() - 1, None), "the last tag is no note");
        n.pick(1);
        assert_eq!(n.tag, 0);
    }

    #[test]
    fn there_is_a_tag_for_what_the_pad_finds_wrong() {
        for tag in ["STUCK", "SHOOTS WRONG", "WRONG KEY", "LOOKS WRONG", "SOUND", "CRASH / FREEZE", "NO NOTE"] {
            assert!(TAGS.contains(&tag), "{tag}");
        }
        assert_eq!(*TAGS.last().unwrap(), "NO NOTE");
        assert!(TAGS.iter().all(|t| drawable(t)));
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
        // Down from the action row's wider last key comes to a key that exists
        n.keys = Some((4, 3));
        n.move_keys(0, 1);
        assert_eq!(n.keys, Some((0, 3)));
        n.keys = Some((3, 9));
        n.move_keys(0, 1);
        assert_eq!(n.keys, Some((4, 3)), "the action row has four keys");
        assert_eq!(n.press_key(), Some(KeyPress::Tags));
        assert!(n.keys.is_none());
        n.toggle_keys();
        n.keys = Some((4, 2));
        assert_eq!(n.press_key(), Some(KeyPress::Save));
        let lines = NoteBox { keys: Some((4, 2)), ..NoteBox::default() }.keyboard_lines();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], " SPACE  DEL [SAVE] TAGS ");
        assert!(lines.iter().all(|l| l.chars().count() <= CARD_COLS && drawable(&l.replace(['[', ']'], ""))), "{lines:?}");
    }

    #[test]
    fn the_pad_types_a_note_on_the_keyboard_and_saves_it() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Note, true);
        // Y opens the keyboard; A presses A; DOWN then A presses K
        run.command(Cmd::Keys, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.keys.is_some()));
        run.command(Cmd::NoteSave { pad: true }, true);
        run.command(Cmd::Tag(1), true);
        run.command(Cmd::Move(0, 1), true);
        run.command(Cmd::NoteSave { pad: true }, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.text == "AL"), "{:?}", run.phase);
        // The card shows the keyboard with its cursor
        let card = run.card(&[]).unwrap();
        assert!(card.lines.iter().any(|l| l.text.contains("[L]")), "{card:?}");
        // X erases, B closes the keyboard but keeps the note open
        run.command(Cmd::NoteErase, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.text == "A"));
        run.command(Cmd::NoteCancel, true);
        assert!(matches!(&run.phase, Phase::Note(n) if n.keys.is_none() && n.text == "A"));
        // Save from the keyboard's SAVE key: the typed text is the note
        run.command(Cmd::Keys, true);
        run.command(Cmd::Move(0, -1), true);
        run.command(Cmd::Tag(1), true);
        run.command(Cmd::Tag(1), true);
        let effects = run.command(Cmd::NoteSave { pad: true }, true);
        assert_eq!(run.phase, Phase::Showing);
        let note = effects.iter().find_map(|e| match e { Effect::Record(r) if r.verdict == Verdict::Note => Some(r.note.clone()), _ => None });
        assert_eq!(note.as_deref(), Some("A"));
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
        for game in [Input::W, Input::Mouse1, Input::Space, Input::Num7, Input::Escape, Input::PadA, Input::PadDUp] {
            assert_eq!(c.key(game, true, false, false), Handled::Pass, "{game:?}");
        }
    }

    #[test]
    fn the_pad_needs_view_then_menu() {
        let mut c = Control::default();
        // Menu alone, or a face button alone, is the game's (the menu goes nowhere)
        assert_eq!(c.key(Input::PadMenu, true, false, false), Handled::Swallow);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass);
        c.key(Input::PadView, true, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass, "View alone is not the chord");
        c.key(Input::PadMenu, true, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Cmd(Cmd::Pass, true));
        assert_eq!(c.key(Input::PadB, true, false, false), Handled::Cmd(Cmd::Fail, true));
        assert_eq!(c.key(Input::PadX, true, false, false), Handled::Cmd(Cmd::Note, true));
        assert_eq!(c.key(Input::PadY, true, false, false), Handled::Cmd(Cmd::Skip, true));
        assert_eq!(c.key(Input::PadDUp, true, false, false), Handled::Cmd(Cmd::Redo, true));
        assert_eq!(c.key(Input::PadDLeft, true, false, false), Handled::Cmd(Cmd::Back, true));
        assert_eq!(c.key(Input::PadRt, true, false, false), Handled::Swallow, "no shots while the chord is held");
        // Letting go of View ends the chord
        c.key(Input::PadView, false, false, false);
        assert_eq!(c.key(Input::PadA, true, false, false), Handled::Pass);
    }

    #[test]
    fn the_note_box_takes_every_key() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::W, true, false, true), Handled::Swallow);
        assert_eq!(c.key(Input::Kp7, true, false, true), Handled::Swallow);
        assert_eq!(c.key(Input::Enter, true, false, true), Handled::Cmd(Cmd::NoteSave { pad: false }, false));
        assert_eq!(c.key(Input::Escape, true, false, true), Handled::Cmd(Cmd::NoteCancel, false));
        assert_eq!(c.key(Input::Backspace, true, true, true), Handled::Cmd(Cmd::NoteErase, false));
        assert_eq!(c.key(Input::PadDLeft, true, false, true), Handled::Cmd(Cmd::Tag(-1), true));
        assert_eq!(c.key(Input::PadDRight, true, false, true), Handled::Cmd(Cmd::Tag(1), true));
        assert_eq!(c.key(Input::PadA, true, false, true), Handled::Cmd(Cmd::NoteSave { pad: true }, true));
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
        // Fail: a mark, a Fail record with the step, then the note box
        run.scene.step = "wait 50".to_string();
        let effects = run.command(Cmd::Fail, false);
        assert!(effects.iter().any(|e| matches!(e, Effect::Mark(_))));
        let r = notes(&effects);
        assert_eq!((r[0].verdict, r[0].note.as_str()), (Verdict::Fail, "stuck in setup, at step wait 50"));
        assert!(!r[0].mark.is_empty() && matches!(run.phase, Phase::Note(_)));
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
    fn a_pass_goes_on_and_a_list_ends_in_a_summary() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Pass, false);
        assert_eq!(records(&e), [("follow".to_string(), Verdict::Pass, String::new())]);
        assert!(e.contains(&Effect::Stage(1)));
        assert_eq!((run.at, &run.phase), (1, &Phase::SettingUp));
        run.ready();
        let e = run.command(Cmd::Skip, false);
        assert_eq!(records(&e)[0].1, Verdict::Skip);
        // The next test is of another list: a summary first
        assert_eq!((run.at, &run.phase), (2, &Phase::Summary));
        assert!(e.iter().all(|e| !matches!(e, Effect::Stage(_))));
        assert_eq!(run.any_key(), [Effect::Stage(2)]);
        run.ready();
        run.command(Cmd::Pass, false);
        assert_eq!(run.phase, Phase::Summary);
        assert!(run.any_key().is_empty());
        assert!(!run.on());
    }

    #[test]
    fn a_fail_writes_its_record_and_a_mark_then_takes_a_note() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Fail, true);
        assert!(run.pad_hint);
        assert_eq!(e[0], Effect::Mark("0001-ai-teammates-follow".to_string()));
        assert_eq!(records(&e), [("follow".to_string(), Verdict::Fail, "0001-ai-teammates-follow".to_string())]);
        assert!(run.note_open());
        run.typed('o');
        run.typed('k');
        let e = run.command(Cmd::NoteSave { pad: false }, false);
        let r = records(&e);
        assert_eq!((r[0].1, r[0].2.as_str()), (Verdict::Note, "0001-ai-teammates-follow"));
        assert!(e.contains(&Effect::Stage(1)));
        assert_eq!(run.at, 1);
    }

    #[test]
    fn escape_on_a_fail_goes_on_with_no_note_and_on_a_note_drops_it() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        let e = run.command(Cmd::NoteCancel, false);
        assert!(records(&e).is_empty() && e.contains(&Effect::Stage(1)));
        run.ready();
        let e = run.command(Cmd::Note, false);
        assert!(e.iter().any(|e| matches!(e, Effect::Mark(_))) && records(&e).is_empty(), "a note is written when its box closes");
        run.command(Cmd::NoteCancel, false);
        assert_eq!((run.at, &run.phase), (1, &Phase::Showing));
        run.command(Cmd::Note, false);
        run.typed('x');
        let e = run.command(Cmd::NoteSave { pad: false }, false);
        assert_eq!(records(&e).len(), 1);
        assert_eq!((run.at, &run.phase), (1, &Phase::Showing), "a note stays on the test");
    }

    #[test]
    fn a_redo_from_the_note_box_after_a_fail_saves_the_note_and_stages_the_scene_again() {
        let mut run = two_lists();
        run.ready();
        let e = run.command(Cmd::Fail, false);
        assert_eq!(records(&e).len(), 1, "the fail is recorded");
        run.typed('x');
        let e = run.command(Cmd::Redo, false);
        assert_eq!(records(&e).len(), 1, "the note is kept");
        assert!(e.contains(&Effect::Stage(0)), "{e:?}");
        assert_eq!((run.at, &run.phase), (0, &Phase::SettingUp));
    }

    #[test]
    fn numpad_6_and_the_pad_chord_redo_from_the_note_box_and_the_six_is_not_typed() {
        let mut c = Control::default();
        assert_eq!(c.key(Input::Kp6, true, false, true), Handled::Cmd(Cmd::Redo, false));
        assert!(c.eats('6'), "the 6 the key types is eaten");
        assert!(!c.eats('6'), "only that one");
        assert_eq!(c.key(Input::PadDUp, true, false, true), Handled::Cmd(Cmd::Move(0, -1), true), "without the chord D-pad up moves the keyboard");
        c.key(Input::PadView, true, false, true);
        c.key(Input::PadMenu, true, false, true);
        assert_eq!(c.key(Input::PadDUp, true, false, true), Handled::Cmd(Cmd::Redo, true));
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
        // A key does the same; the next test is of another list, so a summary comes first
        run.failed("again", 20.0);
        assert!(run.any_key().is_empty());
        assert_eq!((run.at, &run.phase), (2, &Phase::Summary));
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
        assert_eq!(text, ["AI teammates  1/2", "Team follows you", "SETTING UP", SETUP_HINT]);
        run.scene.setup_left = Some(41.2);
        run.scene.fast = true;
        let card = run.card(&[]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text[2], "SETTING UP: FAST FORWARD, 42 S LEFT");
        assert!(drawable(text[2]) && drawable(SETUP_HINT) && drawable(SETUP_PAD_HINT), "the card's font draws them");
        run.scene.fast = false;
        assert_eq!(run.card(&[]).unwrap().lines[2].text, "SETTING UP: 42 S LEFT");
        run.scene.stuck = true;
        assert_eq!(run.card(&[]).unwrap().lines[2].text, "SETUP STUCK? 5 SKIP, 8 REPORT");
        run.scene = SceneInfo::default();
        run.ready();
        let card = run.card(&[]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(&text[..4], ["AI teammates  1/2", "Team follows you", "- They come along in single file", "- Nobody gets stuck"]);
        assert!(text[4].starts_with("RCTRL + NUMPAD 7 PASS"), "{text:?}");
        assert!(card.lines.iter().all(|l| l.text.chars().count() <= CARD_COLS));
        assert_eq!(card.corner, Corner::TopRight);
        // After a pad verdict, its chords
        run.command(Cmd::Pass, true);
        run.ready();
        let card = run.card(&[]).unwrap();
        assert!(card.lines.iter().any(|l| l.text.starts_with("VIEW+MENU")), "{card:?}");
        // The second test's card sits where it says
        assert_eq!(card.corner, Corner::TopLeft);
    }

    #[test]
    fn the_card_in_the_note_box_and_the_summary() {
        let mut run = two_lists();
        run.ready();
        run.command(Cmd::Fail, false);
        run.typed('h');
        run.typed('i');
        let card = run.card(&[]).unwrap();
        assert!(card.lines[0].text.starts_with("FAIL  Team follows you"));
        assert_eq!(card.lines[1].text, "hi_");
        assert!(card.lines.iter().any(|l| l.text == "TAG: LOOKS WRONG"));
        run.command(Cmd::NoteCancel, false);
        run.ready();
        run.command(Cmd::Pass, false);
        let card = run.card(&[rec("follow", 1, Verdict::Pass)]).unwrap();
        let text: Vec<&str> = card.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text[0], "AI teammates  DONE");
        assert_eq!(text[1], "PASS 1  FAIL 0  SKIP 0  NOTES 0");
        assert!(text.contains(&"1 NOT ANSWERED") && text.contains(&"ANY KEY: NEXT LIST"), "{text:?}");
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
        assert_eq!(&text(&run.card(&[]).unwrap())[2..4], ["- Press F again", "- Then SPACE"]);
        // As the player has them: the pad's labels when a pad is in use
        let name = |c: &str| if c == "use" { "CROSS".to_string() } else { "DPAD UP".to_string() };
        assert_eq!(&text(&run.card_with(&[], &name).unwrap())[2..4], ["- Press DPAD UP again", "- Then CROSS"]);
        // The checks, each with where it stands
        run.scene.checks = vec![("order hold".to_string(), Check::Pass), ("team_within 400 after 6".to_string(), Check::Fail), ("no_stuck".to_string(), Check::Pending)];
        run.scene.slow = Some("SLOW: 41 FPS, BUDGET 60".to_string());
        let card = run.card(&[]).unwrap();
        let lines = text(&card);
        assert_eq!(&lines[4..8], ["OK order hold", "NO team_within 400 after 6", ".. no_stuck", "SLOW: 41 FPS, BUDGET 60"]);
        assert_eq!(card.lines[4].tone, Tone::Good);
        assert_eq!(card.lines[5].tone, Tone::Bad);
        assert_eq!(card.lines[6].tone, Tone::Hint);
        assert_eq!(card.lines[7].tone, Tone::Warn);
        // And the records carry them
        run.scene.seed = Some(9);
        run.scene.perf = "median 8.0ms".to_string();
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
}
