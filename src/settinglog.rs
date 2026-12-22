//! What a run played with: every saved setting's value as the game reads it, and the rules those
//! settings (and the recording, if there is one) gave the sim. Written into the events file at the
//! mission's start and into the F2 dump, and each change of a setting during the run is noted, so
//! a run can be told apart from what config.cfg says.

use rogue_reborn::console::Console;
use rogue_reborn::cvar::Value;
use rogue_reborn::recording::Rules;

use crate::state::Toggles;

/// Names and the values they hold, as text
pub type Pairs = Vec<(String, String)>;

/// Every saved setting's value now, read from the state the game uses, not from the config file
pub fn settings(console: &Console<Toggles>, toggles: &mut Toggles) -> Pairs {
    console.cvars().iter().filter(|c| c.archived).map(|c| (c.name.to_string(), c.current(toggles).to_string())).collect()
}

/// The fields of a value's `{:?}` text, `Name { a: 1, b: Other { c: 2 } }`, as pairs (a nested one
/// keeps its own braces as the value), so that a new rule is logged with no list to keep up
pub fn fields_of(debug: &str) -> Pairs {
    let Some(open) = debug.find('{') else { return Vec::new() };
    let inner = debug[open + 1..].trim_end().trim_end_matches('}').trim();
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    let mut push = |piece: &str| {
        if let Some((name, value)) = piece.split_once(':') {
            out.push((name.trim().to_string(), value.trim().to_string()));
        }
    };
    for (i, ch) in inner.char_indices() {
        match ch {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth -= 1,
            ',' if depth == 0 => {
                push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(&inner[start..]);
    out
}

/// The rules in force, then the team's AI and its parts on or off, and what the sim itself holds
pub fn rules(rules: &Rules, ai: &str, parts: &str, sim_modern_handling: bool, rules_off: &[String]) -> Pairs {
    let mut out = fields_of(&format!("{rules:?}"));
    out.push(("team_ai".to_string(), ai.to_string()));
    out.extend(fields_of(parts).into_iter().map(|(n, v)| (format!("elite_{n}"), v)));
    out.push(("sim_modern_handling".to_string(), sim_modern_handling.to_string()));
    out.push(("rules_off".to_string(), rules_off.join(",")));
    out
}

fn json_text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A value that is a flag or a number stays one in the JSON; anything else is a text
fn json_value(v: &str) -> String {
    let plain = v == "true" || v == "false" || (v.parse::<f64>().is_ok_and(f64::is_finite) && !v.starts_with('+') && !v.starts_with('.') && !v.ends_with('.'));
    if plain { v.to_string() } else { json_text(v) }
}

/// The pairs as a JSON object (values as the text the game shows them, except flags and numbers)
pub fn object_json(pairs: &Pairs, typed: bool) -> String {
    let body: Vec<String> = pairs.iter().map(|(n, v)| format!("{}:{}", json_text(n), if typed { json_value(v) } else { json_text(v) })).collect();
    format!("{{{}}}", body.join(","))
}

/// The events file's `setting` line: a saved setting changed during the run
pub fn setting_json(now: f32, name: &str, old: &str, new: &str, source: &str) -> String {
    format!("{{\"t\":{now:.2},\"event\":\"setting\",\"name\":{},\"old\":{},\"new\":{},\"source\":{}}}", json_text(name), json_text(old), json_text(new), json_text(source))
}

/// The F2 dump's lines: the rules in one line, then every saved setting and its value
pub fn dump_lines(settings: &Pairs, rules: &Pairs) -> Vec<String> {
    let mut out = vec![format!("rules: {}", rules.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(" "))];
    out.extend(setting_lines(settings));
    out
}

/// Every saved setting and its value, a line each (the menus' dump has no rules, as no game runs)
pub fn setting_lines(settings: &Pairs) -> Vec<String> {
    settings.iter().map(|(n, v)| format!("{n} {v}")).collect()
}

/// The F2 dump's settings block (an empty text for no lines): the menus' dump and the game's
/// have the same one
pub fn dump_block(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nsettings:\n");
    for line in lines {
        out.push_str(&format!("  {line}\n"));
    }
    out
}

/// A saved setting that changed, and who changed it. The values stay typed until the line is written.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub name: &'static str,
    pub old: Value,
    pub new: Value,
    pub source: &'static str,
}

/// Watches the saved settings, for the `setting` lines. Each place that changes settings (a key, a
/// console line, the menu) looks right after, so a change carries its own source; the frame's look
/// takes what is left (a script, a restore) as the console's. Off until `begin`, and then it does
/// nothing at all: a run that keeps no events file pays nothing.
#[derive(Default)]
pub struct SettingLog {
    on: bool,
    last: Vec<Value>,
    pending: Vec<Change>,
}

impl SettingLog {
    /// Starts watching, from the settings as they are now
    pub fn begin(&mut self, console: &Console<Toggles>, toggles: &mut Toggles) {
        self.on = true;
        self.last = console.cvars().iter().filter(|c| c.archived).map(|c| c.current(toggles)).collect();
        self.pending.clear();
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Notes what changed since the last look as `source`'s, comparing the values themselves
    pub fn look(&mut self, console: &Console<Toggles>, toggles: &mut Toggles, source: &'static str) {
        if !self.on {
            return;
        }
        let now = console.cvars().iter().filter(|c| c.archived).map(|c| (c.name, c.current(toggles)));
        self.note(now, source);
    }

    fn note(&mut self, now: impl Iterator<Item = (&'static str, Value)>, source: &'static str) {
        for ((name, new), old) in now.zip(self.last.iter_mut()) {
            if *old != new {
                self.pending.push(Change { name, old: *old, new, source });
                *old = new;
            }
        }
    }

    /// The changes noted so far, taken
    pub fn take(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.pending)
    }
}

/// Starts the log, from the settings as they are now
pub fn begin(console: &Console<Toggles>, toggles: &mut Toggles) {
    let mut log = std::mem::take(&mut toggles.setting_log);
    log.begin(console, toggles);
    toggles.setting_log = log;
}

/// Looks at the settings after something that may have changed them, if the log is on
pub fn look(console: &Console<Toggles>, toggles: &mut Toggles, source: &'static str) {
    if !toggles.setting_log.is_on() {
        return;
    }
    let mut log = std::mem::take(&mut toggles.setting_log);
    log.look(console, toggles, source);
    toggles.setting_log = log;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Pairs {
        list.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
    }

    #[test]
    fn a_value_s_fields_are_listed_with_their_nested_ones_whole() {
        let f = fields_of("Rules { climb: false, death_fall_speed: 1.5, start_modes: StartModes { a: 1, b: [2, 3] }, modern_handling: true }");
        assert_eq!(f, pairs(&[("climb", "false"), ("death_fall_speed", "1.5"), ("start_modes", "StartModes { a: 1, b: [2, 3] }"), ("modern_handling", "true")]));
        assert!(fields_of("nothing").is_empty());
    }

    #[test]
    fn the_rules_name_the_handling_the_sim_holds_and_the_elite_parts() {
        let r = Rules { modern_handling: true, ..Rules::default() };
        let p = rules(&r, "Elite", "Switches { sight: true, hearing: false }", true, &["team_search".to_string()]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("modern_handling"), Some("true"));
        assert_eq!(get("sim_modern_handling"), Some("true"));
        assert_eq!((get("team_ai"), get("elite_sight"), get("elite_hearing"), get("rules_off")), (Some("Elite"), Some("true"), Some("false"), Some("team_search")));
    }

    // The rules a recording keeps by its version alone are logged too, the hunt's and the hostage rule among them
    #[test]
    fn the_hunt_and_hostage_rules_kept_by_the_version_alone_are_logged() {
        let r = Rules { hunt_roe: true, hostage_enemy: false, ..Rules::default() };
        let p = rules(&r, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!((get("hunt_roe"), get("hostage_enemy"), get("closed_head_aim")), (Some("true"), Some("false"), Some("false")));
        // And the hunt step's rule of version 98
        let p = rules(&Rules { hunt_holds: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("hunt_holds"), Some("true"));
        // And the remembered-threat rule of version 99
        let p = rules(&Rules { advance_retarget: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("advance_retarget"), Some("true"));
        // And the radio's lines of version 100
        let p = rules(&Rules { radio_lines: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("radio_lines"), Some("true"));
        // And the GrenadeLocation rule of version 101
        let p = rules(&Rules { grenade_location: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("grenade_location"), Some("true"));
        // And the walk sweep's rule of version 102
        let p = rules(&Rules { walk_sweep: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("walk_sweep"), Some("true"));
        // And the area floors' rule of version 103
        let p = rules(&Rules { area_floors: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("area_floors"), Some("true"));
        // And men passing each other as the original's, of version 104
        let p = rules(&Rules { human_collision: true, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("human_collision"), Some("true"));
        // And the fire mode's rule, with the start modes the option and its rows came to
        let chosen = crate::sim::arms::StartModes([crate::sim::arms::StartPref::Safety, crate::sim::arms::StartPref::Single, crate::sim::arms::StartPref::Inherit, crate::sim::arms::StartPref::Auto]);
        let p = rules(&Rules { fire_select: true, start_modes: chosen, ..r }, "Elite", "Switches { sight: true }", false, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        assert_eq!(get("fire_select"), Some("true"));
        assert_eq!(get("start_modes"), Some("StartModes([Safety, Single, Inherit, Auto])"));
    }

    #[test]
    fn the_json_keeps_flags_and_numbers_and_quotes_the_rest() {
        let p = pairs(&[("handling", "modern"), ("fov", "102"), ("on", "true"), ("say", "a \"b\"")]);
        assert_eq!(object_json(&p, true), "{\"handling\":\"modern\",\"fov\":102,\"on\":true,\"say\":\"a \\\"b\\\"\"}");
        assert_eq!(object_json(&p, false), "{\"handling\":\"modern\",\"fov\":\"102\",\"on\":\"true\",\"say\":\"a \\\"b\\\"\"}");
        assert_eq!(setting_json(3.0, "handling", "original", "modern", "menu"), "{\"t\":3.00,\"event\":\"setting\",\"name\":\"handling\",\"old\":\"original\",\"new\":\"modern\",\"source\":\"menu\"}");
    }

    #[test]
    fn a_change_is_noted_once_with_its_own_source_and_stays_typed() {
        let mut log = SettingLog { on: true, last: vec![Value::Name("original"), Value::Float(90.0)], pending: Vec::new() };
        let now = |h: &'static str, f: f32| vec![("handling", Value::Name(h)), ("fov", Value::Float(f))];
        log.note(now("original", 90.0).into_iter(), "console");
        assert!(log.take().is_empty());
        // Two sources between two frames: each keeps its own
        log.note(now("modern", 90.0).into_iter(), "bind");
        log.note(now("modern", 100.0).into_iter(), "menu");
        log.note(now("modern", 100.0).into_iter(), "console");
        let seen = log.take();
        assert_eq!(seen, [
            Change { name: "handling", old: Value::Name("original"), new: Value::Name("modern"), source: "bind" },
            Change { name: "fov", old: Value::Float(90.0), new: Value::Float(100.0), source: "menu" },
        ]);
        assert!(log.take().is_empty());
    }

    #[test]
    fn a_log_that_was_never_begun_looks_at_nothing() {
        let mut toggles = Toggles::new(&crate::args::Args::default(), 0);
        let mut c = crate::state::console(&mut toggles);
        assert!(!toggles.setting_log.is_on());
        c.run(&mut toggles, "fov 100", &mut Vec::new());
        look(&c, &mut toggles, "console");
        assert!(toggles.setting_log.take().is_empty());
        // Begun, it sees a change made after
        begin(&c, &mut toggles);
        c.run(&mut toggles, "fov 101", &mut Vec::new());
        look(&c, &mut toggles, "bind");
        let seen = toggles.setting_log.take();
        assert_eq!((seen.len(), seen[0].name, seen[0].source), (1, "fov", "bind"));
    }

    #[test]
    fn the_dump_block_lists_the_lines_or_is_empty() {
        assert_eq!(dump_block(&[]), "");
        assert_eq!(dump_block(&["fov 90".to_string(), "gamma 1".to_string()]), "\nsettings:\n  fov 90\n  gamma 1\n");
    }
}
