//! The player's config file: where it is, loading it, and saving it safely.

use std::borrow::Cow;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::binds::Input;
use crate::command::{quote, tokenize};
use crate::console::Console;

/// What a config line is about, as the loader reads it, so that two spellings of it are the same:
/// a setting by its own name, a binding or the unbinding of a key by the key's own name, or the
/// reset of every binding. Comments, blank lines and what the loader would refuse are about
/// nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum About {
    Nothing,
    Setting(String),
    Bind(&'static str),
    PlanBind(&'static str),
    Reset,
}

/// A line's subject. `setting` gives a setting's own name for the name as written (the loader
/// looks names up without regard to case).
fn about(line: &str, setting: &dyn Fn(&str) -> String) -> About {
    let tokens = match tokenize(line) {
        Ok(tokens) if !tokens.is_empty() => tokens,
        _ => return About::Nothing,
    };
    let word = tokens[0].as_str();
    let key = |name: &str| Input::from_name(name).map_or(About::Nothing, |i| About::Bind(i.name()));
    if word.eq_ignore_ascii_case("bind") {
        return if tokens.len() == 3 { key(&tokens[1]) } else { About::Nothing };
    }
    if word.eq_ignore_ascii_case("unbind") {
        return if tokens.len() == 2 { key(&tokens[1]) } else { About::Nothing };
    }
    if word.eq_ignore_ascii_case("planbind") {
        return if tokens.len() == 3 { Input::from_name(&tokens[1]).map_or(About::Nothing, |i| About::PlanBind(i.name())) } else { About::Nothing };
    }
    if word.eq_ignore_ascii_case("binddefaults") {
        return if tokens.len() == 1 { About::Reset } else { About::Nothing };
    }
    About::Setting(setting(word))
}

/// The inline comment of a line (with the space before it), found as the loader finds it
fn comment_of(line: &str) -> Option<&str> {
    let mut in_token = false;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => {
                in_token = true;
                while let Some((_, q)) = chars.next() {
                    match q {
                        '"' => break,
                        '\\' => {
                            chars.next();
                        }
                        _ => {}
                    }
                }
            }
            '/' if !in_token && chars.peek().is_some_and(|&(_, n)| n == '/') => return Some(&line[line[..i].trim_end().len()..]),
            c if c.is_whitespace() => in_token = false,
            _ => in_token = true,
        }
    }
    None
}

/// The file a save writes: `theirs`, the file as it is now, with the lines this program changed since
/// it loaded or last saved (`base` to `mine`) put in. A line it did not change stays as the file
/// has it, so a setting written meanwhile by another program is not lost to a save made from an
/// older reading of the file. `theirs` is None for a file that has never been there: it gets
/// `mine` whole. A file that is there but empty gets this program's changes only.
fn merge_saved(base: &str, mine: &str, theirs: Option<&str>, setting: &dyn Fn(&str) -> String, chosen: &[String]) -> String {
    let Some(theirs) = theirs else { return mine.to_string() };
    let theirs = theirs.strip_prefix('\u{feff}').unwrap_or(theirs);
    let lines = |text: &str| -> Vec<(About, String)> { text.lines().map(|l| (about(l, setting), l.to_string())).collect() };
    let (base, mine) = (lines(base), lines(mine));
    let mut out: Vec<(About, String)> = if theirs.trim().is_empty() {
        // The file was cleared: what this program put there is all it has to say. The comment that
        // heads a config stays.
        mine.iter().take_while(|(a, _)| *a == About::Nothing).cloned().collect()
    } else {
        lines(theirs)
    };
    let last = |from: &[(About, String)], key: &About| from.iter().rev().find(|(a, _)| a == key).map(|(_, l)| l.clone());
    let mut seen: Vec<&About> = Vec::new();
    // A chosen setting is put in as it stands, changed or not; one at its default has no line, and the file's goes
    let picked: Vec<(About, String)> = chosen.iter().map(|n| (About::Setting(n.clone()), String::new())).collect();
    for (key, _) in base.iter().chain(mine.iter()).chain(picked.iter()) {
        if matches!(key, About::Nothing | About::Reset) || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let (was, now) = (last(&base, key), last(&mine, key));
        if was == now && !picked.iter().any(|(k, _)| k == key) {
            continue;
        }
        // A binding counts from the last reset on: what comes before it is undone by it
        let from = match key {
            About::Bind(_) | About::PlanBind(_) => out.iter().rposition(|(a, _)| *a == About::Reset).unwrap_or(0),
            _ => 0,
        };
        let there: Vec<usize> = (from..out.len()).filter(|&i| out[i].0 == *key).collect();
        let at = there.last().copied();
        let comment = at.and_then(|i| comment_of(&out[i].1)).map(str::to_string);
        // The last of the old lines gives its place and its comment to the new one
        let keep = at.map(|i| i + 1 - there.len());
        let mut i = 0;
        out.retain(|_| {
            i += 1;
            !there.contains(&(i - 1))
        });
        if let Some(line) = now {
            let line = (key.clone(), format!("{line}{}", comment.unwrap_or_default()));
            match keep {
                Some(at) => out.insert(at, line),
                None => out.push(line),
            }
        }
    }
    let mut text = out.into_iter().map(|(_, l)| l).collect::<Vec<_>>().join("\n");
    text.push('\n');
    text
}

const DIR: &str = "rogue-reborn";
const FILE: &str = "config.cfg";

// Returns the config's path for this platform: %APPDATA%\rogue-reborn\config.cfg on Windows,
// and $XDG_CONFIG_HOME/rogue-reborn/config.cfg or ~/.config/rogue-reborn/config.cfg elsewhere.
pub fn default_path() -> Result<PathBuf, String> {
    path_for(cfg!(windows), |name| std::env::var_os(name))
}

pub(crate) fn path_for(windows: bool, var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    // An empty or relative variable counts as unset
    let dir = |name: &str| var(name).map(PathBuf::from).filter(|d| d.is_absolute());
    let base = if let Some(base) = crate::portable::base(&var, "XDG_CONFIG_HOME", "config") {
        base
    } else if windows {
        dir("APPDATA").ok_or("APPDATA is not set")?
    } else {
        match dir("XDG_CONFIG_HOME") {
            Some(d) => d,
            None => dir("HOME").ok_or("neither XDG_CONFIG_HOME nor HOME is set")?.join(".config"),
        }
    };
    Ok(base.join(DIR).join(FILE))
}

/// What the config file at `path` sets `name` to, read before the console exists: the level is lit
/// as it loads, which is before the config is run. The last line for the name wins.
pub fn saved_value(path: &Result<PathBuf, String>, name: &str) -> Option<String> {
    value_in(&String::from_utf8_lossy(&std::fs::read(path.as_ref().ok()?).ok()?), name)
}

/// How loud a mission's load plays its track, by the config file: the menu music volume, or none
/// with ACTION MUSIC off, or with MENU MUSIC off, which turns the CD player off
pub fn load_music_volume(config: &Result<PathBuf, String>) -> Option<f32> {
    let saved = |name| saved_value(config, name);
    if ["music", "menu_music"].iter().any(|name| saved(name).and_then(|v| crate::cvar::parse_bool(&v)) == Some(false)) {
        return None;
    }
    let volume = saved("menu_music_volume").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite());
    Some(volume.unwrap_or(1.0).clamp(0.0, 1.0))
}

// The settings that two switches became, and the switches
const SEARCH_HELP: &str = "team_search_help";
const SEARCH_HINT: &str = "team_search_hint";
const SEARCH_KNOWN: &str = "team_search_known";
const MAN_DOWN: &str = "man_down";
const MAN_DOWN_CALL: &str = "man_down_call";
const SP_FEED: &str = "sp_feed";

/// A setting that two switches became: its name, theirs, and the choice their values make. `on` says whether a switch's
/// last line reads as on (None: it has no line, or one that is neither on nor off)
struct TakenOver {
    name: &'static str,
    old: [&'static str; 2],
    choice: fn(on: &dyn Fn(&str) -> Option<bool>) -> &'static str,
}

const TAKEN_OVER: [TakenOver; 2] = [
    // Each on unless a line says off
    TakenOver { name: SEARCH_HELP, old: [SEARCH_HINT, SEARCH_KNOWN], choice: |on| {
        if on(SEARCH_KNOWN) != Some(false) { "exact" } else if on(SEARCH_HINT) != Some(false) { "rough" } else { "off" }
    } },
    // Each off unless a line says on
    TakenOver { name: MAN_DOWN, old: [MAN_DOWN_CALL, SP_FEED], choice: |on| {
        if on(SP_FEED) == Some(true) { "lines" } else if on(MAN_DOWN_CALL) == Some(true) { "voice" } else { "off" }
    } },
];

/// The config text with the settings that became another read as that one: `team_search_hint` and `team_search_known`
/// are `team_search_help`, and `man_down_call` and `sp_feed` are `man_down`, unless the text already sets it. The new
/// line takes the first old one's place and the others are left empty, so that every other line keeps its number
pub fn take_over(text: &str) -> Cow<'_, str> {
    TAKEN_OVER.iter().fold(Cow::Borrowed(text), |text, t| match take_one(&text, t) {
        Some(new) => Cow::Owned(new),
        None => text,
    })
}

/// `text` with one setting's two switches taken over, or None when it has neither
fn take_one(text: &str, t: &TakenOver) -> Option<String> {
    let is = |line: &str, names: &[&str]| tokenize(line).ok().and_then(|t| t.first().cloned()).is_some_and(|n| names.iter().any(|x| n.eq_ignore_ascii_case(x)));
    if !text.lines().any(|l| is(l, &t.old)) {
        return None;
    }
    let choice = (t.choice)(&|name| last_value(text, name).and_then(|v| crate::cvar::parse_bool(&v)));
    let mut put = text.lines().any(|l| is(l, &[t.name]));
    let mut out = String::new();
    for l in text.lines() {
        if !is(l, &t.old) {
            out.push_str(l);
        } else if !put {
            out.push_str(&format!("{} {choice}", t.name));
            put = true;
        }
        out.push('\n');
    }
    Some(out)
}

// What the last line for `name` sets it to, the text as it stands
fn last_value(text: &str, name: &str) -> Option<String> {
    text.lines().filter_map(|line| match tokenize(line).ok()?.as_slice() {
        [n, v, ..] if n.eq_ignore_ascii_case(name) => Some(v.clone()),
        _ => None,
    }).last()
}

/// What the config text `text` sets `name` to (`saved_value` without the file read): the lines read as the console
/// reads them (`tokenize`), the name in any case, as the console finds a setting; the last line for it wins
pub fn value_in(text: &str, name: &str) -> Option<String> {
    if TAKEN_OVER.iter().any(|t| name.eq_ignore_ascii_case(t.name)) {
        last_value(&take_over(text), name)
    } else {
        last_value(text, name)
    }
}

/// The config text `text` with `name` set to `value`: every line for the name (in any case) becomes one, the first
/// one's place kept, the value quoted as the console reads it back (`quote`); a name with no line gets one at the end
pub fn set_line(text: &str, name: &str, value: &str) -> String {
    let line = format!("{name} {}\n", quote(value));
    let mut out = String::new();
    let mut put = false;
    for l in text.lines() {
        let theirs = tokenize(l).ok().and_then(|t| t.first().cloned()).is_some_and(|n| n.eq_ignore_ascii_case(name));
        if theirs {
            if !put {
                out.push_str(&line);
                put = true;
            }
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !put {
        out.push_str(&line);
    }
    out
}

/// Sets each `(name, value)` in the config at `path` as one change among the programs that save it, as a save does:
/// under the config's lock, the file read as it is now, the lines put in, the whole written beside it and moved into
/// place. A file that is there but cannot be read is left as it is
pub fn set_values(path: &Path, values: &[(&str, &str)]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not save the setting: {e}"))?;
    }
    let _lock = Lock::take(path, LockTiming::NORMAL).map_err(|e| format!("Could not save the setting: {e}"))?;
    let text = match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Could not read {}: {e}", path.display())),
    };
    // The game folder is kept as a portable copy keeps paths
    let kept = |name: &str, value: &str| match name {
        "game_dir" => crate::portable::shorten(Path::new(value)),
        _ => value.to_string(),
    };
    let new = values.iter().fold(take_over(&text).into_owned(), |t, (name, value)| set_line(&t, name, &kept(name, value)));
    write_safely(path, &new, |from, to| std::fs::rename(from, to)).map_err(|e| format!("Could not save the setting: {e}"))
}

pub struct ConfigFile {
    // Why there is no path, if there is none
    path: Result<PathBuf, String>,
    // The config as it was last loaded or saved, to tell whether it changed
    saved: String,
    // False when the file could not be read. Saving on exit would then replace a file that
    // was never loaded.
    autosave: bool,
    // Whether the file was there when it was loaded or last saved. One that is gone since was
    // cleared or removed by someone, which is not the same as one never made.
    had_file: bool,
    /// The game install to read, kept as a game_dir line. It is read before the console exists.
    pub game_dir: Option<PathBuf>,
    // Settings the player chose as they are: the next save writes them, changed here or not
    chosen: Vec<String>,
}

/// The game_dir line of the config at this path, if it has one
pub fn saved_game_dir(path: &Path) -> Option<PathBuf> {
    take_game_dir(&String::from_utf8_lossy(&std::fs::read(path).ok()?)).0
}

// Splits the game_dir line from the lines the console runs
fn take_game_dir(text: &str) -> (Option<PathBuf>, String) {
    let mut dir = None;
    let mut rest = String::new();
    for line in text.lines() {
        match tokenize(line).ok().as_deref() {
            Some([word, value]) if word == "game_dir" => dir = Some(crate::portable::expand(value)),
            _ => {
                rest.push_str(line);
                rest.push('\n');
            }
        }
    }
    (dir, rest)
}

impl ConfigFile {
    pub fn new(path: Result<PathBuf, String>) -> ConfigFile {
        ConfigFile { path, saved: String::new(), autosave: true, had_file: false, game_dir: None, chosen: Vec::new() }
    }

    // Runs the file's lines in the console. A missing file is no error. Changes made after
    // this count as unsaved.
    pub fn load<T>(&mut self, console: &mut Console<T>, t: &mut T, out: &mut Vec<String>) {
        if let Ok(path) = &self.path {
            match std::fs::read(path) {
                Ok(bytes) => {
                    self.had_file = true;
                    let (dir, text) = take_game_dir(&String::from_utf8_lossy(&bytes));
                    self.game_dir = dir;
                    console.load(t, &text, &path.display().to_string(), out);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    out.push(format!("could not read the config {}: {e}. It will not be saved on exit.", path.display()));
                    self.autosave = false;
                }
            }
        }
        self.saved = self.text(console, t);
    }

    // What the file says: the console's bindings and settings, and the game_dir line
    fn text<T>(&self, console: &Console<T>, t: &mut T) -> String {
        let mut text = console.config(t);
        if let Some(dir) = &self.game_dir {
            text.push_str(&format!("game_dir {}\n", quote(&crate::portable::shorten(dir))));
        }
        text
    }

    // Returns whether to save on exit: something changed since the file was loaded or saved,
    // and the file could be read
    pub fn unsaved<T>(&self, console: &Console<T>, t: &mut T) -> bool {
        self.autosave && (!self.chosen.is_empty() || self.text(console, t) != self.saved)
    }

    /// Settings the player chose together, as a HUD look: the next save writes each, also one that is as it was
    /// loaded, over what another program saved meanwhile
    pub fn keep(&mut self, names: &[&str]) {
        for n in names {
            if !self.chosen.iter().any(|c| c == n) {
                self.chosen.push(n.to_string());
            }
        }
    }

    pub fn save<T>(&mut self, console: &Console<T>, t: &mut T, out: &mut Vec<String>) {
        self.save_timed(console, t, out, LockTiming::NORMAL)
    }

    fn save_timed<T>(&mut self, console: &Console<T>, t: &mut T, out: &mut Vec<String>, timing: LockTiming) {
        let path = match &self.path {
            Ok(path) => path,
            Err(why) => return out.push(format!("cannot save the config: {why}")),
        };
        let text = self.text(console, t);
        if let Some(dir) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                return out.push(format!("could not save the config to {}: {e}", path.display()));
            }
        }
        // Reading the file, merging and writing it is one step at a time among the programs that
        // save: two that read the same file would each write over what the other changed
        let _lock = match Lock::take(path, timing) {
            Ok(lock) => lock,
            Err(e) => return out.push(format!("could not save the config to {}: {e}", path.display())),
        };
        // The file as it is now may hold what another program wrote since this one read it: those
        // lines stay, and only what this one changed is put in
        let theirs = match std::fs::read(path) {
            Ok(bytes) => Some(take_over(&String::from_utf8_lossy(&bytes)).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.had_file.then(String::new),
            // What cannot be read cannot be merged into, and writing would lose it
            Err(e) => return out.push(format!("could not read the config {} to save it: {e}. The file was left as it is.", path.display())),
        };
        let cvars = console.cvars();
        let setting = |name: &str| cvars.find(name).map_or_else(|| name.to_ascii_lowercase(), |id| cvars.get(id).name.to_string());
        let merged = merge_saved(&self.saved, &text, theirs.as_deref(), &setting, &self.chosen);
        match write_safely(path, &merged, |from, to| std::fs::rename(from, to)) {
            Ok(()) => {
                out.push(format!("saved the config to {}", path.display()));
                self.saved = text;
                self.autosave = true;
                self.had_file = true;
                self.chosen.clear();
            }
            Err(e) => out.push(format!("could not save the config to {}: {e}", path.display())),
        }
    }
}

#[derive(Clone, Copy)]
struct LockTiming {
    stale: std::time::Duration,
    timeout: std::time::Duration,
}

impl LockTiming {
    const NORMAL: LockTiming = LockTiming { stale: std::time::Duration::from_secs(3), timeout: std::time::Duration::from_secs(6) };
}

// The lock on the config for the length of one save: a file beside it that a save makes, and
// removes when it is done. One that a program left behind (it died in the middle) is old, and the
// next save takes it over.
struct Lock(PathBuf);

impl Lock {
    fn take(path: &Path, timing: LockTiming) -> std::io::Result<Lock> {
        let mut file = path.as_os_str().to_owned();
        file.push(".lock");
        let file = PathBuf::from(file);
        let began = std::time::Instant::now();
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", std::process::id());
                    return Ok(Lock(file));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok());
                    if age.is_some_and(|age| age > timing.stale) {
                        let _ = std::fs::remove_file(&file);
                        continue;
                    }
                    if began.elapsed() >= timing.timeout {
                        return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "another save of the config did not finish"));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// Writes the text to a new file beside the config, then puts it in the config's place. The old
// file stays as it was until the new one is complete. The new file's name has the process id,
// so two clients saving at once write different files. rename replaces an existing file on
// Windows and Linux.
fn write_safely(path: &Path, text: &str, replace: impl Fn(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.new", std::process::id()));
    let temp = PathBuf::from(temp);
    // Fails if the file is there already, so a file this save did not make is never removed
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| replace(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cvar::Cvar;

    fn path(windows: bool, vars: &[(&str, &str)]) -> Result<PathBuf, String> {
        path_for(windows, |name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| OsString::from(v)))
    }

    #[test]
    fn the_two_search_switches_read_as_the_one_setting_and_are_not_written_back() {
        let help = |text: &str| value_in(text, "team_search_help");
        for (text, want) in [
            ("team_search_hint 0\nteam_search_known 0\n", Some("off")),
            ("team_search_known 0\n", Some("rough")),
            ("team_search_hint 1\nTEAM_SEARCH_KNOWN false\n", Some("rough")),
            ("team_search_hint 0\nteam_search_known 1\n", Some("exact")),
            ("team_search_hint 0\n", Some("exact")),
            ("hud_scale 1\n", None),
            // The new name, once saved, is the one that counts
            ("team_search_help off\nteam_search_known 1\n", Some("off")),
            ("team_search_hint 0\nteam_search_help rough\n", Some("rough")),
        ] {
            assert_eq!(help(text).as_deref(), want, "{text:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.cfg");
        std::fs::write(&cfg, "team_search_hint 0\nteam_search_known 0\n").unwrap();
        set_values(&cfg, &[("hud_scale", "1.5")]).unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(!text.contains("team_search_hint") && !text.contains("team_search_known"), "{text:?}");
        assert_eq!((help(&text).as_deref(), value_in(&text, "hud_scale").as_deref()), (Some("off"), Some("1.5")));
    }

    #[test]
    fn the_two_fall_switches_read_as_the_one_setting_and_are_not_written_back() {
        let man = |text: &str| value_in(text, "man_down");
        // Every pair of the old switches, each absent, off or on (both were off unless a line said on)
        for (call, feed, want) in [
            (None, None, None),
            (None, Some("0"), Some("off")),
            (None, Some("1"), Some("lines")),
            (Some("0"), None, Some("off")),
            (Some("0"), Some("0"), Some("off")),
            (Some("0"), Some("1"), Some("lines")),
            (Some("1"), None, Some("voice")),
            (Some("1"), Some("0"), Some("voice")),
            (Some("1"), Some("1"), Some("lines")),
        ] {
            let mut text = String::new();
            text.extend(call.map(|v| format!("man_down_call {v}\n")));
            text.extend(feed.map(|v| format!("sp_feed {v}\n")));
            assert_eq!(man(&text).as_deref(), want, "{text:?}");
        }
        assert_eq!(man("SP_FEED true\n").as_deref(), Some("lines"));
        // The new name, once saved, is the one that counts
        assert_eq!(man("man_down off\nsp_feed 1\n").as_deref(), Some("off"));
        assert_eq!(man("man_down_call 1\nman_down lines\n").as_deref(), Some("lines"));
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.cfg");
        std::fs::write(&cfg, "man_down_call 1\nsp_feed 1\nteam_search_known 0\n").unwrap();
        set_values(&cfg, &[("hud_scale", "1.5")]).unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(!text.contains("man_down_call") && !text.contains("sp_feed") && !text.contains("team_search_known"), "{text:?}");
        assert_eq!((man(&text).as_deref(), value_in(&text, "team_search_help").as_deref()), (Some("lines"), Some("rough")));
    }

    #[test]
    fn the_path_follows_the_platform() {
        // An absolute path on the platform the tests run on
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let (appdata, xdg, home) = (format!("{root}appdata"), format!("{root}xdg"), format!("{root}home"));
        let all = [("APPDATA", appdata.as_str()), ("XDG_CONFIG_HOME", xdg.as_str()), ("HOME", home.as_str())];
        let under = |dir: &Path| Ok(dir.join("rogue-reborn").join("config.cfg"));
        assert_eq!(path(true, &all), under(Path::new(&appdata)));
        assert_eq!(path(false, &all), under(Path::new(&xdg)));
        assert_eq!(path(false, &[("XDG_CONFIG_HOME", ""), ("HOME", &home)]), under(&Path::new(&home).join(".config")));
        assert!(path(true, &[]).is_err());
        assert!(path(false, &[("HOME", "relative")]).is_err());
    }

    #[test]
    fn a_value_is_read_from_the_config_text() {
        let text = "bind R use\ngamma 0.8\nsensitivity \"0.2\"\ngamma \"1.1\"\n";
        assert_eq!(value_in(text, "gamma").as_deref(), Some("1.1"));
        assert_eq!(value_in(text, "sensitivity").as_deref(), Some("0.2"));
        assert_eq!(value_in(text, "fov"), None);
        assert_eq!(value_in("gammas 3\n", "gamma"), None);
    }

    struct Game {
        sensitivity: f32,
        fov: f32,
    }

    // A console with no default bindings, since those need the game's settings
    fn console() -> (Console<Game>, Game) {
        let mut c = Console::default();
        c.add_cvar(Cvar::float("sensitivity", "degrees per cursor unit", 0.1, (0.0, 10.0), true, |g: &mut Game| &mut g.sensitivity).archived().original());
        c.add_cvar(Cvar::float("fov", "degrees", 90.0, (30.0, 150.0), true, |g: &mut Game| &mut g.fov).archived().original());
        (c, Game { sensitivity: 0.1, fov: 90.0 })
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-config-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_chosen_setting_is_written_though_it_is_as_it_was_loaded() {
        let dir = scratch("chosen");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.cfg");
        std::fs::write(&path, "fov 90\n").unwrap();
        let (mut c, mut g) = console();
        let mut out = Vec::new();
        let mut file = ConfigFile::new(Ok(path.clone()));
        file.load(&mut c, &mut g, &mut out);
        // another window of the program writes meanwhile
        std::fs::write(&path, "fov 100\n").unwrap();
        file.keep(&["fov"]);
        assert!(file.unsaved(&c, &mut g));
        file.save(&c, &mut g, &mut out);
        assert_eq!(saved_value(&Ok(path.clone()), "fov"), None, "at its default it has no line: {out:?}");
        assert!(!file.unsaved(&c, &mut g));
        // One that is not its default is written over the other's too
        c.run(&mut g, "fov 95", &mut out);
        file.save(&c, &mut g, &mut out);
        std::fs::write(&path, "fov 100\n").unwrap();
        file.keep(&["fov"]);
        file.save(&c, &mut g, &mut out);
        assert_eq!(saved_value(&Ok(path), "fov").as_deref(), Some("95"), "{out:?}");
    }

    #[test]
    fn a_save_loads_back_and_a_missing_file_is_no_error() {
        let dir = scratch("roundtrip");
        let path = dir.join("sub").join("config.cfg");
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(!file.unsaved(&c, &mut g));

        let mut run = |line: &str| c.run(&mut g, line, &mut out);
        run("bind UPARROW +forward");
        run("bind R use");
        run("sensitivity 0.2");
        assert!(file.unsaved(&c, &mut g));
        file.save(&c, &mut g, &mut out);
        assert_eq!(out, [format!("saved the config to {}", path.display())]);
        assert!(!file.unsaved(&c, &mut g));

        let (mut d, mut h) = console();
        let mut out = Vec::new();
        ConfigFile::new(Ok(path)).load(&mut d, &mut h, &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(d.config(&mut h), c.config(&mut g));
        assert_eq!(h.sensitivity, 0.2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_game_dir_is_saved_and_read_back() {
        let dir = scratch("game-dir");
        let path = dir.join("config.cfg");
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        c.run(&mut g, "sensitivity 0.2", &mut out);
        let install = PathBuf::from("games/Rogue Spear");
        file.game_dir = Some(install.clone());
        assert!(file.unsaved(&c, &mut g));
        file.save(&c, &mut g, &mut out);
        assert_eq!(saved_game_dir(&path), Some(install.clone()));

        let (mut d, mut h) = console();
        let mut out = Vec::new();
        let mut again = ConfigFile::new(Ok(path));
        again.load(&mut d, &mut h, &mut out);
        assert!(out.is_empty(), "the console should not see the game_dir line: {out:?}");
        assert_eq!(again.game_dir, Some(install));
        assert_eq!(h.sensitivity, 0.2);
        assert!(!again.unsaved(&d, &mut h));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_keeps_a_setting_another_program_wrote_after_the_config_was_loaded() {
        // The config-loss bug: a game that ran while the file was edited saved its whole state over
        // the edit, so a setting put in the file meanwhile (handling modern) was gone
        let dir = scratch("stale-base");
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "sensitivity 0.3\n").unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        // Another program adds a setting while this one runs
        std::fs::write(&path, "sensitivity 0.3\nfov 100\n").unwrap();
        // This one changes a different setting and saves
        c.run(&mut g, "sensitivity 0.5", &mut out);
        assert!(file.unsaved(&c, &mut g));
        file.save(&c, &mut g, &mut out);
        let (mut d, mut h) = console();
        let mut back = ConfigFile::new(Ok(path.clone()));
        back.load(&mut d, &mut h, &mut Vec::new());
        assert_eq!((h.sensitivity, h.fov), (0.5, 100.0), "{}", std::fs::read_to_string(&path).unwrap());
        // What this one put back to the default goes from the file
        c.run(&mut g, "sensitivity 0.1", &mut out);
        std::fs::write(&path, "sensitivity 0.5\nfov 100\n").unwrap();
        file.save(&c, &mut g, &mut out);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("sensitivity") && text.contains("fov 100"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merging_a_save_into_the_file_keeps_lines_this_program_did_not_change() {
        let plain = |n: &str| n.to_string();
        let merged = merge_saved("a 1\nb 2\nbind K use\n", "a 1\nb 3\nbind K use\nc 4\n", Some("a 9\nb 2\nbind K use\nbind L fire\n"), &plain, &[]);
        assert_eq!(merged, "a 9\nb 3\nbind K use\nbind L fire\nc 4\n");
        // A bind changed, one taken off, and a comment line that is the file's own
        let merged = merge_saved("bind K use\nbind M map\n", "bind K fire\n", Some("// mine\nbind K use\nbind M map\nbind Q x\n"), &plain, &[]);
        assert_eq!(merged, "// mine\nbind K fire\nbind Q x\n");
        // No file yet: this program's text
        assert_eq!(merge_saved("", "a 1\n", None, &plain, &[]), "a 1\n");
    }

    // A config file with `initial` in it, loaded; then `theirs` written over it (another program),
    // `lines` run in the console, and the config saved. Returns the file's text after, and the output.
    fn save_after(initial: &str, theirs: Option<&str>, lines: &[&str]) -> (String, Vec<String>) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = scratch(&format!("after-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, initial).unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        if let Some(theirs) = theirs {
            std::fs::write(&path, theirs).unwrap();
        }
        out.clear();
        for line in lines {
            c.run(&mut g, line, &mut out);
        }
        file.save(&c, &mut g, &mut out);
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        let _ = std::fs::remove_dir_all(&dir);
        (text, out)
    }

    // The console a start reads `text` into
    fn loaded(text: &str) -> (Console<Game>, Game) {
        let (mut c, mut g) = console();
        c.load(&mut g, text, "config.cfg", &mut Vec::new());
        (c, g)
    }

    fn bound_to(c: &Console<Game>, input: crate::binds::Input) -> Option<String> {
        c.bindings().get(input).map(|t| c.target_text(t))
    }

    #[test]
    fn a_rebind_replaces_the_old_line_whatever_its_spelling() {
        use crate::binds::Input;
        let (text, _) = save_after("bind home reload\nbind HOME reload\n", None, &["bind HOME use"]);
        let (c, _) = loaded(&text);
        assert_eq!(bound_to(&c, Input::Home).as_deref(), Some("use"), "{text}");
        assert!(!text.contains("reload"), "{text}");
        // A key put back to its built-in state takes every spelling of its lines out
        let (text, _) = save_after("bind home reload\nbind HOME reload\n", None, &["unbind HOME"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::Home), None, "{text}");
        assert!(!text.to_ascii_lowercase().contains("home"), "{text}");
        // A quoted key name
        let (text, _) = save_after("bind \"home\" reload\n", None, &["bind HOME use"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::Home).as_deref(), Some("use"), "{text}");
        assert!(!text.contains("reload"), "{text}");
    }

    #[test]
    fn a_setting_is_replaced_whatever_the_case_of_its_name_or_a_byte_order_mark() {
        let (text, _) = save_after("FOV 100\n", None, &["fov 95"]);
        assert_eq!(loaded(&text).1.fov, 95.0, "{text}");
        let (text, _) = save_after("\u{feff}fov 100\n", None, &["fov 95"]);
        assert_eq!(loaded(&text).1.fov, 95.0, "{text}");
        let (text, _) = save_after("\"fov\" 100\nSENSITIVITY 0.3\n", None, &["fov 95"]);
        let (_, g) = loaded(&text);
        assert_eq!((g.fov, g.sensitivity), (95.0, 0.3), "{text}");
        assert_eq!(text.lines().filter(|l| l.to_ascii_lowercase().contains("fov")).count(), 1, "{text}");
    }

    #[test]
    fn a_rebind_stays_after_the_reset_it_followed() {
        use crate::binds::Input;
        let (text, _) = save_after("bind HOME reload\nbinddefaults\nbind HOME reload\n", None, &["bind HOME use"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::Home).as_deref(), Some("use"), "{text}");
        // A key whose last operation is an unbind
        let (text, _) = save_after("bind END reload\nbinddefaults\nunbind END\n", None, &["bind END use"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::End).as_deref(), Some("use"), "{text}");
        let (text, _) = save_after("bind HOME reload\nbinddefaults\nbind HOME reload\nunbind HOME\n", None, &["bind HOME use"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::Home).as_deref(), Some("use"), "{text}");
        // A key bound for the first time goes after the reset too
        let (text, _) = save_after("binddefaults\n", None, &["bind INSERT use"]);
        assert_eq!(bound_to(&loaded(&text).0, Input::Insert).as_deref(), Some("use"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn a_config_that_cannot_be_read_when_saving_is_left_as_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("read-error");
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "fov 100\n").unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_ok() {
            // Running as a user that reads anything: nothing to test
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        c.run(&mut g, "sensitivity 0.2", &mut out);
        out.clear();
        file.save(&c, &mut g, &mut out);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fov 100\n");
        assert!(out.iter().any(|l| l.contains("could not read")), "{out:?}");
        assert!(!out.iter().any(|l| l.starts_with("saved")), "{out:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_emptied_or_deleted_config_gets_only_this_programs_changes() {
        let (text, _) = save_after("fov 100\nsensitivity 0.3\n", Some(""), &["sensitivity 0.5"]);
        let (_, g) = loaded(&text);
        assert_eq!((g.fov, g.sensitivity), (90.0, 0.5), "{text}");
        let (text, _) = save_after("fov 100\nsensitivity 0.3\n", Some("  \n"), &["sensitivity 0.5"]);
        assert_eq!(loaded(&text).1.fov, 90.0, "{text}");
        // Deleted
        let dir = scratch("deleted");
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "fov 100\nsensitivity 0.3\n").unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        std::fs::remove_file(&path).unwrap();
        c.run(&mut g, "sensitivity 0.5", &mut out);
        file.save(&c, &mut g, &mut out);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!((loaded(&text).1.fov, loaded(&text).1.sensitivity), (90.0, 0.5), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_line_keeps_its_comment_when_the_save_changes_it() {
        let (text, _) = save_after("fov 100 // wide monitor\nbind HOME reload // my key\n", None, &["fov 105", "bind HOME use"]);
        assert_eq!(text, "fov 105 // wide monitor\nbind HOME use // my key\n");
    }

    #[test]
    fn a_save_waits_for_another_save_and_leaves_the_file_when_it_cannot_lock() {
        use std::time::Duration;
        let dir = scratch("lock");
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "fov 100\n").unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        c.run(&mut g, "sensitivity 0.5", &mut out);
        out.clear();
        // Another save holds the lock
        let lock = dir.join("config.cfg.lock");
        std::fs::write(&lock, "someone").unwrap();
        file.save_timed(&c, &mut g, &mut out, LockTiming { stale: Duration::from_secs(60), timeout: Duration::from_millis(100) });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fov 100\n");
        assert!(out.iter().any(|l| l.contains("could not save")), "{out:?}");
        assert!(lock.exists(), "a lock this save did not make stays");
        assert!(file.unsaved(&c, &mut g));
        // A lock left by a program that died is taken over
        let old = std::time::SystemTime::now() - Duration::from_secs(600);
        std::fs::OpenOptions::new().write(true).open(&lock).unwrap().set_modified(old).unwrap();
        out.clear();
        file.save_timed(&c, &mut g, &mut out, LockTiming { stale: Duration::from_secs(60), timeout: Duration::from_millis(100) });
        assert!(out.iter().any(|l| l.starts_with("saved")), "{out:?}");
        assert!(!lock.exists(), "the save's own lock is gone");
        assert_eq!(loaded(&std::fs::read_to_string(&path).unwrap()).1.sensitivity, 0.5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_programs_saving_at_once_keep_each_others_settings() {
        let dir = scratch("race");
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "// start\n").unwrap();
        let workers: Vec<_> = ["fov", "sensitivity"].into_iter().map(|name| {
            let path = path.clone();
            std::thread::spawn(move || {
                let (mut c, mut g) = console();
                let mut file = ConfigFile::new(Ok(path));
                let mut out = Vec::new();
                file.load(&mut c, &mut g, &mut out);
                for round in 0..40 {
                    let v = if name == "fov" { 100 + round } else { 3 + round % 5 };
                    c.run(&mut g, &format!("{name} {v}"), &mut out);
                    // A busy disk can hold one save for longer than `NORMAL` waits: the race is tested here, not the disk
                    file.save_timed(&c, &mut g, &mut out, LockTiming { stale: std::time::Duration::from_secs(600), timeout: std::time::Duration::from_secs(600) });
                }
                out
            })
        }).collect();
        for w in workers {
            let out = w.join().unwrap();
            assert!(out.iter().all(|l| l.starts_with("saved")), "{out:?}");
        }
        let (_, g) = loaded(&std::fs::read_to_string(&path).unwrap());
        assert_eq!((g.fov, g.sensitivity), (139.0, 7.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_save_leaves_the_old_file() {
        let dir = scratch("failed");
        let path = dir.join("config.cfg");
        write_safely(&path, "sensitivity 0.3\n", |from, to| std::fs::rename(from, to)).unwrap();
        // A file someone else left beside the config is not touched
        let other = dir.join("config.cfg.new");
        std::fs::write(&other, "theirs").unwrap();
        let failed = write_safely(&path, "sensitivity 0.4\n", |_, _| Err(std::io::Error::other("the disk is full")));
        assert_eq!(failed.unwrap_err().to_string(), "the disk is full");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "sensitivity 0.3\n");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_that_could_not_be_read_is_not_replaced_on_exit() {
        let dir = scratch("unreadable");
        // A folder where the file should be cannot be read as a file
        let path = dir.join("config.cfg");
        std::fs::create_dir_all(&path).unwrap();
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Ok(path));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        assert!(out[0].starts_with("could not read the config"), "{out:?}");
        c.run(&mut g, "sensitivity 0.2", &mut out);
        assert!(!file.unsaved(&c, &mut g));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_path_it_runs_on_the_defaults_and_says_why_it_cannot_save() {
        let (mut c, mut g) = console();
        let mut file = ConfigFile::new(Err("APPDATA is not set".to_string()));
        let mut out = Vec::new();
        file.load(&mut c, &mut g, &mut out);
        assert!(out.is_empty());
        file.save(&c, &mut g, &mut out);
        assert_eq!(out, ["cannot save the config: APPDATA is not set"]);
    }

    #[test]
    fn a_missions_load_is_silent_with_either_music_setting_off() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("rr.cfg");
        let volume = |text: &str| {
            std::fs::write(&config, text).unwrap();
            load_music_volume(&Ok(config.clone()))
        };
        assert_eq!(volume(""), Some(1.0));
        assert_eq!(volume("menu_music_volume 0.5\n"), Some(0.5));
        assert_eq!(volume("music 0\n"), None, "ACTION MUSIC off");
        assert_eq!(volume("menu_music 0\n"), None, "MENU MUSIC off");
        assert_eq!(load_music_volume(&Err("no config".to_string())), Some(1.0), "the defaults");
    }
}
