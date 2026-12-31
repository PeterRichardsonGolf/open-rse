//! The build's addresses, found by key (tools/menus/anchors.py's recipes) and put where the walk
//! reads them: the Python's `slots()` and `configure()`.

use std::collections::HashMap;

use super::spec::{self, Screen};

/// Every key the extractor needs, in the order they are reported in
pub fn slot_keys(game: &spec::Game) -> Vec<String> {
    let mut out = Vec::new();
    out.extend(spec::API_NAMES.iter().map(|n| format!("api.{n}")));
    out.extend(spec::CTOR_ROLES.iter().map(|r| format!("ctor.{r}")));
    out.extend(spec::METHOD_ROLES.iter().map(|r| format!("method.{r}")));
    for c in &spec::COMPOSITES {
        out.push(format!("composite.{}", c.class));
        out.extend(c.setters.iter().map(|s| format!("composite.{}.{s}", c.class)));
    }
    out.extend(spec::RUN_TIME.iter().map(|(k, _)| k.to_string()));
    for p in &spec::PARTS {
        out.push(format!("part.{}", p.kind));
        out.extend(p.setters.iter().map(|s| format!("part.{}.{s}", p.kind)));
    }
    out.extend(["func", "table", "always0", "always1", "end0", "end1"].iter().map(|k| format!("options.{k}")));
    out.extend(spec::FLOW_ROLES.iter().map(|r| format!("flow.{r}")));
    out.extend(["static.lo".to_string(), "static.hi".to_string()]);
    for sc in game.screens {
        let n = sc.name;
        out.push(format!("{n}.ctor"));
        for (role, count) in [("build", sc.build), ("after", sc.after), ("inline", sc.inline), ("paint", sc.paint)] {
            out.extend((0..count).map(|i| format!("{n}.{role}.{i}")));
        }
        if sc.strings {
            out.push(format!("{n}.strings"));
        }
        let mut group = |g: &str, names: &[&str]| out.extend(names.iter().map(|k| format!("{n}.{g}.{k}")));
        if sc.handler_cases.is_some() {
            group("handler", &["switch", "table"]);
        }
        if sc.results.is_some() {
            group("buttons", &["handler", "switch", "table", "end", "prompt_text"]);
        }
        if sc.keys {
            group("keys", &["handler", "end"]);
        }
        if sc.slides {
            group("slides", &["names", "times"]);
            if sc.long_slides {
                group("slides", &["alt_names", "alt_times"]);
            }
        }
        for role in sc.places {
            out.extend((0..2).map(|k| format!("{n}.places.{role}.{k}")));
        }
        if let Some(panels) = sc.panels {
            for (si, site) in panels.sites.iter().enumerate() {
                out.push(format!("{n}.site.{si}"));
                out.extend(site.widgets.iter().filter(|w| w.2).map(|w| format!("{n}.site.{si}.table.{}", w.0)));
            }
        }
    }
    out
}

/// One screen with its addresses
pub struct ScreenAt<'v> {
    pub spec: &'static Screen,
    values: &'v HashMap<String, u32>,
    pub ctor: u32,
    pub build: Vec<u32>,
    pub after: Vec<u32>,
    pub inline: Vec<u32>,
    pub paint: Vec<u32>,
}

impl ScreenAt<'_> {
    /// The address under `<screen>.<name>`
    pub fn at(&self, name: &str) -> u32 {
        self.values.get(&format!("{}.{name}", self.spec.name)).copied().unwrap_or(0)
    }
}

/// Made only when every key of `slot_keys` was found
pub struct Config<'v> {
    pub game: &'static spec::Game,
    values: &'v HashMap<String, u32>,
    pub ctors: HashMap<u32, &'static str>,
    pub methods: HashMap<u32, &'static str>,
    pub composites: HashMap<u32, &'static spec::Composite>,
    pub composite_setters: HashMap<u32, &'static str>,
    pub run_time: HashMap<u32, &'static str>,
    pub parts: HashMap<u32, &'static spec::Part>,
    pub part_setters: HashMap<u32, &'static str>,
    pub screens: Vec<ScreenAt<'v>>,
}

impl<'v> Config<'v> {
    pub fn get(&self, key: &str) -> u32 {
        self.values.get(key).copied().unwrap_or(0)
    }

    pub fn api(&self, name: &str) -> u32 {
        self.get(&format!("api.{name}"))
    }

    pub fn new(values: &'v HashMap<String, u32>, game: &'static spec::Game) -> Config<'v> {
        let get = |k: String| values.get(&k).copied().unwrap_or(0);
        let mut c = Config {
            game,
            values,
            ctors: spec::CTOR_ROLES.iter().map(|r| (get(format!("ctor.{r}")), *r)).collect(),
            methods: spec::METHOD_ROLES.iter().map(|r| (get(format!("method.{r}")), *r)).collect(),
            composites: HashMap::new(),
            composite_setters: HashMap::new(),
            run_time: spec::RUN_TIME.iter().map(|(k, why)| (get(k.to_string()), *why)).collect(),
            parts: HashMap::new(),
            part_setters: HashMap::new(),
            screens: Vec::new(),
        };
        for comp in &spec::COMPOSITES {
            c.composites.insert(get(format!("composite.{}", comp.class)), comp);
            c.composite_setters.extend(comp.setters.iter().map(|s| (get(format!("composite.{}.{s}", comp.class)), *s)));
        }
        for part in &spec::PARTS {
            c.parts.insert(get(format!("part.{}", part.kind)), part);
            c.part_setters.extend(part.setters.iter().map(|s| (get(format!("part.{}.{s}", part.kind)), *s)));
        }
        for sc in game.screens {
            let list = |role: &str, count: usize| (0..count).map(|i| get(format!("{}.{role}.{i}", sc.name))).collect();
            c.screens.push(ScreenAt {
                spec: sc,
                values,
                ctor: get(format!("{}.ctor", sc.name)),
                build: list("build", sc.build),
                after: list("after", sc.after),
                inline: list("inline", sc.inline),
                paint: list("paint", sc.paint),
            });
        }
        c
    }

    pub fn screen(&self, name: &str) -> Option<&ScreenAt<'v>> {
        self.screens.iter().find(|s| s.spec.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_a_recipe() {
        use super::super::anchors::{recipes, RECIPES, ROGUE_SPEAR_RECIPES};
        for (game, file) in [(&spec::BLACK_OPS, RECIPES), (&spec::ROGUE_SPEAR, ROGUE_SPEAR_RECIPES)] {
            let recipes: std::collections::HashSet<String> = recipes(file).into_iter().map(|(k, _)| k).collect();
            let keys = slot_keys(game);
            let missing: Vec<&String> = keys.iter().filter(|k| !recipes.contains(*k)).collect();
            assert!(missing.is_empty(), "spec.rs and its recipe file disagree: {missing:?}");
            let mut seen = std::collections::HashSet::new();
            assert!(keys.iter().all(|k| seen.insert(k)), "a key twice");
        }
    }

    #[test]
    fn rogue_spear_has_no_black_ops_extra_screens_and_keeps_its_own_offsets() {
        let keys = slot_keys(&spec::ROGUE_SPEAR);
        assert_eq!(spec::ROGUE_SPEAR.screens.len(), 21);
        for absent in ["custom_mission.ctor", "mission_rewards.ctor", "credits.slides.alt_names", "options.build.7", "options.inline.8"] {
            assert!(!keys.iter().any(|k| k == absent), "{absent}");
        }
        for k in ["training.paint.0", "training.places.title.0", "training.places.skill_sets.1", "training.places.courses.0", "training.places.preview.1"] {
            assert!(keys.iter().any(|x| x == k), "{k}");
        }
        assert!(!slot_keys(&spec::BLACK_OPS).iter().any(|k| k.starts_with("training.places.")), "Black Ops's file is as it was");
        fn of(g: &spec::Game, n: &str) -> &'static spec::Screen {
            g.screens.iter().find(|s| s.name == n).unwrap()
        }
        for name in ["main_menu", "quick_menu", "results"] {
            let (rs, bo) = (of(&spec::ROGUE_SPEAR, name), of(&spec::BLACK_OPS, name));
            assert_eq!((rs.music.len(), rs.results, rs.flow), (bo.music.len(), bo.results, bo.flow), "{name}");
        }
        let offset = |g| of(g, "credits").music.iter().find_map(|m| match m { ("settings_offset", spec::Music::Num(n)) => Some(*n), _ => None });
        assert_eq!((offset(&spec::ROGUE_SPEAR), offset(&spec::BLACK_OPS)), (Some(0x534), Some(0x554)));
    }
}
