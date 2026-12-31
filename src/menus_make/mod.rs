//! The menus file made from the player's own program file: tools/menus_extract.py in Rust, so no
//! Python and no command line are needed. It only reads the program; what it writes is the same,
//! byte for byte, as what the Python writes. The Python stays the reference: a change there is made
//! here too. The build's tables (screens, places inside its objects) are in tools/menus/spec.rs,
//! the recipes that find its addresses in tools/menus/recipes.py (Rogue Spear's in recipes_rogue_spear.py), all built in.
//!
//! A broken or strange file ends in a refusal: every walk and every count has a limit.

mod anchors;
mod code;
mod config;
mod emu;
mod flow;
mod image;
mod index;
mod interpret;
mod place;
mod sha1;
mod tables;
mod tables_place;
mod value;
mod walk;
mod x86;

/// The game build's tables, kept with the Python's in tools/menus/
mod spec {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tools/menus/spec.rs"));
}

use place::replace;
pub use place::{ensure, make, start_job, unread_line, Made, Missing, Status};
pub use tables::tables;
pub use tables_place::{ensure as ensure_tables, ensure_here as ensure_tables_here, start_job as start_tables_job};
#[cfg(test)]
pub(crate) use tables::tests::Program as MadeUpProgram;

use value::{write_toml, ScreenOut, Table, Val};

pub use crate::exe_tables::MOST_PROGRAM as MOST_FILE;
/// The initialisers a program can have before its walk is given up
const MOST_INITS: u32 = 1 << 16;
/// The steps the walk of all screens may take (the games' own take far fewer)
const FUEL: u64 = 80_000_000;

/// Why no menus file could be made from a program file
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Not a program file that can be read, or one whose code goes past the limits
    Unreadable(String),
    /// Some of what the extractor needs was not found: each key with the reason
    NotFound { missing: Vec<(String, String)>, wanted: usize },
}

impl Refusal {
    /// The Python's words for it, `exe` naming the program file
    pub fn report(&self, exe: &str) -> String {
        match self {
            Refusal::Unreadable(why) => format!("{exe}: {why}"),
            Refusal::NotFound { missing, wanted } => {
                let mut out = format!("{exe}: {} of {wanted} things not found, nothing written:", missing.len());
                for (k, why) in missing {
                    out.push_str(&format!("\n  {k:<40} {why}"));
                }
                out
            }
        }
    }
}

/// The file's text and what it holds
pub struct Extracted {
    pub text: String,
    /// (screen, widgets)
    pub screens: Vec<(String, usize)>,
    /// What the Python's `--check` would say is wrong: empty when every widget class is extracted
    /// and the widgets agree with the constructor calls counted in the code
    pub differs: Vec<String>,
}

/// A game's description and the recipe file that finds its addresses
type RecipeTable = (&'static spec::Game, &'static str);
/// The games whose programs are taken, Black Ops's table tried first
const TABLES: [RecipeTable; 2] = [(&spec::BLACK_OPS, anchors::RECIPES), (&spec::ROGUE_SPEAR, anchors::ROGUE_SPEAR_RECIPES)];

/// The menus file of the program file `data`, whose file name is `exe_name`
pub fn extract(data: &[u8], exe_name: &str) -> Result<Extracted, Refusal> {
    // a fault in this code on a strange file must not take the launcher or the game with it
    std::panic::catch_unwind(|| extract_in(data, exe_name)).unwrap_or_else(|_| Err(Refusal::Unreadable("it could not be read".to_string())))
}

fn extract_in(data: &[u8], exe_name: &str) -> Result<Extracted, Refusal> {
    let bad = Refusal::Unreadable;
    if data.len() as u64 > MOST_FILE {
        return Err(bad("the file is far larger than any build of the game".to_string()));
    }
    let img = image::Image::read_file(data).map_err(bad)?;
    let ix = index::Index::new(&img).map_err(bad)?;
    // the first table that finds all of its game's keys takes the program, never two together;
    // what a program none takes lacks is told by the first
    let mut first = None;
    let mut found = None;
    for (game, file) in TABLES {
        let (values, why) = anchors::resolve(&ix, file);
        let keys = config::slot_keys(game);
        let missing: Vec<(String, String)> = keys
            .iter()
            .filter(|k| !values.contains_key(*k))
            .map(|k| (k.clone(), why.get(k).cloned().unwrap_or_else(|| "not found".to_string())))
            .collect();
        if missing.is_empty() {
            found = Some((game, values));
            break;
        }
        first.get_or_insert(Refusal::NotFound { missing, wanted: keys.len() });
    }
    let Some((game, values)) = found else {
        return Err(first.unwrap_or_else(|| bad("no recipes".to_string())));
    };
    drop(ix);
    let sha = crate::sha256::hex(data);
    let name = if sha == spec::BUILD_SHA256 { spec::BUILD_NAME } else { exe_name };
    let cfg = config::Config::new(&values, game);
    let (screens, differs) = screens(&img, &cfg).map_err(bad)?;
    let counts = screens.iter().map(|s| (s.name.clone(), s.widgets.len())).collect();
    Ok(Extracted { text: write_toml(&screens, &sha, name), screens: counts, differs })
}

fn screens(img: &image::Image, cfg: &config::Config) -> Result<(Vec<ScreenOut>, Vec<String>), String> {
    let too_long = || "its code goes past the limits of the walk".to_string();
    let mut e = emu::Emu::new(img, FUEL);
    let mut code = code::Code::new(img, cfg);
    walk::hooks(&mut e, cfg);
    walk::run_static_init(&mut e, cfg);
    let mut out = Vec::new();
    let mut differs = Vec::new();
    for sc in &cfg.screens {
        let events = walk::run_screen(&mut e, cfg, &mut code, sc, None);
        let mut s = interpret::interpret(&mut e, cfg, &mut code, sc, events);
        if sc.spec.strings {
            // The page fills its own string table in a function of its own: a second run with it
            // inlined resolves the help line each button is given. Only the help keys are taken
            let saved = e.mem.clone();
            let events = walk::run_screen(&mut e, cfg, &mut code, sc, Some(sc.at("strings")));
            let helped = interpret::interpret(&mut e, cfg, &mut code, sc, events);
            e.mem = saved;
            let at = |t: &Table| (t.str("at").map(str::to_string), t.int("id"));
            let keys: std::collections::HashMap<_, String> = helped
                .widgets
                .iter()
                .map(|&i| &helped.all[i].t)
                .filter_map(|t| t.str("help_key").filter(|k| !k.is_empty()).map(|k| (at(t), k.to_string())))
                .collect();
            for &i in &s.widgets {
                let t = &mut s.all[i].t;
                if t.str("help_key").is_none_or(str::is_empty) {
                    if let Some(k) = keys.get(&at(t)) {
                        t.set("help_key", k.as_str());
                    }
                }
            }
        }
        out.push(screen(&mut e, cfg, &mut code, sc, s, &mut differs)?);
        if e.spent || code.spent {
            return Err(too_long());
        }
    }
    Ok((out, differs))
}

/// One walked screen as the file has it
fn screen(
    e: &mut emu::Emu,
    cfg: &config::Config,
    code: &mut code::Code,
    sc: &config::ScreenAt,
    mut s: interpret::Screen,
    differs: &mut Vec<String>,
) -> Result<ScreenOut, String> {
    let spec_ = sc.spec;
    let img = e.img;
    let mut head = Table::default();
    let roots: Vec<u32> = std::iter::once(sc.ctor).chain(sc.build.iter().copied()).chain(sc.after.iter().copied()).collect();
    // every widget class a screen makes is extracted with its children, a window of its own, or
    // made at run time
    for f in code.widget_classes(&roots, sc.ctor) {
        let made = cfg.composites.get(&f).is_some_and(|c| {
            s.composites.iter().any(|&i| s.all[i].t.str("class") == Some(c.class) && (c.painted || s.all[i].t.int("children").is_some_and(|n| n > 0)))
        });
        if !made && !cfg.screens.iter().any(|x| x.ctor == f) && !cfg.run_time.contains_key(&f) {
            differs.push(format!("{}: a widget class of the screen is not extracted", spec_.name));
        }
    }
    flow::tag_panels(e, sc, &mut s);
    if let Some(p) = spec_.panels {
        head.set("default_panel", p.default);
    }
    if let Some(m) = spec_.shell_mode {
        head.set("shell_mode", i64::from(m));
    }
    if spec_.overlay {
        head.set("overlay", true);
    }
    if spec_.window {
        head.set("window", true);
    }
    if !spec_.music.is_empty() {
        let mut music = Table::default();
        for &(k, v) in spec_.music {
            match v {
                spec::Music::Num(n) => music.set(k, n),
                spec::Music::Loop => music.set(k, true),
            }
        }
        head.set("music", music);
    }
    if !s.surfaces.is_empty() {
        head.set("surfaces", s.surfaces.clone());
    }
    if spec_.loaded {
        head.set("loaded", Val::List(s.loaded.iter().cloned().map(Val::from).collect()));
    }
    if !s.prompts.is_empty() {
        head.set("prompts", s.prompts.clone());
    }
    if spec_.name == "options" {
        // the walk's memory still holds this screen's object (the next run clears it)
        head.set("pages", flow::options_pages(cfg, img, e, &mut s)?);
    }
    if let Some(cases) = spec_.handler_cases {
        head.set("flow", flow::main_menu_flow(cfg, img, sc, cases)?);
    }
    if let Some((backdrop, background)) = spec_.centred {
        // positions are offsets from the background's top-left
        head.set("centred", true);
        let mut surfaces = Vec::new();
        for (field, tiled) in [(backdrop, true), (background, false)] {
            let p = field.and_then(|f| e.load(&Some(emu::V::Ptr(emu::Base::This, f)), 4));
            let name = p.filter(|p| matches!(p, emu::V::Ptr(..))).and_then(|p| e.surface_names.get(&p).cloned().flatten());
            if let Some(name) = name.filter(|n| !n.is_empty()) {
                let mut t = Table::default();
                t.set("bitmap", interpret::bmp(Some(name)));
                if tiled {
                    t.set("tile", true);
                } else {
                    t.set("x", 0);
                    t.set("y", 0);
                }
                surfaces.push(t);
            }
        }
        if !surfaces.is_empty() {
            head.set("surfaces", surfaces);
        }
    }
    if let Some(results) = spec_.results {
        let mut ids: Vec<i64> = s.widgets.iter().map(|&i| &s.all[i].t).filter(|t| t.str("kind") == Some("text_button")).filter_map(|t| t.int("id")).collect();
        ids.sort_unstable();
        head.set("flow", flow::button_flow(e, sc, results, &ids)?);
        head.set("keys", flow::key_buttons(img, sc.at("buttons.handler"), sc.at("buttons.end"))?);
        head.set("prompt", spec_.prompt);
    }
    if spec_.keys {
        head.set("keys", flow::key_buttons(img, sc.at("keys.handler"), sc.at("keys.end"))?);
    }
    if !spec_.texts.is_empty() {
        let mut t = Table::default();
        for &(k, f) in spec_.texts {
            t.set(k, flow::this_text_key(e, f));
        }
        head.set("texts", t);
    }
    if !spec_.lists.is_empty() {
        let mut t = Table::default();
        for &(k, fields) in spec_.lists {
            t.set(k, Val::List(fields.iter().map(|&f| Val::from(flow::this_text_key(e, f))).collect()));
        }
        head.set("lists", t);
    }
    if !spec_.places.is_empty() {
        let mut t = Table::default();
        for role in spec_.places {
            let xy = (0..2).map(|k| Val::from(interpret::int(&flow::global(e, sc.at(&format!("places.{role}.{k}")))))).collect();
            t.set(role, Val::List(xy));
        }
        head.set("places", t);
    }
    if !spec_.flow.is_empty() {
        let mut t = Table::default();
        for &(k, v) in spec_.flow {
            t.set(&k.to_string(), v);
        }
        head.set("flow", t);
    }
    for &i in &s.widgets {
        let t = &mut s.all[i].t;
        if let Some(&(_, what)) = spec_.optional.iter().find(|o| Some(o.0) == t.int("id")) {
            t.set("optional", what);
        }
    }
    if spec_.slides {
        head.set("slides", flow::credit_slides(img, sc));
    }
    // the constructor calls counted in the code of the screen's functions
    let mut counted: Vec<(&str, i64)> = Vec::new();
    for &f in &roots {
        for (kind, n) in code.count_ctor_calls(f, spec_.once) {
            match counted.iter_mut().find(|c| c.0 == kind) {
                Some(c) => c.1 = c.1.saturating_add(n),
                None => counted.push((kind, n)),
            }
        }
    }
    let mut counts = Table::default();
    let mut sites = Table::default();
    for &(kind, n) in &counted {
        sites.set(kind, n);
    }
    counts.set("static_call_sites", sites);
    if !spec_.loops.is_empty() {
        let mut loops = Table::default();
        for &(kind, n) in spec_.loops {
            loops.set(kind, i64::from(n));
        }
        counts.set("made_in_loops", loops);
    }
    head.set("counts", counts);
    // as the Python's `--check` compares them
    let mut seen: std::collections::BTreeMap<&str, i64> = Default::default();
    for &i in &s.widgets {
        *seen.entry(s.all[i].t.str("kind").unwrap_or("")).or_default() += 1;
    }
    let mut expected: std::collections::BTreeMap<&str, i64> = counted.iter().copied().collect();
    for &(kind, n) in spec_.loops {
        *expected.entry(kind).or_default() += i64::from(n);
    }
    if seen != expected {
        differs.push(format!("{}: {seen:?} extracted, {expected:?} counted in the code", spec_.name));
    }
    Ok(ScreenOut {
        name: spec_.name.to_string(),
        head,
        widgets: s.tables(&s.widgets),
        composites: s.tables(&s.composites),
        children: if s.composites.is_empty() { Vec::new() } else { s.tables(&s.children) },
    })
}

#[cfg(test)]
mod tests;
