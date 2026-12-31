//! Console settings (cvars), read and changed by name.
//!
//! A cvar's value lives in a field of the game's own struct. The cvar reaches it through an
//! accessor function, so the game reads its settings as plain fields.

use std::fmt;

use crate::command::quote;

pub enum Kind<T> {
    Bool { get: fn(&mut T) -> &mut bool, default: bool },
    /// A choice from 0 to count - 1. The count can change at run time. A count of 0 means
    /// there is nothing to choose.
    Int { get: fn(&mut T) -> &mut usize, count: fn(&T) -> usize, default: usize },
    /// A finite number up to max. It must be above min, or equal to it if min_open is false.
    Float { get: fn(&mut T) -> &mut f32, min: f32, max: f32, min_open: bool, default: f32 },
    /// One of a list of names, which can change at run time (a folder's names, say). The value is
    /// the name itself, so a saved choice does not move when the list does. The names last for
    /// the run.
    Name { get: fn(&mut T) -> &mut &'static str, names: fn() -> &'static [&'static str], default: &'static str },
    /// Free text that `check` accepts (an empty one is a valid value when `check` says so). The
    /// value is kept for the run, as a name is, so a value is `Copy`; a text set again to a value
    /// it had before costs nothing more. Meant for a console list, not for a long text.
    Text { get: fn(&mut T) -> &mut &'static str, default: &'static str, check: fn(&str) -> Result<(), String> },
}

/// Where a setting comes from: the original game's own, or an enhancement of ours. A first start
/// can offer the original's settings (each enhancement at its `original` value; the original's
/// own settings left as they are) or the enhanced ones (each enhancement at its `enhanced` value).
/// An enhancement's built-in default is not always its original value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Original,
    /// Two values, as the console takes them: the one that plays as the original game does, and
    /// the one the enhanced settings choose
    Enhancement { original: &'static str, enhanced: &'static str },
}

pub struct Cvar<T> {
    pub name: &'static str,
    pub description: &'static str,
    // Saved to the config file
    pub archived: bool,
    pub kind: Kind<T>,
    // Runs after the value changes. It can return a line to show.
    pub hook: Option<fn(&mut T) -> Option<String>>,
    /// The names of an int's values, in order, which the console accepts in place of the number;
    /// for a name, how the options window shows each of its names, in order
    pub choices: &'static [&'static str],
    // Declared by original or enhancement; every saved setting declares it
    origin: Option<Origin>,
    /// Old names of a name's values that a saved config or a command still gives: (old, current)
    pub aliases: &'static [(&'static str, &'static str)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CvarId(u16);

/// A yes or no as a setting's text says it: 1, 0, true or false in any case
pub fn parse_bool(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ if text.eq_ignore_ascii_case("false") => Some(false),
        _ if text.eq_ignore_ascii_case("true") => Some(true),
        _ => None,
    }
}

/// A cvar value. Cvars::set checks it before storing it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(usize),
    Float(f32),
    Name(&'static str),
    Text(&'static str),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Bool(v) => write!(f, "{}", *v as u8),
            Value::Int(v) => write!(f, "{v}"),
            Value::Float(v) => write!(f, "{v}"),
            Value::Name(v) | Value::Text(v) => write!(f, "{v}"),
        }
    }
}

impl<T> Cvar<T> {
    pub fn bool(name: &'static str, description: &'static str, default: bool, get: fn(&mut T) -> &mut bool) -> Self {
        Cvar { name, description, archived: false, kind: Kind::Bool { get, default }, hook: None, choices: &[], origin: None, aliases: &[] }
    }

    pub fn int(name: &'static str, description: &'static str, default: usize, count: fn(&T) -> usize, get: fn(&mut T) -> &mut usize) -> Self {
        Cvar { name, description, archived: false, kind: Kind::Int { get, count, default }, hook: None, choices: &[], origin: None, aliases: &[] }
    }

    pub fn float(name: &'static str, description: &'static str, default: f32, range: (f32, f32), min_open: bool, get: fn(&mut T) -> &mut f32) -> Self {
        Cvar { name, description, archived: false, kind: Kind::Float { get, min: range.0, max: range.1, min_open, default }, hook: None, choices: &[], origin: None, aliases: &[] }
    }

    pub fn pick(name: &'static str, description: &'static str, default: &'static str, names: fn() -> &'static [&'static str], get: fn(&mut T) -> &mut &'static str) -> Self {
        Cvar { name, description, archived: false, kind: Kind::Name { get, names, default }, hook: None, choices: &[], origin: None, aliases: &[] }
    }

    /// A text that `check` accepts, starting as `default`
    pub fn text(name: &'static str, description: &'static str, default: &'static str, check: fn(&str) -> Result<(), String>, get: fn(&mut T) -> &mut &'static str) -> Self {
        Cvar { name, description, archived: false, kind: Kind::Text { get, default, check }, hook: None, choices: &[], origin: None, aliases: &[] }
    }

    pub fn archived(mut self) -> Self {
        self.archived = true;
        self
    }

    /// The setting is the original game's own (its built-in default is the original's)
    pub fn original(mut self) -> Self {
        self.origin = Some(Origin::Original);
        self
    }

    /// The setting is an enhancement of ours: `original` (as the console takes it) is the value
    /// that plays as the original game does, `enhanced` the value the enhanced settings choose
    pub fn enhancement(mut self, original: &'static str, enhanced: &'static str) -> Self {
        self.origin = Some(Origin::Enhancement { original, enhanced });
        self
    }

    /// Where the setting comes from; one that declares nothing (a debug switch, never saved)
    /// counts as the original's
    pub fn origin(&self) -> Origin {
        self.origin.unwrap_or(Origin::Original)
    }

    /// Whether the setting declared where it comes from
    pub fn declares_origin(&self) -> bool {
        self.origin.is_some()
    }

    pub fn choices(mut self, names: &'static [&'static str]) -> Self {
        self.choices = names;
        self
    }

    /// Old names of this name's values, still taken: a config saved before a value was renamed keeps working
    pub fn aliases(mut self, aliases: &'static [(&'static str, &'static str)]) -> Self {
        self.aliases = aliases;
        self
    }

    pub fn on_change(mut self, hook: fn(&mut T) -> Option<String>) -> Self {
        self.hook = Some(hook);
        self
    }

    pub fn current(&self, t: &mut T) -> Value {
        match &self.kind {
            Kind::Bool { get, .. } => Value::Bool(*get(t)),
            Kind::Int { get, .. } => Value::Int(*get(t)),
            Kind::Float { get, .. } => Value::Float(*get(t)),
            Kind::Name { get, .. } => Value::Name(*get(t)),
            Kind::Text { get, .. } => Value::Text(*get(t)),
        }
    }

    pub fn default(&self) -> Value {
        match self.kind {
            Kind::Bool { default, .. } => Value::Bool(default),
            Kind::Int { default, .. } => Value::Int(default),
            Kind::Float { default, .. } => Value::Float(default),
            Kind::Name { default, .. } => Value::Name(default),
            Kind::Text { default, .. } => Value::Text(default),
        }
    }

    // The accepted values, for error messages
    pub fn accepts(&self, t: &T) -> String {
        match &self.kind {
            Kind::Bool { .. } => "0 or 1".to_string(),
            Kind::Int { count, .. } => match count(t) {
                0 => "nothing, as there is nothing to choose".to_string(),
                1 => "0".to_string(),
                n => format!("a whole number from 0 to {}", n - 1),
            },
            Kind::Name { names, .. } => format!("one of: {}", names().join(", ")),
            Kind::Text { .. } => "a list of words".to_string(),
            Kind::Float { min, max, min_open: true, .. } => format!("a number above {min} and up to {max}"),
            Kind::Float { min, max, .. } => format!("a number from {min} to {max}"),
        }
    }

    fn refuse(&self, t: &T, text: &str) -> String {
        format!("\"{}\" cannot be {}: it accepts {}", self.name, quote(text), self.accepts(t))
    }
}

fn fits<T>(kind: &Kind<T>, t: &T, value: Value) -> bool {
    match (kind, value) {
        (Kind::Bool { .. }, Value::Bool(_)) => true,
        (Kind::Int { count, .. }, Value::Int(v)) => v < count(t),
        (Kind::Name { names, .. }, Value::Name(v)) => names().contains(&v),
        (Kind::Text { check, .. }, Value::Text(v)) => check(v).is_ok(),
        (Kind::Float { min, max, min_open, .. }, Value::Float(v)) => v.is_finite() && v <= *max && (v > *min || (!min_open && v == *min)),
        _ => false,
    }
}

/// `text` for the rest of the run: the same text again is the same string, so a setting that is
/// changed often (or by a script, every frame) leaves one copy
fn keep(text: &str) -> &'static str {
    static KEPT: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    match kept.iter().find(|k| **k == text) {
        Some(k) => k,
        None => {
            let k: &'static str = Box::leak(text.to_string().into_boxed_str());
            kept.push(k);
            k
        }
    }
}

pub struct Cvars<T> {
    list: Vec<Cvar<T>>,
}

impl<T> Default for Cvars<T> {
    fn default() -> Self {
        Cvars { list: Vec::new() }
    }
}

impl<T> Cvars<T> {
    // Panics on a duplicate or malformed name. Names are lower case with no spaces.
    pub fn register(&mut self, cvar: Cvar<T>) -> CvarId {
        let name = cvar.name;
        assert!(!name.is_empty() && !name.starts_with('+') && !name.starts_with("//") && !name.contains(|c: char| c.is_whitespace() || c.is_ascii_uppercase() || c == '"' || c == '\\'), "bad cvar name {name:?}");
        assert!(self.find(name).is_none(), "cvar {name:?} registered twice");
        self.list.push(cvar);
        CvarId(u16::try_from(self.list.len() - 1).expect("too many cvars"))
    }

    pub fn find(&self, name: &str) -> Option<CvarId> {
        let at = self.list.iter().position(|c| c.name.eq_ignore_ascii_case(name))?;
        Some(CvarId(at as u16))
    }

    pub fn get(&self, id: CvarId) -> &Cvar<T> {
        &self.list[id.0 as usize]
    }

    // In the order registered
    pub fn iter(&self) -> impl Iterator<Item = &Cvar<T>> {
        self.list.iter()
    }

    pub fn query(&self, id: CvarId, t: &mut T) -> String {
        let c = self.get(id);
        format!("\"{}\" is \"{}\" (default \"{}\") - {}", c.name, c.current(t), c.default(), c.description)
    }

    pub fn parse(&self, id: CvarId, t: &T, text: &str) -> Result<Value, String> {
        let c = self.get(id);
        let value = match &c.kind {
            Kind::Bool { .. } => parse_bool(text).map(Value::Bool),
            // An int's range can depend on the map, so set checks it. A key bound on one map
            // then still works on another.
            Kind::Int { .. } => text.parse::<usize>().ok().or_else(|| c.choices.iter().position(|n| n.eq_ignore_ascii_case(text))).map(Value::Int),
            // A name in any case, or its number in the list
            Kind::Name { names, .. } => names().iter().copied().find(|n| n.eq_ignore_ascii_case(text))
                .or_else(|| c.aliases.iter().find(|(old, _)| old.eq_ignore_ascii_case(text)).and_then(|(_, now)| names().iter().copied().find(|n| n == now)))
                .or_else(|| text.parse::<usize>().ok().and_then(|i| names().get(i).copied())).map(Value::Name),
            Kind::Float { .. } => text.parse::<f32>().ok().map(Value::Float).filter(|v| fits(&c.kind, t, *v)),
            // The check says what is wrong with a text, which is more use than a list of accepted ones
            Kind::Text { check, .. } => {
                check(text).map_err(|why| format!("\"{}\" cannot be {}: {why}", c.name, quote(text)))?;
                Some(Value::Text(keep(text)))
            }
        };
        value.ok_or_else(|| c.refuse(t, text))
    }

    // Checks the value's range, which parse leaves to it for an int. Runs the hook only if the
    // value changed.
    pub fn set(&self, id: CvarId, t: &mut T, value: Value, out: &mut Vec<String>) -> Result<(), String> {
        let c = self.get(id);
        if !fits(&c.kind, t, value) {
            return Err(c.refuse(t, &value.to_string()));
        }
        if c.current(t) == value {
            return Ok(());
        }
        match (&c.kind, value) {
            (Kind::Bool { get, .. }, Value::Bool(v)) => *get(t) = v,
            (Kind::Int { get, .. }, Value::Int(v)) => *get(t) = v,
            (Kind::Float { get, .. }, Value::Float(v)) => *get(t) = v,
            (Kind::Name { get, .. }, Value::Name(v)) => *get(t) = v,
            (Kind::Text { get, .. }, Value::Text(v)) => *get(t) = v,
            _ => unreachable!("fits refuses a value of another kind"),
        }
        out.extend(c.hook.and_then(|hook| hook(t)));
        Ok(())
    }

    pub fn check_toggle(&self, id: CvarId) -> Result<(), String> {
        match self.get(id).kind {
            Kind::Float { .. } => Err(format!("\"{}\" is a number and cannot be toggled", self.get(id).name)),
            Kind::Text { .. } => Err(format!("\"{}\" is a text and cannot be toggled", self.get(id).name)),
            _ => Ok(()),
        }
    }

    pub fn toggle(&self, id: CvarId, t: &mut T, out: &mut Vec<String>) -> Result<(), String> {
        self.check_toggle(id)?;
        let c = self.get(id);
        let next = match (&c.kind, c.current(t)) {
            (Kind::Int { count, .. }, Value::Int(v)) => match count(t) {
                0 => return Err(format!("\"{}\" has nothing to choose", c.name)),
                n => Value::Int((v + 1) % n),
            },
            (Kind::Name { names, .. }, Value::Name(v)) => {
                let list = names();
                Value::Name(list[(list.iter().position(|n| *n == v).unwrap_or(0) + 1) % list.len()])
            }
            (_, Value::Bool(v)) => Value::Bool(!v),
            _ => unreachable!("check_toggle refuses floats and texts"),
        };
        self.set(id, t, next, out)
    }
}

/// rr's settings as data, for a program that has no console of its own (the launcher): each setting's name, line,
/// kind with its range or choices and default, and origin. rr prints it (`rr --cvar-table`), the launcher reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub entries: Vec<TableEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableEntry {
    pub name: String,
    pub description: String,
    pub archived: bool,
    pub origin: TableOrigin,
    pub kind: TableKind,
}

/// Where a setting comes from, as `Origin`, with None for one that declares nothing
#[derive(Clone, Debug, PartialEq)]
pub enum TableOrigin {
    None,
    Original,
    Enhancement { original: String, enhanced: String },
}

/// A setting's kind as `Kind`, with its values instead of its accessors
#[derive(Clone, Debug, PartialEq)]
pub enum TableKind {
    Bool { default: bool },
    Float { min: f32, max: f32, min_open: bool, default: f32 },
    /// `count` choices now; `choices` their names when it has them
    Int { count: usize, default: usize, choices: Vec<String> },
    /// The names, and how each is shown (`choices`, or the names)
    Name { default: String, names: Vec<String>, choices: Vec<String> },
    Text { default: String },
}

// The table's text: a line a setting, its fields split by tabs, a list's items by `|`
const FIELD: char = '\t';
const ITEM: char = '|';

impl Table {
    /// The table of `cvars`, their counts and lists as they are for `t` now
    pub fn of<T>(cvars: &Cvars<T>, t: &mut T) -> Table {
        let entries = cvars.iter().map(|c| {
            let kind = match &c.kind {
                Kind::Bool { default, .. } => TableKind::Bool { default: *default },
                Kind::Float { min, max, min_open, default, .. } => TableKind::Float { min: *min, max: *max, min_open: *min_open, default: *default },
                Kind::Int { count, default, .. } => TableKind::Int { count: count(t), default: *default, choices: c.choices.iter().map(|s| s.to_string()).collect() },
                Kind::Name { names, default, .. } => {
                    let list = names();
                    let shown = if c.choices.len() == list.len() { c.choices } else { list };
                    TableKind::Name { default: default.to_string(), names: list.iter().map(|s| s.to_string()).collect(), choices: shown.iter().map(|s| s.to_string()).collect() }
                }
                Kind::Text { default, .. } => TableKind::Text { default: default.to_string() },
            };
            let origin = match c.origin {
                None => TableOrigin::None,
                Some(Origin::Original) => TableOrigin::Original,
                Some(Origin::Enhancement { original, enhanced }) => TableOrigin::Enhancement { original: original.to_string(), enhanced: enhanced.to_string() },
            };
            TableEntry { name: c.name.to_string(), description: c.description.to_string(), archived: c.archived, origin, kind }
        }).collect();
        Table { entries }
    }

    pub fn get(&self, name: &str) -> Option<&TableEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The table as `rr --cvar-table` prints it
    pub fn text(&self) -> String {
        let clean = |s: &str| s.replace([FIELD, '\n', '\r'], " ");
        let list = |v: &[String]| v.iter().map(|s| clean(s).replace(ITEM, " ")).collect::<Vec<_>>().join(&ITEM.to_string());
        let mut out = String::new();
        for e in &self.entries {
            let origin = match &e.origin {
                TableOrigin::None => "-".to_string(),
                TableOrigin::Original => "original".to_string(),
                TableOrigin::Enhancement { original, enhanced } => format!("enhancement{ITEM}{}{ITEM}{}", clean(original), clean(enhanced)),
            };
            let kind = match &e.kind {
                TableKind::Bool { default } => format!("bool{FIELD}{}", *default as u8),
                TableKind::Float { min, max, min_open, default } => format!("float{FIELD}{min}{FIELD}{max}{FIELD}{}{FIELD}{default}", *min_open as u8),
                TableKind::Int { count, default, choices } => format!("int{FIELD}{count}{FIELD}{default}{FIELD}{}", list(choices)),
                TableKind::Name { default, names, choices } => format!("name{FIELD}{}{FIELD}{}{FIELD}{}", clean(default), list(names), list(choices)),
                TableKind::Text { default } => format!("text{FIELD}{}", clean(default)),
            };
            out.push_str(&[e.name.clone(), clean(&e.description), (e.archived as u8).to_string(), origin, kind].join(&FIELD.to_string()));
            out.push('\n');
        }
        out
    }

    /// The table from its text; a line it cannot read is left out
    pub fn parse(text: &str) -> Table {
        Table { entries: text.lines().filter_map(Self::entry).collect() }
    }

    fn entry(line: &str) -> Option<TableEntry> {
        let f: Vec<&str> = line.split(FIELD).collect();
        let list = |s: &str| if s.is_empty() { Vec::new() } else { s.split(ITEM).map(str::to_string).collect() };
        let origin = match f.get(3)? {
            &"-" => TableOrigin::None,
            &"original" => TableOrigin::Original,
            o => match o.split(ITEM).collect::<Vec<_>>().as_slice() {
                ["enhancement", original, enhanced] => TableOrigin::Enhancement { original: original.to_string(), enhanced: enhanced.to_string() },
                _ => return None,
            },
        };
        // A value that is not one rr could hold leaves the line out: a switch that is neither 0 nor 1, a range that is not
        // finite or runs backwards, a default outside its range, a choice past the count
        let flag = |s: &str| match s {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let kind = match (*f.get(4)?, f.get(5..)?) {
            ("bool", [d]) => TableKind::Bool { default: flag(d)? },
            ("float", [min, max, open, d]) => {
                let (min, max, d): (f32, f32, f32) = (min.parse().ok()?, max.parse().ok()?, d.parse().ok()?);
                let open = flag(open)?;
                if !(min.is_finite() && max.is_finite() && d.is_finite() && min <= max && d >= min && d <= max) {
                    return None;
                }
                TableKind::Float { min, max, min_open: open, default: d }
            }
            ("int", [count, d, choices]) => {
                let (count, d): (usize, usize) = (count.parse().ok()?, d.parse().ok()?);
                if count > 0 && d >= count {
                    return None;
                }
                TableKind::Int { count, default: d, choices: list(choices) }
            }
            ("name", [d, names, choices]) => TableKind::Name { default: d.to_string(), names: list(names), choices: list(choices) },
            ("text", [d]) => TableKind::Text { default: d.to_string() },
            _ => return None,
        };
        Some(TableEntry { name: f[0].to_string(), description: f.get(1)?.to_string(), archived: *f.get(2)? == "1", origin, kind })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct S {
        flag: bool,
        pick: usize,
        picks: usize,
        speed: f32,
        changes: u32,
    }

    fn cvars() -> (Cvars<S>, [CvarId; 3]) {
        let mut c = Cvars::default();
        let flag = c.register(Cvar::bool("flag", "a flag", false, |s: &mut S| &mut s.flag).on_change(|s| {
            s.changes += 1;
            Some("flag changed".to_string())
        }));
        let pick = c.register(Cvar::int("pick", "a choice", 0, |s: &S| s.picks, |s: &mut S| &mut s.pick));
        let speed = c.register(Cvar::float("speed", "a speed", 0.1, (0.0, 10.0), true, |s: &mut S| &mut s.speed).archived());
        (c, [flag, pick, speed])
    }

    fn set(c: &Cvars<S>, id: CvarId, s: &mut S, text: &str) -> Result<Vec<String>, String> {
        let value = c.parse(id, s, text)?;
        let mut out = Vec::new();
        c.set(id, s, value, &mut out)?;
        Ok(out)
    }

    #[test]
    fn names_are_found_in_any_case() {
        let (c, [flag, _, speed]) = cvars();
        assert_eq!(c.find("FLAG"), Some(flag));
        assert_eq!(c.find("speed"), Some(speed));
        assert_eq!(c.find("nosuch"), None);
    }

    #[test]
    fn bool_accepts_words_and_prints_numbers() {
        let (c, [flag, ..]) = cvars();
        let mut s = S::default();
        assert_eq!(set(&c, flag, &mut s, "TRUE").unwrap(), ["flag changed"]);
        assert!(s.flag);
        assert!(c.query(flag, &mut s).contains("\"1\""));
        assert!(set(&c, flag, &mut s, "2").is_err());
        assert!(s.flag);
        assert_eq!(s.changes, 1);
    }

    #[test]
    fn int_stays_in_its_count() {
        let (c, [_, pick, _]) = cvars();
        let mut s = S { picks: 3, ..S::default() };
        set(&c, pick, &mut s, "2").unwrap();
        assert_eq!(s.pick, 2);
        assert!(set(&c, pick, &mut s, "3").is_err());
        assert!(set(&c, pick, &mut s, "-1").is_err());
        assert_eq!(s.pick, 2);
        c.toggle(pick, &mut s, &mut Vec::new()).unwrap();
        assert_eq!(s.pick, 0);
    }

    #[test]
    fn int_rechecks_a_value_kept_from_before() {
        let (c, [_, pick, _]) = cvars();
        let mut s = S { picks: 3, ..S::default() };
        let two = c.parse(pick, &s, "2").unwrap();
        s.picks = 2;
        assert!(c.set(pick, &mut s, two, &mut Vec::new()).is_err());
        assert_eq!(s.pick, 0);
    }

    #[test]
    fn int_with_no_count_refuses() {
        let (c, [_, pick, _]) = cvars();
        let mut s = S::default();
        assert!(set(&c, pick, &mut s, "0").unwrap_err().contains("nothing"));
        assert!(c.toggle(pick, &mut s, &mut Vec::new()).is_err());
    }

    #[test]
    fn text_is_kept_when_its_check_accepts_it_and_refused_with_the_checks_words() {
        fn no_x(text: &str) -> Result<(), String> {
            if text.contains('x') { Err("no x allowed".to_string()) } else { Ok(()) }
        }
        let mut c = Cvars::<(&'static str, u8)>::default();
        let id = c.register(Cvar::text("words", "some words", "", no_x, |s| &mut s.0));
        let mut s = ("", 0);
        assert_eq!(c.get(id).default(), Value::Text(""));
        assert_eq!(c.get(id).current(&mut s), Value::Text(""));
        let value = c.parse(id, &s, "a b").unwrap();
        c.set(id, &mut s, value, &mut Vec::new()).unwrap();
        assert_eq!(s.0, "a b");
        // The same text again is the same string
        assert!(std::ptr::eq(s.0, match c.parse(id, &s, "a b").unwrap() { Value::Text(t) => t, _ => unreachable!() }));
        let bad = c.parse(id, &s, "a x").unwrap_err();
        assert!(bad.contains("no x allowed"), "{bad}");
        assert_eq!(s.0, "a b");
        assert!(c.set(id, &mut s, Value::Text("x"), &mut Vec::new()).is_err());
        assert!(c.check_toggle(id).is_err());
        assert!(!c.get(id).archived);
    }

    #[test]
    fn float_must_be_finite_and_in_range() {
        let (c, [_, _, speed]) = cvars();
        let mut s = S { speed: 0.5, ..S::default() };
        for bad in ["NaN", "inf", "-inf", "infinity", "1e999", "0", "-1", "10.5", "x", ""] {
            assert!(set(&c, speed, &mut s, bad).is_err(), "{bad}");
            assert_eq!(s.speed, 0.5);
        }
        set(&c, speed, &mut s, "10").unwrap();
        assert_eq!(s.speed, 10.0);
        set(&c, speed, &mut s, "0.01").unwrap();
        assert!(c.toggle(speed, &mut s, &mut Vec::new()).is_err());
        assert!(c.check_toggle(speed).is_err());
    }

    #[test]
    fn set_checks_the_value_it_is_given() {
        let (c, [flag, _, speed]) = cvars();
        let mut s = S { speed: 0.5, ..S::default() };
        assert!(c.set(speed, &mut s, Value::Float(f32::NAN), &mut Vec::new()).is_err());
        assert!(c.set(speed, &mut s, Value::Bool(true), &mut Vec::new()).is_err());
        assert!(c.set(flag, &mut s, Value::Float(1.0), &mut Vec::new()).is_err());
        assert_eq!(s.speed, 0.5);
        assert!(!s.flag);
    }

    #[test]
    fn the_hook_runs_only_on_a_change() {
        let (c, [flag, ..]) = cvars();
        let mut s = S::default();
        assert_eq!(set(&c, flag, &mut s, "1").unwrap(), ["flag changed"]);
        assert!(set(&c, flag, &mut s, "1").unwrap().is_empty());
        assert_eq!(s.changes, 1);
    }

    #[test]
    #[should_panic]
    fn a_name_that_reads_as_a_comment_is_a_bug() {
        let (mut c, _) = cvars();
        c.register(Cvar::bool("//flag", "a comment", false, |s: &mut S| &mut s.flag));
    }

    #[test]
    fn values_print_as_they_parse() {
        let (c, [flag, _, speed]) = cvars();
        let s = S::default();
        for (id, text) in [(flag, "1"), (flag, "0"), (speed, "0.1"), (speed, "0.15"), (speed, "7.123457")] {
            assert_eq!(c.parse(id, &s, text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn a_setting_says_whether_it_is_the_originals_or_an_enhancement() {
        let plain = Cvar::bool("plain", "a debug switch", false, |s: &mut S| &mut s.flag);
        assert!(!plain.declares_origin());
        assert_eq!(plain.origin(), Origin::Original);
        let original = Cvar::bool("original", "the original's", true, |s: &mut S| &mut s.flag).archived().original();
        assert!(original.declares_origin());
        assert_eq!(original.origin(), Origin::Original);
        let enhanced = Cvar::float("enhanced", "ours", 1.0, (0.0, 2.0), false, |s: &mut S| &mut s.speed).archived().enhancement("0", "1.5");
        assert!(enhanced.declares_origin());
        assert_eq!(enhanced.origin(), Origin::Enhancement { original: "0", enhanced: "1.5" });
        // The built-in default is neither value's concern
        assert_eq!(enhanced.default(), Value::Float(1.0));
    }

    #[test]
    #[should_panic]
    fn duplicate_names_are_a_bug() {
        let (mut c, _) = cvars();
        c.register(Cvar::bool("flag", "again", false, |s: &mut S| &mut s.flag));
    }

    static BEFORE: [&str; 3] = ["default", "dot", "cross"];
    static AFTER: [&str; 4] = ["default", "arrow", "dot", "cross"];
    static LIST_GREW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn the_list() -> &'static [&'static str] {
        if LIST_GREW.load(std::sync::atomic::Ordering::Relaxed) { &AFTER } else { &BEFORE }
    }

    #[test]
    fn a_name_setting_keeps_its_name_when_the_list_changes() {
        struct N {
            set: &'static str,
        }
        let mut c = Cvars::default();
        let id = c.register(Cvar::pick("set", "a set", "default", the_list, |n: &mut N| &mut n.set).archived());
        let mut n = N { set: "default" };
        let mut out = Vec::new();
        let value = c.parse(id, &n, "DOT").unwrap();
        assert_eq!(value, Value::Name("dot"));
        c.set(id, &mut n, value, &mut out).unwrap();
        assert_eq!(c.get(id).current(&mut n).to_string(), "dot");
        // A set is added ahead of it: the saved name is still the same set, where an index moves
        LIST_GREW.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut later = N { set: "default" };
        let saved = c.parse(id, &later, "dot").unwrap();
        c.set(id, &mut later, saved, &mut out).unwrap();
        assert_eq!(later.set, "dot");
        // A name the list does not have is refused and the setting stays at its default
        let mut other = N { set: "default" };
        assert!(c.parse(id, &other, "gone").is_err());
        assert_eq!(other.set, "default");
        LIST_GREW.store(false, std::sync::atomic::Ordering::Relaxed);
    }

    #[test]
    fn the_table_lists_each_setting_with_its_kind_range_default_and_origin_and_reads_back() {
        let (mut c, _) = cvars();
        c.register(Cvar::float("echo", "how loud the echo", 0.5, (0.0, 1.0), false, |s: &mut S| &mut s.speed).archived().enhancement("0", "0.5"));
        let mut s = S { picks: 3, ..S::default() };
        let t = Table::of(&c, &mut s);
        assert_eq!(t.get("flag").map(|e| e.kind.clone()), Some(TableKind::Bool { default: false }));
        assert_eq!(t.get("pick").map(|e| e.kind.clone()), Some(TableKind::Int { count: 3, default: 0, choices: Vec::new() }));
        let speed = t.get("speed").unwrap();
        assert_eq!(speed.kind, TableKind::Float { min: 0.0, max: 10.0, min_open: true, default: 0.1 });
        assert!(speed.archived);
        assert_eq!(speed.origin, TableOrigin::None, "declares nothing");
        let echo = t.get("echo").unwrap();
        assert_eq!(echo.origin, TableOrigin::Enhancement { original: "0".into(), enhanced: "0.5".into() });
        assert_eq!(echo.description, "how loud the echo");
        // What rr prints the launcher reads back the same
        assert_eq!(Table::parse(&t.text()), t);
        assert!(Table::parse("a line that is no setting\n").entries.is_empty());
    }

    #[test]
    fn a_table_line_with_a_bad_default_or_bounds_is_left_out() {
        let lines = [
            "a\tline\t1\toriginal\tbool\tyes",
            "b\tline\t1\toriginal\tfloat\t10\t0\t0\t5",
            "c\tline\t1\toriginal\tfloat\t0\tinf\t0\t5",
            "d\tline\t1\toriginal\tfloat\t0\t10\t0\tNaN",
            "e\tline\t1\toriginal\tfloat\t0\t10\t0\t50",
            "f\tline\t1\toriginal\tint\t2\t5\t",
        ];
        for l in lines {
            assert!(Table::parse(l).entries.is_empty(), "{l}");
        }
        assert_eq!(Table::parse("g\tline\t1\toriginal\tbool\t1").entries.len(), 1);
    }
}
