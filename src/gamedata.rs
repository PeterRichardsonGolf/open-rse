//! Finding the game's install and opening its files whatever the case of their names. The game
//! came from Windows, where case does not matter, so its files ask for `l_eairni.wav` when the
//! file is `L_EAIRNI.wav`.
//!
//! The code names game files as `data/...`. With an install chosen, those paths are read from
//! the install's active mods and its `data` folder, in the order the original searches them
//! (search_order), instead of from the current folder.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// One view of the game's files: the install, the mods and the campaign set that are searched, and
/// where each data/ path is looked for. The engine holds one (`current`), shared by reference
/// count; a screen that opens its own gets the same value while it reads the install in use. The
/// set of folders follows the screen (see `set_play`): each choice is a new view, and the old one
/// stays alive for whoever still holds it, then goes.
#[derive(Debug, Default, PartialEq)]
pub struct View {
    /// The folders searched, the first first: the listed mods, the campaign mods that are on, then
    /// `data/`
    pub roots: Vec<PathBuf>,
    /// The active mods' names, as the mods list gives them
    pub mods: Vec<String>,
    root: Option<PathBuf>,
    // Where the mods/ and data/ folders are: the root, else the current folder
    base: PathBuf,
    // The campaign the set was made for: None is the menus' set
    campaign: Option<String>,
    sources: Vec<Source>,
}

// A folder laid out like data/, and the folders in it (kit, mission, texture), as named on disk
#[derive(Debug, PartialEq)]
struct Source {
    dir: PathBuf,
    folders: Vec<std::ffi::OsString>,
}

static INSTALL: RwLock<Option<Arc<View>>> = RwLock::new(None);

// The games whose data we read, in the order we prefer them, with their default folder names
const GAMES: [&str; 2] = ["Rogue Spear", "Rainbow Six Black Ops"];

// Black Ops's campaign mods. Their files sit in mods/ like any mod's, but the game turns them on
// itself, by campaign, and leaves them out of the mods it lists. Rainbow Six holds Rogue Spear's
// missions and kits, Take Down the Korean campaign, Black Ops the custom-mission pool; the game
// still knows a "Clancy Novel" campaign, which Black Ops does not ship.
const RAINBOW_SIX: &str = "Rainbow Six";
const TAKE_DOWN: &str = "Take Down";
const CLANCY_NOVEL: &str = "Clancy Novel";
const BLACK_OPS: &str = "Black Ops";
const CAMPAIGN_MODS: [&str; 4] = [RAINBOW_SIX, TAKE_DOWN, CLANCY_NOVEL, BLACK_OPS];

// The campaign the game starts in when its settings name none
const FIRST_CAMPAIGN: &str = RAINBOW_SIX;

// A lookup slower than this is worth a warning
const SLOW: Duration = Duration::from_millis(5);

/// Reads `data/...` from this install from now on, with the mods the original turns on for `play`.
pub fn set_root(dir: PathBuf, play: Play) {
    install_now(make_view(dir, true, play));
}

impl View {
    /// A view of exactly these folders (the first searched first) and mods, outside any install
    pub fn of(roots: Vec<PathBuf>, mods: Vec<String>) -> View {
        let sources = with_folders(roots.clone());
        View { roots, mods, root: None, base: PathBuf::new(), campaign: None, sources }
    }
}

/// The view of the game in `base` for `play`: its mods listed, its folders searched in order
pub fn make_view(base: PathBuf, chosen: bool, play: Play) -> View {
    let listed = active_mods(&base, true);
    let mods = listed.iter().map(|(name, _)| name.clone()).collect();
    let roots = order_from(&base, play, listed);
    let sources = with_folders(roots.clone());
    View { roots, mods, root: chosen.then(|| base.clone()), base, campaign: campaign_of(play), sources }
}

/// The view the engine reads from now, a shared handle: it stays as it is for whoever holds it,
/// while the engine moves on to a new one when the install, the mods or the campaign change
pub fn current() -> Arc<View> {
    install()
}

fn campaign_of(play: Play) -> Option<String> {
    match play {
        Play::Campaign(name) => Some(name.to_string()),
        Play::Menus => None,
    }
}

// Makes this the set every reader searches, and tells what keeps what it read (`changes`)
fn install_now(install: View) {
    *INSTALL.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(install));
    CHANGES.fetch_add(1, Ordering::Relaxed);
    INSTALLS.fetch_add(1, Ordering::Relaxed);
}

/// Switches the whole engine's search path to the set of this screen, as the original does: the
/// menus, custom mission, training and multiplayer play with every campaign mod on (`Play::Menus`),
/// a campaign with its own set, and the main menu turns them all on again. Does nothing when the
/// set is the one in use.
pub fn set_play(play: Play) {
    let (base, same) = {
        let now = install();
        (now.base.clone(), now.campaign == campaign_of(play))
    };
    if !same {
        replace_set(base, play);
    }
}

/// Reads the mod list again (after the MODS page changed it) and searches the new set from now on
pub fn refresh() {
    let (base, campaign) = {
        let now = install();
        (now.base.clone(), now.campaign.clone())
    };
    replace_set(base, campaign.as_deref().map_or(Play::Menus, Play::Campaign));
}

// The set for `play` in the folder the game reads from, keeping whether an install was chosen
fn replace_set(base: PathBuf, play: Play) {
    let chosen = install().root.is_some();
    install_now(make_view(base, chosen, play));
}

/// The campaign whose set is searched now: None for the menus' set
pub fn campaign_in_use() -> Option<String> {
    install().campaign.clone()
}

/// How many installs and search sets have been made (changes when the game read from changes)
pub fn installs() -> u64 {
    INSTALLS.load(Ordering::Relaxed)
}

/// The install chosen with set_root, if any
pub fn root() -> Option<PathBuf> {
    install().root.clone()
}

/// The mods of `mods` that both sides of a network game need, in order; `roots`: their folders, the first
/// `mods.len()` of the folders searched. A mod whose ModsContents.txt MULTIPLAYER line says SERVER-SIDE or
/// CLIENT-SIDE is one side's own, any case; any other, or no such line, is needed by both
pub fn shared_mods(mods: &[String], roots: &[PathBuf]) -> Vec<String> {
    let one_side = |dir: &PathBuf| {
        let text = resolve_here(&dir.join("ModsContents.txt")).and_then(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        let kind = text.and_then(|t| contents_field(&t, "MULTIPLAYER"));
        kind.is_some_and(|k| k.eq_ignore_ascii_case("SERVER-SIDE") || k.eq_ignore_ascii_case("CLIENT-SIDE"))
    };
    mods.iter().zip(roots).filter(|(_, dir)| !one_side(dir)).map(|(name, _)| name.clone()).collect()
}

/// A field of a ModsContents.txt: the quoted text after its key at the start of a line
pub fn contents_field(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix(key).filter(|r| r.starts_with([' ', '\t']))?;
        let rest = rest.trim();
        let inner = rest.strip_prefix('"')?;
        Some(inner.split('"').next().unwrap_or("").to_string()).filter(|v| !v.is_empty())
    })
}

/// `shared_mods` of the game as it is read now
pub fn network_mods() -> Vec<String> {
    let view = install();
    shared_mods(&view.mods, &view.roots)
}

/// The folders a data/ path is looked for in, the first first
pub fn search_path() -> Vec<PathBuf> {
    install().roots.clone()
}

fn install() -> Arc<View> {
    static PLAIN: OnceLock<Arc<View>> = OnceLock::new();
    let chosen = INSTALL.read().unwrap_or_else(|e| e.into_inner()).clone();
    chosen.unwrap_or_else(|| Arc::clone(PLAIN.get_or_init(|| Arc::new(make_view(PathBuf::new(), false, Play::Menus)))))
}

/// The campaign the original plays: its `CurrentCampaign` setting, read from the Wine prefix of
/// the install in `root` when one is found, else "Rainbow Six"
pub fn current_campaign(root: &Path) -> String {
    let named = crate::winreg::prefix_for(root).and_then(|prefix| {
        crate::winreg::game_settings(root, &prefix).get("CurrentCampaign").and_then(|v| v.as_str()).map(|s| s.trim().to_string())
    });
    named.filter(|s| !s.is_empty()).unwrap_or_else(|| FIRST_CAMPAIGN.to_string())
}

/// Which of the original's two sets of mods is on. Its campaign screen turns the campaign mods on
/// and off by campaign; every other screen (the menus, custom mission, training, multiplayer)
/// plays with all of them on, as the main menu leaves them. Levels launched from the command line
/// play as custom missions: `Menus`.
#[derive(Clone, Copy, Debug)]
pub enum Play<'a> {
    Campaign(&'a str),
    Menus,
}

// The campaign mods on, in search order (the first searched first)
fn campaign_layers(play: Play) -> &'static [&'static str] {
    let Play::Campaign(name) = play else { return &[BLACK_OPS, TAKE_DOWN, RAINBOW_SIX] };
    let is = |n: &str| same_name(name, n);
    if is("Training") {
        &[]
    } else if is(RAINBOW_SIX) {
        &[RAINBOW_SIX]
    } else if is(TAKE_DOWN) {
        // Take Down's files over Rainbow Six's
        &[TAKE_DOWN, RAINBOW_SIX]
    } else if is(CLANCY_NOVEL) {
        &[CLANCY_NOVEL]
    } else if is(BLACK_OPS) {
        &[BLACK_OPS]
    } else {
        // Any other name turns the other three on and leaves Black Ops on, as the menus had it
        &[BLACK_OPS, CLANCY_NOVEL, TAKE_DOWN, RAINBOW_SIX]
    }
}

/// The mods `ModsSettings.txt` lists that are in the install's mods folder, in the game's path
/// order (the one searched last first): each name as the file writes it, and its folder. The
/// campaign mods are left out: the game turns those on by campaign whether they are listed or not.
/// The original keeps the listed mods in the order it lists the mods folder, whatever the order of
/// the file's lines (its upper-case name order is assumed here); a file that also carries our
/// order line (`datapath::ORDER_LINE`, a comment the original skips) gives that order instead,
/// with any mod it does not name after them, by name.
pub fn listed_mods(root: &Path) -> Vec<(String, PathBuf)> {
    active_mods(root, false)
}

fn upper_name(name: &str) -> String {
    name.to_uppercase()
}

fn active_mods(root: &Path, warn: bool) -> Vec<(String, PathBuf)> {
    let ours = mods_config_dir().and_then(|dir| crate::datapath::read_our_mods(&dir, root));
    active_mods_from(root, ours.as_deref(), warn)
}

fn active_mods_from(root: &Path, ours: Option<&str>, warn: bool) -> Vec<(String, PathBuf)> {
    let text = match ours {
        Some(text) => text.to_string(),
        None => resolve_here(&root.join(crate::datapath::MODS_SETTINGS)).and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default(),
    };
    let mut found = find_listed(root, &text, warn);
    found.sort_by_key(|(name, _)| upper_name(name));
    let order = crate::datapath::read_mods_order(&text);
    let place = |name: &str| order.iter().position(|o| same_name(o, name));
    // A stable sort: the mods the line names keep its order, the others follow by name
    found.sort_by_key(|(name, _)| place(name).unwrap_or(usize::MAX));
    found
}

// The listed mods, in the file's order, with a warning for each one missing when `warn`
fn find_listed(root: &Path, text: &str, warn: bool) -> Vec<(String, PathBuf)> {
    let listed = crate::datapath::read_mods_settings(text);
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for name in listed {
        if CAMPAIGN_MODS.iter().any(|c| same_name(c, &name)) {
            continue;
        }
        match resolve_here(&root.join("mods").join(&name)).filter(|d| d.is_dir()) {
            Some(dir) if !found.iter().any(|(_, d)| *d == dir) => found.push((name, dir)),
            Some(_) => {}
            None if warn => eprintln!("{} names the mod {name:?}, which is not in {}", crate::datapath::MODS_SETTINGS, root.join("mods").display()),
            None => {}
        }
    }
    found
}

/// The folders of the install's mods folder the MODS page offers, by name (upper-case order, as
/// the original lists the folder): every folder but the four campaign mods, which the game turns on
/// itself, and the ones whose name starts with a dot
pub fn mods_available(root: &Path) -> Vec<String> {
    let Some(dir) = resolve_here(&root.join("mods")).filter(|d| d.is_dir()) else { return Vec::new() };
    let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.') && !CAMPAIGN_MODS.iter().any(|c| same_name(c, n)))
        .collect();
    names.sort_by_key(|n| upper_name(n));
    names
}

/// The entries the campaign screen's GAME list shows: the active folders (data first, the campaign
/// mods the menus turn on, then the listed mods) that hold `mission/mission.lst`, by name. The
/// data folder of a retail game holding its own list shows under the game's title; the data
/// folder of any other install has no name to show and is left out. A folder is a campaign only
/// when its list's campaign holds a mission, and only once: a list with the same bytes as an
/// earlier folder's (a copy of another folder's list) is that campaign again and is left out.
pub fn campaign_names(root: &Path) -> Vec<String> {
    campaign_lists(root).into_iter().map(|(name, _)| name).collect()
}

/// The mission list of the campaign pack `pack` (a name `campaign_names` gives, any case): the pack's own file, the one
/// that made it a pack, whatever listed mod the search path puts before it
pub fn campaign_list(root: &Path, pack: &str) -> Option<PathBuf> {
    campaign_lists(root).into_iter().find(|(name, _)| same_name(name, pack)).map(|(_, path)| path)
}

// Each campaign pack (as `campaign_names`) with its own mission list's file
fn campaign_lists(root: &Path) -> Vec<(String, PathBuf)> {
    let list_of = |dir: &Path| resolve_here(&dir.join("mission").join("mission.lst")).filter(|p| p.is_file());
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    // A game whose own campaign is in its data folder (a retail install) shows it under its title
    // (the title its program names, so an expansion's own install is not shown as Rogue Spear)
    if let Some(game) = crate::gamespec::detect(root).filter(|g| g.base_mission_list.is_some()) {
        let list = game.base_mission_list.unwrap_or_default();
        if let Some(path) = resolve_here(&root.join(game.data_root).join(list)).filter(|p| p.is_file()) {
            found.push((crate::gamespec::program_title(root).unwrap_or(game.title).to_string(), path));
        }
    }
    // The path list's order: Rainbow Six, Take Down, Clancy Novel (never on in Black Ops), Black Ops, the mods
    for name in [RAINBOW_SIX, TAKE_DOWN, BLACK_OPS] {
        if let Some(dir) = resolve_here(&root.join("mods").join(name)).filter(|d| d.is_dir()) {
            if let Some(path) = list_of(&dir) {
                found.push((dir.file_name().map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned()), path));
            }
        }
    }
    found.extend(listed_mods(root).into_iter().filter_map(|(name, dir)| list_of(&dir).map(|path| (name, path))));
    // The earlier of two lists with the same bytes stays; a list whose campaign is empty is none
    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut out = Vec::new();
    for (name, path) in found {
        let bytes = std::fs::read(&path).unwrap_or_default();
        if seen.contains(&bytes) {
            continue;
        }
        let has_campaign = !crate::shell::content::campaign_missions(&String::from_utf8_lossy(&bytes)).is_empty();
        seen.push(bytes);
        if has_campaign {
            out.push((name, path));
        }
    }
    out
}

/// Where a data/ path is looked for, in order, outside campaign play (the menus, custom missions,
/// training, our command-line launches). A mod's folders are like data's: mods/NAME/kit.
pub fn sources_of(root: &Path) -> Vec<PathBuf> {
    search_order(root, Play::Menus)
}

/// The folders the install in use at `root` is searching now, else the set of `play` in `root`:
/// what a reader that keeps its own list of the folders (the shell's) starts from, so that it is
/// the engine's one set
pub fn sources_in_use(root: &Path, play: Play) -> Vec<PathBuf> {
    if in_use(root) {
        return install().roots.clone();
    }
    search_order(root, play)
}

/// The engine reads from this folder: the install chosen, or the current folder when none was
pub fn in_use(root: &Path) -> bool {
    let now = install();
    now.root.as_deref() == Some(root) || (now.root.is_none() && (root.as_os_str().is_empty() || root == Path::new(".")))
}

/// Where a data/ path is looked for, in order, in campaign play: the campaign the original's
/// settings name
pub fn campaign_sources(root: &Path) -> Vec<PathBuf> {
    search_order(root, Play::Campaign(&current_campaign(root)))
}

/// Where a data/ path is looked for, in order, as the original searches: the mods
/// `ModsSettings.txt` lists (the last of `listed_mods` first), then the campaign mods that are on,
/// then the install's data folder; a listed mod played as a campaign comes first of all. Mods it
/// does not list are never searched. Not settled: the
/// order Windows (or Wine) lists the folders in is not confirmed here; upper-case name order is
/// the assumption.
pub fn search_order(root: &Path, play: Play) -> Vec<PathBuf> {
    order_from(root, play, active_mods(root, true))
}

// search_order, with the listed mods already read
fn order_from(root: &Path, play: Play, mut listed: Vec<(String, PathBuf)>) -> Vec<PathBuf> {
    listed.reverse();
    // A campaign mod played is searched first, so that its own mission list is the one read
    // whatever other campaign mods are on, with no cap on how many campaigns there are
    if let Play::Campaign(name) = play {
        if let Some(at) = listed.iter().position(|(n, _)| same_name(n, name)) {
            let mine = listed.remove(at);
            listed.insert(0, mine);
        }
    }
    let listed: Vec<PathBuf> = listed.into_iter().map(|(_, dir)| dir).collect();
    let campaigns = campaign_layers(play).iter().filter_map(|name| resolve_here(&root.join("mods").join(name)).filter(|d| d.is_dir()));
    let data = resolve_here(&root.join("data")).unwrap_or_else(|| root.join("data"));
    listed.into_iter().chain(campaigns).chain(std::iter::once(data)).collect()
}

fn with_folders(dirs: Vec<PathBuf>) -> Vec<Source> {
    dirs.into_iter().map(|dir| {
        let folders = directory_index(&dir).into_iter().flat_map(|index| {
            index.names.iter().filter(|name| dir.join(name).is_dir()).cloned().collect::<Vec<_>>()
        }).collect();
        Source { dir, folders }
    }).collect()
}

/// The one rule every lookup, listing and index here folds a name by: `\` is `/`, then Unicode
/// lower-case. The data comes from Windows, where names match whatever their case and either slash.
pub fn fold(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

fn fold_os(name: &std::ffi::OsStr) -> String {
    fold(&name.to_string_lossy())
}

/// Whether two names are the same under `fold`
pub fn same_name(a: &str, b: &str) -> bool {
    fold(a) == fold(b)
}

// The path with a `\` in it read as `/`, as a path from the data's own text (a MAP's texture folder,
// a list's entry) writes it
fn unslashed(path: &Path) -> std::borrow::Cow<'_, Path> {
    match path.to_str() {
        Some(text) if text.contains('\\') => std::borrow::Cow::Owned(PathBuf::from(text.replace('\\', "/"))),
        _ => std::borrow::Cow::Borrowed(path),
    }
}

// The rest of a path under data/, if it is one
fn under_data(path: &Path) -> Option<&Path> {
    let mut parts = path.components();
    match parts.next() {
        Some(Component::Normal(first)) if fold_os(first) == "data" => Some(parts.as_path()),
        _ => None,
    }
}

// Where a path can be: for a data/ path, the same path in each source that has its first folder
fn places_of<'a>(sources: impl IntoIterator<Item = &'a Source>, path: &Path) -> Vec<PathBuf> {
    let path = unslashed(path);
    let Some(rest) = under_data(&path) else { return vec![path.to_path_buf()] };
    let mut parts = rest.components();
    let Some(Component::Normal(first)) = parts.next() else {
        return sources.into_iter().map(|s| s.dir.clone()).collect();
    };
    sources.into_iter().filter_map(|s| {
        let want = fold_os(first);
        let folder = s.folders.iter().find(|f| fold_os(f) == want)?;
        Some(s.dir.join(folder).join(parts.as_path()))
    }).collect()
}

/// The file as it is on disk. A data/ path is looked for in the active mods, then in the
/// install's data folder (see search_order). Each part of the path matches in any case. An exact
/// match wins over one that differs only in case, and among those the first in sorted order.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let start = Instant::now();
    let found = resolve_with(&install().sources, &overlay(), path);
    warn_if_slow(start, "finding", path);
    found
}

/// The file `rel` (a path under data/, such as `bitmap/mm_bg.rsb`) in these folders laid out like
/// data/ (the first searched first, the last data's own), with the language's fonts and the
/// reticle set chosen, as `resolve` reads the install in use: for a reader that keeps its own list
/// of folders (the shell's `DataPath`)
pub fn resolve_in(dirs: &[PathBuf], rel: &Path) -> Option<PathBuf> {
    resolve_dirs(dirs, &overlay(), rel)
}

fn resolve_dirs(dirs: &[PathBuf], over: &Overlay, rel: &Path) -> Option<PathBuf> {
    let alt = language_fonts(rel, over.language);
    let mut all: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    if let Some(set) = &over.reticles {
        all.insert(set_place(over, all.len()), set.dir.as_path());
    }
    let data = all.len().saturating_sub(1);
    all.iter().enumerate().find_map(|(i, dir)| {
        let wanted = alt.iter().map(PathBuf::as_path).filter(|_| i == data).chain(std::iter::once(rel));
        wanted.into_iter().find_map(|want| resolve_here(&dir.join(want)))
    })
}

/// The game folder the engine reads from: the install chosen, else the current folder
pub fn root_or_here() -> PathBuf {
    root().unwrap_or_else(|| PathBuf::from("."))
}

/// As `resolve`, looking in these folders laid out like data/ (the first searched first) instead
/// of the install's: for a reader to be tried on its own set of layers
pub fn resolve_from(dirs: &[PathBuf], path: &Path) -> Option<PathBuf> {
    resolve_with(&with_folders(dirs.to_vec()), &Overlay::default(), path)
}

// What the player's language and reticle choices change in what the game reads, as read-time
// layers over the install (Black Ops's own tools copy files into the install; nothing is written
// here). The settings are loaded after the install is chosen, so they can change at run time.
#[derive(Default)]
struct Overlay {
    // The language, as an index into LANGUAGES; 0 (English) changes nothing
    language: usize,
    // The chosen reticle set's data folder, which sits over data's own files and under every mod
    reticles: Option<Source>,
    // The set is one the launcher made: it sits over the mods too, as it was made from the list they give
    ours: bool,
}

// Where the chosen set goes among `n` folders, the first searched first and data's own last
fn set_place(over: &Overlay, n: usize) -> usize {
    if over.ours { 0 } else { n.saturating_sub(1) }
}

static OVERLAY: RwLock<Overlay> = RwLock::new(Overlay { language: 0, reticles: None, ours: false });

// Counts the changes to the choices, for what caches what it read (see changes)
static CHANGES: AtomicU64 = AtomicU64::new(0);

// Counts the installs and search sets made, for what only they change
static INSTALLS: AtomicU64 = AtomicU64::new(0);

fn overlay() -> std::sync::RwLockReadGuard<'static, Overlay> {
    OVERLAY.read().unwrap_or_else(|e| e.into_inner())
}

/// The languages Black Ops's language tool offers, in the order of the registry value it writes
/// (0 to 4): the name, and the two letters its `fontsXX.fdf` ends in
pub const LANGUAGES: [(&str, &str); 5] = [("english", "EN"), ("french", "FR"), ("german", "DE"), ("spanish", "ES"), ("italian", "IT")];

/// The languages' names, in order
pub const LANGUAGE_NAMES: [&str; 5] = [LANGUAGES[0].0, LANGUAGES[1].0, LANGUAGES[2].0, LANGUAGES[3].0, LANGUAGES[4].0];

// The folder of the reticle sets in an install, and the folder in a set that is laid out like
// data/ (what Black Ops's reticle tool lists, and copies over data)
const RETICLE_SETS: &str = "rets";
const RETICLE_SET_DATA: &str = "data";

/// Reads the game in this language from now on: a request for `font/fonts.fdf` gets the
/// language's `fontsXX.fdf`, as Black Ops's language tool copies it over `fonts.fdf`. 0 is
/// English, the plain file. A language with no such file reads English.
pub fn set_language(index: usize) {
    let index = if index < LANGUAGES.len() { index } else { 0 };
    OVERLAY.write().unwrap_or_else(|e| e.into_inner()).language = index;
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// The selected language's index into LANGUAGES.
pub fn language() -> usize {
    overlay().language
}

/// Reads the game with this reticle set of the install from now on (its name as `reticle_sets`
/// gives it), or its own files with None
pub fn set_reticle_set(name: Option<&str>) {
    let chosen = reticle_overlay(&root_or_here(), our_sets_root().as_deref(), name);
    let mut over = OVERLAY.write().unwrap_or_else(|e| e.into_inner());
    (over.reticles, over.ours) = (chosen.reticles, chosen.ours);
    drop(over);
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// Whether the reticle set chosen is one the launcher made
pub fn reticle_set_is_ours() -> bool {
    overlay().ours
}

/// The file of what the chosen set adds to its list (`reticle::Extras`): only a set the launcher made has any, so
/// Stock and the sets of an install are drawn from their lists alone
pub fn reticle_extras_file() -> Option<PathBuf> {
    extras_of(&overlay())
}

/// How many times the language or the reticle set has been set: a reader that keeps what it read
/// reads again when this has changed
pub fn changes() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// The folder inside `rets` the launcher does its work in (a set being written, the old set while the new one takes its
/// place, the lock held while either is done): never a set. Every other folder with a `data` folder is one, whatever its
/// name
pub const SET_WORK: &str = ".launcher-work";

/// The marks of the launcher's work on a set `S` in `SET_WORK`: `S.part-TAG` the set being written, `S.old-TAG` the old
/// set, `S.lock` the lock
pub const SET_STAGED: &str = ".part-";
pub const SET_OLD: &str = ".old-";
pub const SET_LOCK: &str = ".lock";

/// The name in `SET_WORK` of the launcher's work `mark` (`SET_STAGED`, `SET_OLD`, `SET_LOCK`) for the set `set`, `tag`
/// telling one write from another
pub fn set_work_name(set: &str, mark: &str, tag: &str) -> String {
    format!("{set}{mark}{tag}")
}

/// Whether `name` in `rets` is the launcher's work folder, not a set
pub fn is_set_work(name: &str) -> bool {
    name == SET_WORK
}

/// The reticle sets the install has, by name, in name order: the folders of its `rets` folder
/// that hold a `data` folder
pub fn reticle_sets(root: &Path) -> Vec<String> {
    let Some(dir) = resolve_here(&root.join(RETICLE_SETS)).filter(|d| d.is_dir()) else { return Vec::new() };
    let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| resolve_here(&e.path().join(RETICLE_SET_DATA)).is_some_and(|d| d.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        // The launcher's own work beside a set (a set being written, the old one stepping aside) is never one to choose
        .filter(|n| !is_set_work(n)).collect();
    names.sort_by_key(|n| fold(n));
    names
}

/// What a reader made from the game's files keeps, made again when the files it read from have
/// changed (`changes`, the epoch of the data view: the install, the mods, the campaign, the
/// language or the reticle set). What was made before stays alive for whoever still holds it, then
/// goes.
pub struct ByChanges<T>(Mutex<Option<(u64, Arc<T>)>>);

impl<T> ByChanges<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// The value for the choices in force now, from `make` when there is none yet or they changed
    pub fn get(&self, make: impl FnOnce() -> T) -> Arc<T> {
        self.get_at(changes(), make)
    }

    /// As `get`, for the choices counted `generation`
    pub fn get_at(&self, generation: u64, make: impl FnOnce() -> T) -> Arc<T> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match &*slot {
            Some((at, value)) if *at == generation => Arc::clone(value),
            _ => {
                let value = Arc::new(make());
                *slot = Some((generation, Arc::clone(&value)));
                value
            }
        }
    }
}

impl<T> Default for ByChanges<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The choices of the reticle setting: "default" (the game's own files), then the install's sets
/// by name. Made again when the install in use changes. The setting's list has to be `'static`:
/// each distinct list is kept once for the run, so switching back and forth keeps no more.
pub fn reticle_choices() -> &'static [&'static str] {
    static CHOICES: ByChanges<&'static [&'static str]> = ByChanges::new();
    static KEPT: Mutex<Vec<&'static [&'static str]>> = Mutex::new(Vec::new());
    // Only a new install or set of mods can change the sets on offer, not the player's own choice
    *CHOICES.get_at(INSTALLS.load(Ordering::Relaxed), || {
        let sets = reticle_sets_with(&root_or_here(), our_sets_root().as_deref());
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(same) = kept.iter().find(|k| k.len() == sets.len() + 1 && k[1..].iter().zip(&sets).all(|(a, b)| a == b)) {
            return *same;
        }
        let list: &'static [&'static str] = Box::leak(std::iter::once("default").chain(sets.into_iter().map(|n| &*Box::leak(n.into_boxed_str()))).collect::<Vec<_>>().into_boxed_slice());
        kept.push(list);
        list
    })
}

// A reticle set's data folder as a source, when the install has the set
fn reticle_source(root: &Path, name: &str) -> Option<Source> {
    let dir = resolve_here(&root.join(RETICLE_SETS).join(name).join(RETICLE_SET_DATA)).filter(|d| d.is_dir())?;
    with_folders(vec![dir]).pop()
}

/// The folder that holds the launcher's reticle sets, outside the user's install:
/// the user data folder (`rogue-reborn` under `$XDG_DATA_HOME`), whose `rets` is laid out as an
/// install's
pub fn our_sets_root() -> Option<PathBuf> {
    user_data_dir_for(|name| std::env::var_os(name))
}

/// The folder our mods list is kept in (the user data folder). Tests keep it in a folder of their
/// own, set per test thread, so none writes the user's.
pub fn mods_config_dir() -> Option<PathBuf> {
    #[cfg(test)]
    return TEST_MODS_CONFIG.with(|c| c.borrow().clone());
    #[cfg(not(test))]
    our_sets_root()
}

#[cfg(test)]
thread_local! {
    static TEST_MODS_CONFIG: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Test only: where this thread keeps the mods list
#[cfg(test)]
pub fn set_mods_config_for_test(dir: PathBuf) {
    TEST_MODS_CONFIG.with(|c| *c.borrow_mut() = Some(dir));
}

/// The engine's user data folder: `rogue-reborn` under `$XDG_DATA_HOME`, or `~/.local/share`, or (on Windows, whose
/// desktop sets no `HOME`) `%LOCALAPPDATA%`
/// (results, sessions and the launcher's files live there)
pub fn user_data_dir_for(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    if let Some(base) = crate::portable::base(&var, "XDG_DATA_HOME", "data") {
        return Some(base.join("rogue-reborn"));
    }
    let dir = |name: &str| var(name).map(PathBuf::from).filter(|d| d.is_absolute());
    let base = dir("XDG_DATA_HOME").or_else(|| dir("HOME").map(|h| h.join(".local").join("share"))).or_else(|| dir("LOCALAPPDATA"))?;
    Some(base.join("rogue-reborn"))
}

/// The end of the name of a set the launcher makes, as the setting has it ("Kenney (launcher)"): such a name is looked for
/// in the launcher's own folder only, so no set of the install's stands in for it
pub const OUR_SET_MARK: &str = " (launcher)";

/// The setting's name of the launcher's set `set` ("Kenney")
pub fn our_set_name(set: &str) -> String {
    format!("{set}{OUR_SET_MARK}")
}

/// The launcher's set a setting's name is, without its mark; None for any other set
pub fn our_set(name: &str) -> Option<&str> {
    name.strip_suffix(OUR_SET_MARK).filter(|s| !s.is_empty())
}

/// The folder the launcher's sets for the install in `install` are in, laid out as an install, under our data folder
/// `data`: one for each install, as a set is made from the install's own list of sights
pub fn our_sets_for(data: &Path, install: &Path) -> PathBuf {
    data.join("crosshairs").join(crate::datapath::install_key(install))
}

/// The install's reticle sets and then those of `extra` (laid out as an install), a name in both
/// listed once (the install's), and last the launcher's for this install, each by its marked name (`our_set_name`)
pub fn reticle_sets_with(root: &Path, extra: Option<&Path>) -> Vec<String> {
    let mut names = reticle_sets(root);
    names.retain(|n| our_set(n).is_none());
    for name in extra.map(reticle_sets).unwrap_or_default() {
        if !names.iter().any(|n| same_name(n, &name)) {
            names.push(name);
        }
    }
    names.extend(extra.map(|e| reticle_sets(&our_sets_for(e, root))).unwrap_or_default().iter().map(|n| our_set_name(n)));
    names
}

/// A reticle set by name: one with the launcher's mark from the launcher's folder for this install alone, any other from
/// the install, else from the engine's data folder `extra`
fn reticle_source_with(root: &Path, extra: Option<&Path>, name: &str) -> Option<Source> {
    if let Some(ours) = our_set(name) {
        return reticle_source(&our_sets_for(extra?, root), ours);
    }
    reticle_source(root, name).or_else(|| extra.and_then(|o| reticle_source(o, name)))
}

// What the reticle setting `name` lays over the install in `root`, `data` being our data folder
fn reticle_overlay(root: &Path, data: Option<&Path>, name: Option<&str>) -> Overlay {
    let reticles = name.and_then(|name| reticle_source_with(root, data, name));
    Overlay { language: 0, ours: reticles.is_some() && name.and_then(our_set).is_some(), reticles }
}

// The extras file of the set chosen, one the launcher made
fn extras_of(over: &Overlay) -> Option<PathBuf> {
    over.reticles.as_ref().filter(|_| over.ours).and_then(|set| resolve_here(&set.dir.join(crate::reticle::EXTRAS_FILE)))
}

// The sources with the reticle set among them: over data (the last), under the mods
fn layers<'a>(sources: &'a [Source], over: &'a Overlay) -> Vec<&'a Source> {
    let mut all: Vec<&Source> = sources.iter().collect();
    if let Some(set) = &over.reticles {
        all.insert(set_place(over, all.len()), set);
    }
    all
}

// The language's fonts file for a request for the plain one (`font/fonts.fdf`): the same folder's
// `fontsXX.fdf`. English and the other requests have none.
fn language_fonts(path: &Path, language: usize) -> Option<PathBuf> {
    let code = LANGUAGES.get(language).filter(|_| language > 0)?.1;
    let is = |part: Option<&std::ffi::OsStr>, name: &str| part.is_some_and(|p| fold_os(p) == name);
    (is(path.file_name(), "fonts.fdf") && is(path.parent()?.file_name(), "font")).then(|| path.with_file_name(format!("fonts{code}.fdf")))
}

fn resolve_with(sources: &[Source], over: &Overlay, path: &Path) -> Option<PathBuf> {
    let alt = language_fonts(path, over.language);
    // A path outside data/ (the menus find the folder first) has no layers: the language's file, else the plain one
    if under_data(path).is_none() {
        return alt.iter().map(|p| p.as_path()).chain(std::iter::once(path)).find_map(resolve_here);
    }
    // The language's file replaces data's fonts.fdf only, as the tool copies over data's file: a
    // mod's own fonts.fdf, searched before data, still wins
    let all = layers(sources, over);
    let data = all.len().saturating_sub(1);
    all.iter().enumerate().find_map(|(i, source)| {
        let wanted = alt.iter().map(|p| p.as_path()).filter(|_| i == data).chain(std::iter::once(path));
        wanted.into_iter().find_map(|want| places_of([*source], want).iter().find_map(|p| resolve_here(p)))
    })
}

/// Every file in a data folder, from the install and its mods. A name in an earlier source hides
/// the same name, in any case, in a later one. Sorted by name, ignoring case.
pub fn list(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    let start = Instant::now();
    let files = list_in(&layers(&install().sources, &overlay()), dir, true);
    warn_if_slow(start, "listing", dir);
    files
}

/// Every entry of a folder: a data/ folder from every folder of the search path (a name in an
/// earlier folder hides the same name in a later one), any other folder as it is. For a reader that
/// would list the folder itself.
pub fn files(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    if under_data(dir).is_some() {
        return list(dir);
    }
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

/// As `list`, looking in these folders laid out like data/ (the first searched first) instead of
/// the install's: for a reader to be tried on its own set of layers
pub fn list_from(dirs: &[PathBuf], dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let sources = with_folders(dirs.to_vec());
    list_in(&sources.iter().collect::<Vec<_>>(), dir.as_ref(), true)
}

/// Every file in a data folder, from the install and its mods, keeping files that share a name.
/// Black Ops mods have plans of the same name for different maps. In source order, then by name.
pub fn list_every(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let dir = dir.as_ref();
    let start = Instant::now();
    let files = list_in(&layers(&install().sources, &overlay()), dir, false);
    warn_if_slow(start, "listing", dir);
    files
}

/// As `list_every`, looking in these folders laid out like data/ (the first searched first) instead
/// of the install's: for a reader to be tried on its own set of layers
pub fn list_every_from(dirs: &[PathBuf], dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let sources = with_folders(dirs.to_vec());
    list_in(&sources.iter().collect::<Vec<_>>(), dir.as_ref(), false)
}

fn list_in(sources: &[&Source], dir: &Path, hide_repeats: bool) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    let mut files = Vec::new();
    for place in places_of(sources.iter().copied(), dir).iter().filter_map(|p| resolve_here(p)) {
        let Some(index) = directory_index(&place) else { continue };
        let mut names: Vec<_> = index.names.iter().collect();
        names.sort_unstable();
        for name in names {
            if !hide_repeats || seen.insert(fold_os(name)) {
                files.push(place.join(name));
            }
        }
    }
    if hide_repeats {
        files.sort_by_key(|p| p.file_name().map(fold_os));
    }
    files
}

/// Find a named entry as the merged listing would, with no need to build the whole list.
pub(crate) fn find_listed_file(dir: &Path, name: &str, dirs: Option<&[PathBuf]>) -> Option<PathBuf> {
    let over = overlay();
    let view = install();
    let explicit;
    let sources = match dirs {
        Some(dirs) => {
            explicit = with_folders(dirs.to_vec());
            explicit.iter().collect()
        }
        None => layers(&view.sources, &over),
    };
    let want = fold(name);
    places_of(sources, dir).into_iter().find_map(|place| {
        let place = resolve_here(&place)?;
        let index = directory_index(&place)?;
        Some(place.join(index.folded.get(&want)?))
    })
}

fn warn_if_slow(start: Instant, what: &str, path: &Path) {
    let took = start.elapsed();
    if took > SLOW {
        eprintln!("warning: {what} {} took {:.1} ms", path.display(), took.as_secs_f64() * 1000.0);
    }
}

/// Whether the folder holds the data of a game rr plays (the Rogue Spear family: its maps and
/// textures), found by its files
/// Why `dir` is not an install rr plays, or None when it is one
pub fn not_an_install(dir: &Path) -> Option<String> {
    if is_install(dir) {
        return None;
    }
    Some(match crate::gamespec::detect(dir) {
        Some(game) => format!("this is {} data, which rr cannot play yet", game.title),
        None => "no game data there (it needs data/map and data/texture)".to_string(),
    })
}

pub fn is_install(dir: &Path) -> bool {
    crate::gamespec::detect(dir).is_some_and(|g| g.playable)
}

/// Whether the path exists, matching each part of it in any letter case
pub(crate) fn exists_any_case(path: &Path) -> bool {
    resolve_here(path).is_some()
}

#[cfg(test)]
thread_local! {
    static DIRECTORY_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DirectoryStamp {
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    created: Option<std::time::SystemTime>,
}

impl DirectoryStamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_dir() {
            return None;
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            modified: meta.modified().ok()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
            #[cfg(not(unix))]
            created: meta.created().ok(),
        })
    }
}

struct DirectoryIndex {
    names: Vec<OsString>,
    // Names by their lower-case form (full Unicode lower-casing, the one rule for listing and
    // finding alike)
    folded: HashMap<String, OsString>,
}

impl DirectoryIndex {
    fn read(dir: &Path) -> Option<Self> {
        #[cfg(test)]
        DIRECTORY_SCANS.with(|n| n.set(n.get() + 1));
        let names: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name()).collect();
        let mut index = Self { names, folded: HashMap::new() };
        let mut sorted: Vec<_> = index.names.iter().collect();
        sorted.sort_unstable();
        for name in sorted {
            index.folded.entry(fold_os(name)).or_insert_with(|| name.clone());
        }
        Some(index)
    }
}

fn directory_index(dir: &Path) -> Option<Arc<DirectoryIndex>> {
    type Cache = HashMap<PathBuf, (DirectoryStamp, Arc<DirectoryIndex>)>;
    static INDEXES: OnceLock<Mutex<Cache>> = OnceLock::new();
    // Directories without a usable timestamp can still be read.
    let Some(stamp) = DirectoryStamp::of(dir) else { return DirectoryIndex::read(dir).map(Arc::new) };
    let mut indexes = INDEXES.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached, index)) = indexes.get(dir) {
        if *cached == stamp {
            return Some(Arc::clone(index));
        }
    }
    let index = Arc::new(DirectoryIndex::read(dir)?);
    indexes.insert(dir.to_path_buf(), (stamp, Arc::clone(&index)));
    Some(index)
}

// The path as it is on disk, matching each part in any case
fn resolve_here(path: &Path) -> Option<PathBuf> {
    let unslashed = unslashed(path);
    let path = unslashed.as_ref();
    if path.exists() {
        return Some(path.to_path_buf());
    }
    // Only the leaf needs a case-insensitive lookup when its parent is already named exactly.
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        let dir = if parent.as_os_str().is_empty() { Path::new(".") } else { parent };
        if let Some(index) = directory_index(dir) {
            return index.folded.get(&fold(name)).map(|name| parent.join(name));
        }
    }
    let mut real = PathBuf::new();
    for part in path.components() {
        let tried = real.join(part);
        real = if tried.exists() {
            tried
        } else {
            let want = part.as_os_str().to_str()?;
            let dir = if real.as_os_str().is_empty() { Path::new(".") } else { real.as_path() };
            let index = directory_index(dir)?;
            real.join(index.folded.get(&fold(want))?)
        };
    }
    Some(real)
}

/// Where to read the game from, and why. `None` reads ./data, as when no install is chosen.
/// In order: --game-dir, ./data, the folder saved in the config, then the usual install places,
/// Rogue Spear before Black Ops.
pub fn find_install(flag: Option<&Path>, saved: Option<&Path>) -> Result<Option<PathBuf>, String> {
    find_install_from(Path::new("."), flag, saved)
}

/// The install the launcher opens, started in `here`: `--game-dir` (`flag`) when given (refused with the reason when
/// it is no install), else the folder chosen in its LIBRARY (`saved`) when it still holds a game, a later engine's
/// included, else a later engine's game in `here`, else as `find_install` finds it, else `here`
pub fn launcher_root(here: &Path, flag: Option<&Path>, saved: Option<&Path>) -> Result<PathBuf, String> {
    let later = |dir: &Path| crate::gamespec::detect(dir).is_some_and(|g| g.family == crate::gamespec::EngineFamily::Later);
    if let Some(dir) = flag {
        if later(dir) {
            return Ok(dir.to_path_buf());
        }
    } else if let Some(dir) = saved.filter(|d| is_install(d) || later(d)) {
        return Ok(dir.to_path_buf());
    } else if later(here) {
        return Ok(here.to_path_buf());
    }
    Ok(find_install_from(here, flag, saved)?.unwrap_or_else(|| here.to_path_buf()))
}

// find_install, with the folder the process runs in named (`here`)
fn find_install_from(here: &Path, flag: Option<&Path>, saved: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(dir) = flag {
        return match not_an_install(dir) {
            None => Ok(Some(dir.to_path_buf())),
            Some(why) => Err(format!("--game-dir {}: {why}", dir.display())),
        };
    }
    // A data folder here is the game only when it holds a game's data: a folder some tool made
    // (a menus file, say) must not take the start over from the saved or installed game
    if is_install(here) {
        return Ok(None);
    }
    let found = saved.map(Path::to_path_buf).into_iter().chain(install_places()).find(|d| is_install(d));
    if found.is_none() {
        eprintln!("warning: no game data found. Copy the game's data folder here, or pass --game-dir with the game's install folder.");
    }
    Ok(found)
}

// Where Rogue Spear and Black Ops are usually installed on this machine
fn install_places() -> Vec<PathBuf> {
    let mut places = Vec::new();
    if cfg!(windows) {
        places.extend(registry(r"HKLM\SOFTWARE\WOW6432Node\Red Storm Entertainment\Rogue Spear", "InstallationPath"));
        places.extend(uninstall_entries("Black Ops"));
        let program_files = ["ProgramFiles(x86)", "ProgramFiles"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect();
        places.extend(game_folders(program_files));
    } else {
        // Wine prefixes: the chosen one, the default, Lutris's and Bottles'
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut prefixes: Vec<PathBuf> = std::env::var_os("WINEPREFIX").map(PathBuf::from).into_iter().collect();
        if let Some(home) = &home {
            prefixes.push(home.join(".wine"));
            for dir in [home.join("Games"), home.join(".local/share/bottles/bottles")] {
                let mut found: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
                found.sort();
                prefixes.extend(found);
            }
        }
        let program_files = prefixes.iter().flat_map(|p| [p.join("drive_c/Program Files (x86)"), p.join("drive_c/Program Files")]).collect();
        places.extend(game_folders(program_files));
    }
    places
}

// Each game's default folder under each Program Files folder, the preferred game first
fn game_folders(program_files: Vec<PathBuf>) -> Vec<PathBuf> {
    GAMES.iter().flat_map(|game| program_files.iter().map(move |pf| pf.join("Red Storm Entertainment").join(game))).collect()
}

// The install folders of the programs whose name in Windows' list of installed programs has
// these words in it. Installers differ in where they put the entry, so all three lists are read.
fn uninstall_entries(name: &str) -> Vec<PathBuf> {
    let lists = [
        r"HKLM\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    lists.iter()
        .flat_map(|list| keys_named(&reg(&["query", list, "/s", "/f", name, "/d"]), name))
        .filter_map(|key| registry(&key, "InstallLocation"))
        .collect()
}

// The keys in `reg query /s` output whose DisplayName has these words in it
fn keys_named(text: &str, name: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut key = None;
    for line in text.lines() {
        if line.starts_with("HKEY_") {
            key = Some(line.trim().to_string());
        } else if let (Some(k), Some(shown)) = (&key, registry_value(line, "DisplayName")) {
            if shown.to_string_lossy().contains(name) && !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }
    keys
}

// A text value from the Windows registry
fn registry(key: &str, value: &str) -> Option<PathBuf> {
    registry_value(&reg(&["query", key, "/v", value]), value)
}

// What `reg` prints
fn reg(args: &[&str]) -> String {
    let mut command = std::process::Command::new("reg");
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashes up
        command.creation_flags(0x0800_0000);
    }
    command.output().map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
}

// The value in `reg query` output: "    InstallationPath    REG_SZ    C:\Games\Rogue Spear"
fn registry_value(text: &str, value: &str) -> Option<PathBuf> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(value)?.trim_start().strip_prefix("REG_SZ")?.trim();
        (!rest.is_empty()).then(|| PathBuf::from(rest))
    })
}

// The error to give when no case of the path exists
fn not_found(path: &Path) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, format!("{}: no such file in any case", path.display()))
}

pub fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    std::fs::read(resolve(path).ok_or_else(|| not_found(path))?)
}

/// A data file from every place the search path holds it, the most important first (the file
/// `read` gives comes first): for files whose places each add to the earlier ones, as the string
/// tables do
pub fn read_every(path: impl AsRef<Path>) -> Vec<Vec<u8>> {
    let path = path.as_ref();
    if under_data(path).is_none() {
        return read_layers(std::iter::empty(), path);
    }
    read_layers(layers(&install().sources, &overlay()), path)
}

/// As `read_every`, using the given data folders in search order.
pub(crate) fn read_every_from(dirs: &[PathBuf], path: impl AsRef<Path>) -> Vec<Vec<u8>> {
    let sources = with_folders(dirs.to_vec());
    read_layers(sources.iter(), path.as_ref())
}

fn read_layers<'a>(sources: impl IntoIterator<Item = &'a Source>, path: &Path) -> Vec<Vec<u8>> {
    places_of(sources, path).into_iter().filter_map(|p| resolve_here(&p).and_then(|p| std::fs::read(p).ok())).collect()
}

pub fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
    let path = path.as_ref();
    std::fs::read_to_string(resolve(path).ok_or_else(|| not_found(path))?)
}

pub fn read_dir(path: impl AsRef<Path>) -> std::io::Result<std::fs::ReadDir> {
    let path = path.as_ref();
    std::fs::read_dir(resolve(path).ok_or_else(|| not_found(path))?)
}

pub fn open(path: impl AsRef<Path>) -> std::io::Result<std::fs::File> {
    let path = path.as_ref();
    std::fs::File::open(resolve(path).ok_or_else(|| not_found(path))?)
}

#[cfg(test)]
mod network_mods_tests {
    use super::*;

    #[test]
    fn a_mod_one_side_alone_needs_is_not_compared() {
        let game = tempfile::tempdir().unwrap();
        let kinds = [("Both", Some("Server-Client")), ("Served", Some("server-side")), ("Seen", Some("CLIENT-SIDE")), ("Silent", None)];
        let (names, roots): (Vec<String>, Vec<PathBuf>) = kinds.iter().map(|(name, kind)| {
            let dir = game.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(k) = kind {
                std::fs::write(dir.join("modscontents.txt"), format!("NAME\t\"{name}\"\nMULTIPLAYER\t\t\"{k}\"\n")).unwrap();
            }
            (name.to_string(), dir)
        }).unzip();
        assert_eq!(shared_mods(&names, &roots), ["Both", "Silent"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A new folder where case matters, as on Linux, or None where Windows will not allow it
    fn case_sensitive_dir(name: &str) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-case-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        if cfg!(windows) {
            let made = std::process::Command::new("fsutil").args(["file", "setCaseSensitiveInfo"]).arg(&dir).arg("enable")
                .output().is_ok_and(|o| o.status.success());
            if !made {
                eprintln!("skipped: cannot make a case-sensitive folder here");
                return None;
            }
        }
        Some(dir)
    }

    /// A program started from the Windows desktop has no HOME: plans, saves, sessions and marks still get a folder
    #[test]
    fn the_user_data_folder_is_found_with_no_home_as_on_windows() {
        let root = std::env::temp_dir();
        let at = |set: &[(&str, &str)]| {
            let set: Vec<(String, std::ffi::OsString)> = set.iter().map(|(k, d)| (k.to_string(), root.join(d).into_os_string())).collect();
            user_data_dir_for(|name| set.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
        };
        assert_eq!(at(&[("LOCALAPPDATA", "local")]), Some(root.join("local").join("rogue-reborn")));
        assert_eq!(at(&[("LOCALAPPDATA", "local"), ("HOME", "home")]), Some(root.join("home").join(".local").join("share").join("rogue-reborn")));
        assert_eq!(at(&[("LOCALAPPDATA", "local"), ("XDG_DATA_HOME", "xdg")]), Some(root.join("xdg").join("rogue-reborn")));
        assert_eq!(at(&[]), None);
    }

    #[test]
    fn a_path_is_found_whatever_its_case() {
        let Some(dir) = case_sensitive_dir("find") else { return };
        std::fs::create_dir_all(dir.join("Sound/English")).unwrap();
        std::fs::write(dir.join("Sound/English/L_EAIRNI.wav"), "wav").unwrap();
        let asked = dir.join("sound/english/l_eairni.wav");
        assert!(std::fs::read(&asked).is_err(), "the folder should be case-sensitive");
        assert_eq!(resolve(&asked), Some(dir.join("Sound/English/L_EAIRNI.wav")));
        assert_eq!(read_to_string(dir.join("SOUND/english/L_eairni.WAV")).unwrap(), "wav");
        assert!(read_dir(dir.join("sound")).is_ok());
        assert_eq!(resolve(&dir.join("sound/nothing.wav")), None);
        assert_eq!(read(dir.join("sound/nothing.wav")).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mod_loading_index_reuses_a_directory_and_finds_new_files() {
        let Some(dir) = case_sensitive_dir("index") else { return };
        let root = [dir.join("mod"), dir.join("base")];
        for source in &root {
            std::fs::create_dir_all(source.join("kit")).unwrap();
        }
        let base_file = root[1].join("kit/RIFLE.WPN");
        let mod_file = root[0].join("kit/RIFLE.WPN");
        std::fs::write(&base_file, "base").unwrap();
        let sources = with_folders(root.to_vec());
        let lookup = || resolve_with(&sources, &Overlay::default(), Path::new("data/kit/rifle.wpn"));
        for _ in 0..2 {
            assert_eq!(lookup().as_ref(), Some(&base_file));
        }
        let previous = DIRECTORY_SCANS.with(|n| n.get());
        assert_eq!(lookup().as_ref(), Some(&base_file));
        assert_eq!(DIRECTORY_SCANS.with(|n| n.get()), previous);
        std::fs::write(&mod_file, "mod").unwrap();
        assert_eq!(lookup().as_ref(), Some(&mod_file));
        std::fs::remove_file(&mod_file).unwrap();
        assert_eq!(lookup().as_ref(), Some(&base_file));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn data_paths_are_looked_for_in_each_source() {
        let source = |dir: &str, folders: &[&str]| Source { dir: PathBuf::from(dir), folders: folders.iter().map(|f| f.into()).collect() };
        let sources = [source("game/data", &["kit", "map"]), source("game/mods/A", &["KIT"]), source("game/mods/B", &["sound"])];
        assert_eq!(places_of(&sources, Path::new("data/kit/a.wpn")), [Path::new("game/data/kit/a.wpn"), Path::new("game/mods/A/KIT/a.wpn")]);
        assert_eq!(places_of(&sources, Path::new("Data/Kit")), [Path::new("game/data/kit"), Path::new("game/mods/A/KIT")]);
        assert_eq!(places_of(&sources, Path::new("data/map/rm01")), [Path::new("game/data/map/rm01")]);
        assert_eq!(places_of(&sources, Path::new("data/motion/a.dam")), Vec::<PathBuf>::new());
        assert_eq!(places_of(&sources, Path::new("debug/shot.png")), [Path::new("debug/shot.png")]);
    }

    // RR_WINE_PREFIX names the prefix whatever the install: the campaign read from a fake prefix
    // would not be the test's, so those tests stand down
    fn wine_prefix_from_env() -> bool {
        let set = std::env::var_os("RR_WINE_PREFIX").is_some();
        if set {
            eprintln!("skipped: RR_WINE_PREFIX is set");
        }
        set
    }

    // A new install holding these files (path, text)
    fn install(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    // The search roots, below the install, in lower case
    fn names(root: &Path, dirs: &[PathBuf]) -> Vec<String> {
        dirs.iter().map(|d| d.strip_prefix(root).unwrap().display().to_string().replace('\\', "/").to_lowercase()).collect()
    }

    // The text of the file a data/ path finds in these folders
    fn read_in(dirs: Vec<PathBuf>, path: &str) -> Option<String> {
        resolve_with(&with_folders(dirs), &Overlay::default(), Path::new(path)).map(|p| std::fs::read_to_string(p).unwrap())
    }

    // Black Ops's own layout: data/ holds stubs, the campaign mods the real files
    const BLACK_OPS_TREE: [(&str, &str); 9] = [
        ("data/kit/primary.itm", "data"), ("data/kit/ammo.txt", "data"),
        ("mods/Rainbow Six/KIT/primary.itm", "rainbow six"), ("mods/Rainbow Six/KIT/secondary.itm", "rainbow six"),
        ("mods/Take Down/kit/primary.itm", "take down"),
        ("mods/Black Ops/mission/BT02_ASL.asl", "black ops"),
        ("mods/Extra Beta Weapons/kit/primary.itm", "extra beta"),
        ("mods/Splinter Cell Combo/kit/primary.itm", "splinter cell"),
        ("mods/UI #3 Rogue Spear/bitmap/mm_bg.rsb", "ui 3"),
    ];

    // The Black Ops layout installed in a Wine prefix whose registry names this campaign: the
    // holder, the prefix, the install
    fn install_in_prefix(campaign: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = install(&[]);
        let prefix = dir.path().join("pfx");
        let root = prefix.join("drive_c/Games/Rainbow Six Black Ops");
        for (file, text) in BLACK_OPS_TREE {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let reg = format!("WINE REGISTRY Version 2\n\n[Software\\\\Wow6432Node\\\\Red Storm Entertainment\\\\Black Ops] 1\n\"CurrentCampaign\"=\"{campaign}\"\n");
        std::fs::write(prefix.join("system.reg"), reg).unwrap();
        (dir, root)
    }

    #[test]
    fn campaign_mod_beats_data() {
        if wine_prefix_from_env() {
            return;
        }
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        assert_eq!(names(root, &campaign_sources(root)), ["mods/rainbow six", "data"]);
        assert_eq!(read_in(campaign_sources(root), "data/kit/primary.itm").as_deref(), Some("rainbow six"));
        assert_eq!(read_in(campaign_sources(root), "data/kit/ammo.txt").as_deref(), Some("data"), "what the mod lacks comes from data/");
    }

    #[test]
    fn listed_mod_beats_campaign_mod() {
        if wine_prefix_from_env() {
            return;
        }
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        std::fs::write(root.join("ModsSettings.txt"), "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Extra Beta Weapons\"\n").unwrap();
        assert_eq!(names(root, &campaign_sources(root)), ["mods/extra beta weapons", "mods/rainbow six", "data"]);
        assert_eq!(read_in(campaign_sources(root), "data/kit/primary.itm").as_deref(), Some("extra beta"));
        assert_eq!(read_in(campaign_sources(root), "data/kit/secondary.itm").as_deref(), Some("rainbow six"));
        assert_eq!(read_in(sources_of(root), "data/kit/primary.itm").as_deref(), Some("extra beta"), "in the menus' set too");
    }

    #[test]
    fn unlisted_mod_is_not_searched() {
        if wine_prefix_from_env() {
            return;
        }
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        std::fs::write(root.join("ModsSettings.txt"), "// list\n\"\\mods\\Gone\"\n").unwrap();
        assert_eq!(names(root, &sources_of(root)), ["mods/black ops", "mods/take down", "mods/rainbow six", "data"]);
        assert_eq!(names(root, &campaign_sources(root)), ["mods/rainbow six", "data"]);
        assert_eq!(read_in(sources_of(root), "data/bitmap/mm_bg.rsb"), None, "only an unlisted UI mod has it");
        assert_eq!(read_in(campaign_sources(root), "data/bitmap/mm_bg.rsb"), None);
    }

    #[test]
    fn take_down_campaign_switches_kit() {
        if wine_prefix_from_env() {
            return;
        }
        let (_dir, root) = install_in_prefix("Take Down");
        assert_eq!(current_campaign(&root), "Take Down");
        assert_eq!(names(&root, &campaign_sources(&root)), ["mods/take down", "mods/rainbow six", "data"]);
        assert_eq!(read_in(campaign_sources(&root), "data/kit/primary.itm").as_deref(), Some("take down"));
        assert_eq!(read_in(campaign_sources(&root), "data/kit/secondary.itm").as_deref(), Some("rainbow six"), "Take Down is laid over Rainbow Six");
    }

    #[test]
    fn no_mods_folder_reads_data() {
        if wine_prefix_from_env() {
            return;
        }
        let dir = install(&[("data/kit/primary.itm", "data")]);
        let root = dir.path();
        assert_eq!(names(root, &sources_of(root)), ["data"]);
        assert_eq!(names(root, &campaign_sources(root)), ["data"]);
        assert_eq!(read_in(sources_of(root), "data/kit/primary.itm").as_deref(), Some("data"));
    }

    #[test]
    fn campaign_set_uses_current_campaign() {
        if wine_prefix_from_env() {
            return;
        }
        let dir = install(&BLACK_OPS_TREE);
        assert_eq!(current_campaign(dir.path()), "Rainbow Six", "no registry: the original's first campaign");
        assert_eq!(campaign_sources(dir.path()), search_order(dir.path(), Play::Campaign("Rainbow Six")));
        let (_held, root) = install_in_prefix("Black Ops");
        assert_eq!(current_campaign(&root), "Black Ops");
        assert_eq!(names(&root, &campaign_sources(&root)), ["mods/black ops", "data"]);
        assert_eq!(names(&root, &sources_of(&root)), ["mods/black ops", "mods/take down", "mods/rainbow six", "data"], "the menus' set ignores the campaign");
    }

    #[test]
    fn menus_set_reaches_black_ops_missions() {
        if wine_prefix_from_env() {
            return;
        }
        // A level launched from the command line on an install (--game-dir) reads the menus' set
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        assert_eq!(read_in(sources_of(root), "data/mission/bt02_asl.ASL").as_deref(), Some("black ops"));
        assert_eq!(read_in(campaign_sources(root), "data/mission/bt02_asl.asl"), None, "the Rainbow Six campaign turns Black Ops off");
    }

    #[test]
    fn menus_set_take_down_kit_wins_without_weapon_mod() {
        // As the original searches outside a campaign: Take Down is on above Rainbow Six, so with no
        // listed mod shipping one, Take Down's kit list is the one read
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        assert_eq!(read_in(sources_of(root), "data/kit/primary.itm").as_deref(), Some("take down"));
        assert_eq!(read_in(sources_of(root), "data/kit/secondary.itm").as_deref(), Some("rainbow six"));
    }

    #[test]
    fn each_campaign_has_the_originals_layers() {
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        std::fs::create_dir_all(root.join("mods/Clancy Novel")).unwrap();
        let order = |play: Play| names(root, &search_order(root, play));
        assert_eq!(order(Play::Campaign("Training")), ["data"]);
        assert_eq!(order(Play::Campaign("rainbow six")), ["mods/rainbow six", "data"], "names match in any case");
        assert_eq!(order(Play::Campaign("Take Down")), ["mods/take down", "mods/rainbow six", "data"]);
        assert_eq!(order(Play::Campaign("Clancy Novel")), ["mods/clancy novel", "data"]);
        assert_eq!(order(Play::Campaign("Black Ops")), ["mods/black ops", "data"]);
        assert_eq!(order(Play::Campaign("Someone's Campaign")), ["mods/black ops", "mods/clancy novel", "mods/take down", "mods/rainbow six", "data"]);
        // The menus, custom missions, training and multiplayer: every campaign mod the menus turn on
        assert_eq!(order(Play::Menus), ["mods/black ops", "mods/take down", "mods/rainbow six", "data"]);
    }

    #[test]
    fn a_packs_campaign_list_is_its_own_whatever_listed_mod_is_on() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |rel: &str, text: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let list = |m: &str| format!("// h\n1\t// total\n1\t// campaign\n\"{m}.mis\"\n\"{m}.brf\"\n\"{m}.int\"\n\"{m}.spl\"\n\"a\"\t\"b\"\t\"c\"\t\"d\"\t\"e\"\n");
        write("mods/Rainbow Six/mission/mission.lst", &list("CL01"));
        write("mods/Alpha/mission/mission.lst", &list("AL01"));
        write("ModsSettings.txt", "\"\\mods\\Alpha\"\n");
        let own = |pack: &str| campaign_list(root, pack).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!(own("Rainbow Six"), Some(list("CL01")), "Alpha's list is searched first, but Rainbow Six's campaign is its own list");
        assert_eq!(own("Alpha"), Some(list("AL01")));
        assert_eq!(own("Nowhere"), None);
    }

    #[test]
    fn listed_mods_are_searched_by_name_not_by_line_order() {
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        // The game keeps the listed mods in the order it lists the mods folder, whatever the file's
        // order, and the last wins. Not settled: that folder order is assumed to be upper-case name
        // order (as Windows lists folders); it is not confirmed here.
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Splinter Cell Combo\"\n\"\\mods\\extra beta weapons\"\n\"\\mods\\Rainbow Six\"\n").unwrap();
        assert_eq!(names(root, &sources_of(root)), ["mods/splinter cell combo", "mods/extra beta weapons", "mods/black ops", "mods/take down", "mods/rainbow six", "data"]);
        assert_eq!(read_in(sources_of(root), "data/kit/primary.itm").as_deref(), Some("splinter cell"));
    }

    #[test]
    fn our_order_line_gives_the_order_and_a_file_without_it_the_originals() {
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        let mods = |root: &Path| listed_mods(root).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        std::fs::write(root.join("ModsSettings.txt"), "// list\n\"\\mods\\Splinter Cell Combo\"\n\"\\mods\\Extra Beta Weapons\"\n").unwrap();
        assert_eq!(mods(root), ["Extra Beta Weapons", "Splinter Cell Combo"], "the original's order: by name");
        // The order line names the path order, the one searched last first
        std::fs::write(root.join("ModsSettings.txt"), "// list\n// rr-order \"Splinter Cell Combo\" \"extra beta weapons\"\n\"\\mods\\Extra Beta Weapons\"\n\"\\mods\\Splinter Cell Combo\"\n").unwrap();
        assert_eq!(mods(root), ["Splinter Cell Combo", "Extra Beta Weapons"]);
        assert_eq!(read_in(sources_of(root), "data/kit/primary.itm").as_deref(), Some("extra beta"), "the last of the path order is searched first");
        // A mod the line leaves out follows the others
        std::fs::write(root.join("ModsSettings.txt"), "// rr-order \"Splinter Cell Combo\"\n\"\\mods\\Extra Beta Weapons\"\n\"\\mods\\Splinter Cell Combo\"\n").unwrap();
        assert_eq!(mods(root), ["Splinter Cell Combo", "Extra Beta Weapons"]);
    }

    #[test]
    fn the_mods_page_offers_every_mod_folder_but_the_four_campaign_mods() {
        let dir = install(&BLACK_OPS_TREE);
        std::fs::create_dir_all(dir.path().join("mods/.hidden")).unwrap();
        std::fs::write(dir.path().join("mods/a file"), "x").unwrap();
        assert_eq!(mods_available(dir.path()), ["Extra Beta Weapons", "Splinter Cell Combo", "UI #3 Rogue Spear"]);
    }

    #[test]
    fn the_game_list_is_the_active_folders_with_a_mission_list() {
        let (a, b, c, d) = (lst("a"), lst("b"), lst("c"), lst("d"));
        let dir = install(&[
            ("data/mission/readme.txt", "x"), ("mods/Rainbow Six/mission/mission.lst", &a), ("mods/Take Down/Mission/MISSION.LST", &b),
            ("mods/Black Ops/mission/bt02.mis", "x"), ("mods/MP Tango Characters/mission/mission.lst", &c), ("mods/Other/mission/mission.lst", &d),
        ]);
        let root = dir.path();
        assert_eq!(campaign_names(root), ["Rainbow Six", "Take Down"], "an unlisted mod is not active: no pack");
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\MP Tango Characters\"\n").unwrap();
        assert_eq!(campaign_names(root), ["Rainbow Six", "Take Down", "MP Tango Characters"], "a listed mod with a list is a pack, by name");
    }

    // A mission list whose campaign holds one mission, told apart from others by `tag`
    fn lst(tag: &str) -> String {
        format!("1\n1\n\"{tag}.mis\"\n\"{tag}.brf\"\n")
    }

    #[test]
    fn a_data_list_equal_to_take_downs_is_one_campaign() {
        let (td, rs) = (lst("td"), lst("rs"));
        // A retail install: its own list first, a campaign mod holding the same bytes is not a second campaign
        let retail = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", &td),
            ("mods/Take Down/mission/mission.lst", &td)]);
        assert_eq!(campaign_names(retail.path()), ["Rogue Spear"], "the earlier list stays");
        // Black Ops: its data list is Take Down's (not shown), a listed mod holding Rainbow Six's list is not a third
        let bo = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", &td),
            ("mods/Black Ops/ModsContents.txt", ""), ("mods/Rainbow Six/mission/mission.lst", &rs),
            ("mods/Take Down/mission/mission.lst", &td), ("mods/Copy/mission/mission.lst", &rs)]);
        std::fs::write(bo.path().join("ModsSettings.txt"), "\"\\mods\\Copy\"\n").unwrap();
        assert_eq!(campaign_names(bo.path()), ["Rainbow Six", "Take Down"]);
    }

    #[test]
    fn a_mod_with_no_campaign_missions_is_not_a_campaign() {
        let (rs, td) = (lst("rs"), lst("td"));
        let none = "3\n0\n\"mp01.mis\"\n\"mp01.brf\"\n";
        let dir = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("mods/Black Ops/ModsContents.txt", ""),
            ("mods/Rainbow Six/mission/mission.lst", &rs), ("mods/Take Down/mission/mission.lst", &td),
            ("mods/MP Tango Characters/mission/mission.lst", none), ("mods/Empty/mission/mission.lst", "")]);
        std::fs::write(dir.path().join("ModsSettings.txt"), "\"\\mods\\MP Tango Characters\"\n\"\\mods\\Empty\"\n").unwrap();
        assert_eq!(campaign_names(dir.path()), ["Rainbow Six", "Take Down"]);
    }

    // The Black Ops install on this machine (RR_BO_INSTALL, else ~/rr-bo-install): as it is, and with
    // every one of its mods listed, it has the two campaigns Rainbow Six and Take Down
    #[test]
    fn black_ops_has_two_campaigns() {
        let Some(root) = std::env::var_os("RR_BO_INSTALL").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("rr-bo-install"))).filter(|r| r.join("mods").is_dir()) else {
            eprintln!("SKIPPED: no install with mods/ (RR_BO_INSTALL)");
            return;
        };
        assert_eq!(campaign_names(&root), ["Rainbow Six", "Take Down"], "{}", root.display());
        // Its lists copied to a tree where every mod is on, the data list from this build's data too
        let copy = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("mods/Black Ops/ModsContents.txt", "")]);
        let mut listed = String::new();
        for pack in std::fs::read_dir(root.join("mods")).unwrap().flatten() {
            let name = pack.file_name().to_string_lossy().into_owned();
            if let Some(list) = resolve_here(&pack.path().join("mission").join("mission.lst")).filter(|p| p.is_file()) {
                let to = copy.path().join("mods").join(&name).join("mission");
                std::fs::create_dir_all(&to).unwrap();
                std::fs::copy(list, to.join("mission.lst")).unwrap();
            }
            if !CAMPAIGN_MODS.iter().any(|c| same_name(c, &name)) {
                listed.push_str(&format!("\"\\mods\\{name}\"\n"));
            }
        }
        if let Some(list) = resolve_here(Path::new("data/mission/mission.lst")).filter(|p| p.is_file()) {
            std::fs::create_dir_all(copy.path().join("data/mission")).unwrap();
            std::fs::copy(list, copy.path().join("data/mission/mission.lst")).unwrap();
        }
        std::fs::write(copy.path().join("ModsSettings.txt"), listed).unwrap();
        assert_eq!(campaign_names(copy.path()), ["Rainbow Six", "Take Down"], "every mod on");
    }

    #[test]
    fn any_number_of_campaign_mods_each_play_their_own_list() {
        let (rs, td, alpha, bravo, charlie) = (lst("rs"), lst("td"), lst("alpha"), lst("bravo"), lst("charlie"));
        let dir = install(&[
            ("data/mission/readme.txt", "x"), ("mods/Rainbow Six/mission/mission.lst", &rs), ("mods/Take Down/mission/mission.lst", &td),
            ("mods/Alpha/mission/mission.lst", &alpha), ("mods/Bravo/mission/mission.lst", &bravo), ("mods/Charlie/mission/mission.lst", &charlie),
        ]);
        let root = dir.path();
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Alpha\"\n\"\\mods\\Bravo\"\n\"\\mods\\Charlie\"\n").unwrap();
        assert_eq!(campaign_names(root), ["Rainbow Six", "Take Down", "Alpha", "Bravo", "Charlie"], "no two-campaign cap");
        for (name, list) in [("Alpha", "alpha"), ("Bravo", "bravo"), ("Charlie", "charlie")] {
            let sources = with_folders(search_order(root, Play::Campaign(name)));
            let found = sources.iter().find_map(|s| resolve_here(&s.dir.join("mission").join("mission.lst")).filter(|p| p.is_file()));
            assert_eq!(std::fs::read_to_string(found.unwrap()).unwrap(), lst(list), "the campaign {name} reads its own mission list");
        }
    }

    #[test]
    fn a_listing_merges_the_sources_and_the_first_name_wins() {
        let dir = install(&[("data/kit/a.wpn", "game"), ("Mods/Take Down/kit/a.wpn", "take down"), ("Mods/Rainbow Six/KIT/B.wpn", "rainbow six"),
            ("Mods/Rainbow Six/KIT/c.wpn", "rainbow six"), ("data/kit/b.wpn", "game")]);
        let sources = with_folders(sources_of(dir.path()));
        let kits: Vec<String> = list_in(&sources.iter().collect::<Vec<_>>(), Path::new("data/kit"), true).iter()
            .map(|p| format!("{}={}", p.file_name().unwrap().to_string_lossy(), std::fs::read_to_string(p).unwrap())).collect();
        assert_eq!(kits, ["a.wpn=take down", "B.wpn=rainbow six", "c.wpn=rainbow six"]);
        assert!(list_in(&sources.iter().collect::<Vec<_>>(), Path::new("data/nothing"), true).is_empty());
        let every: Vec<String> = list_in(&sources.iter().collect::<Vec<_>>(), Path::new("data/kit"), false).iter()
            .map(|p| format!("{}={}", p.file_name().unwrap().to_string_lossy(), std::fs::read_to_string(p).unwrap())).collect();
        assert_eq!(every, ["a.wpn=take down", "B.wpn=rainbow six", "c.wpn=rainbow six", "a.wpn=game", "b.wpn=game"]);
    }

    #[test]
    fn a_registry_value_is_read_from_reg_output() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Red Storm Entertainment\\Rogue Spear\r\n    InstallationPath    REG_SZ    C:\\Program Files (x86)\\Red Storm Entertainment\\Rogue Spear\r\n\r\n";
        assert_eq!(registry_value(text, "InstallationPath"), Some(PathBuf::from(r"C:\Program Files (x86)\Red Storm Entertainment\Rogue Spear")));
        assert_eq!(registry_value(text, "InstallLocation"), None);
        assert_eq!(registry_value("ERROR: The system was unable to find the specified registry key or value.", "InstallLocation"), None);
    }

    #[test]
    fn programs_are_found_by_their_name_in_the_uninstall_list() {
        let text = "\r\nHKEY_LOCAL_MACHINE\\Uninstall\\{GAME}_is1\r\n    InstallLocation    REG_SZ    D:\\Games\\R6BO\\\r\n\
            \x20   DisplayName    REG_SZ    Rainbow Six: Black Ops version 2.0\r\n\r\n\
            HKEY_LOCAL_MACHINE\\Uninstall\\Other\r\n    Comments    REG_SZ    Not Black Ops, only its notes\r\n\r\n\
            End of search: 3 match(es) found.\r\n";
        assert_eq!(keys_named(text, "Black Ops"), ["HKEY_LOCAL_MACHINE\\Uninstall\\{GAME}_is1"]);
        assert!(keys_named("\r\nEnd of search: 0 match(es) found.\r\n", "Black Ops").is_empty());
    }

    #[test]
    fn rogue_spear_is_looked_for_before_black_ops() {
        let places = game_folders(vec![PathBuf::from("A"), PathBuf::from("B")]);
        let names: Vec<String> = places.iter().map(|p| p.display().to_string().replace('\\', "/")).collect();
        assert_eq!(names, ["A/Red Storm Entertainment/Rogue Spear", "B/Red Storm Entertainment/Rogue Spear",
            "A/Red Storm Entertainment/Rainbow Six Black Ops", "B/Red Storm Entertainment/Rainbow Six Black Ops"]);
    }

    #[test]
    fn a_retail_installs_own_campaign_shows_under_the_games_title() {
        let x = lst("x");
        let retail = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", &x)]);
        assert_eq!(campaign_names(retail.path()), ["Rogue Spear"]);
        let no_list = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/a.mis", "x")]);
        assert!(campaign_names(no_list.path()).is_empty(), "no mission list: no entry");
        let bo = install(&[
            ("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", &x),
            ("mods/Black Ops/ModsContents.txt", ""), ("mods/Rainbow Six/mission/mission.lst", &x),
        ]);
        assert_eq!(campaign_names(bo.path()), ["Rainbow Six"], "Black Ops shows its campaign mods only");
    }

    #[test]
    fn a_retail_expansions_own_install_shows_under_its_own_title() {
        let (x, uo) = (lst("x"), lst("uo"));
        for (exe, title) in [("UrbanOperations.exe", "Urban Operations"), ("CovertOperations.exe", "Covert Operations"), ("BlackThorn.exe", "Black Thorn")] {
            let dir = install(&[(exe, ""), ("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", &x)]);
            assert_eq!(campaign_names(dir.path()), [title], "{exe}: not folded into Rogue Spear");
        }
        let base = install(&[("RogueSpear.exe", ""), ("UrbanOperations.exe", ""), ("data/map/a.rsb", ""), ("data/texture/a.rsb", ""),
            ("data/mission/mission.lst", &x), ("mods/Urban Operations/mission/mission.lst", &uo)]);
        std::fs::write(base.path().join("ModsSettings.txt"), "\"\\mods\\Urban Operations\"\n").unwrap();
        assert_eq!(campaign_names(base.path()), ["Rogue Spear", "Urban Operations"], "the base campaign first, then the expansion");
    }

    #[test]
    fn an_active_mods_own_mission_list_wins_over_the_base_one() {
        let dir = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", ""), ("data/mission/mission.lst", "base"),
            ("mods/Alpha/mission/mission.lst", "alpha"), ("mods/Beta/mission/mission.lst", "beta")]);
        let root = dir.path();
        let list = |play| {
            let sources = with_folders(search_order(root, play));
            sources.iter().find_map(|s| resolve_here(&s.dir.join("mission").join("mission.lst")).filter(|p| p.is_file()))
                .map(|p| std::fs::read_to_string(p).unwrap())
        };
        assert_eq!(list(Play::Menus).as_deref(), Some("base"), "no mod on: the base list");
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Alpha\"\n").unwrap();
        assert_eq!(list(Play::Menus).as_deref(), Some("alpha"), "an active mod's list wins over the base's");
        assert_eq!(list(Play::Campaign("Alpha")).as_deref(), Some("alpha"));
        assert_eq!(list(Play::Campaign("Beta")).as_deref(), Some("alpha"), "Beta is not active: still the active mod's");
    }

    #[test]
    fn our_own_order_beats_the_games_file_which_is_only_the_starting_order() {
        let dir = install(&BLACK_OPS_TREE);
        let root = dir.path();
        let names = |text: Option<&str>| active_mods_from(root, text, false).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Splinter Cell Combo\"\n\"\\mods\\Extra Beta Weapons\"\n").unwrap();
        assert_eq!(names(None), ["Extra Beta Weapons", "Splinter Cell Combo"], "ours has none: the game's file gives the start");
        let ours = crate::datapath::mods_settings_text(&["Splinter Cell Combo".to_string()]);
        assert_eq!(names(Some(&ours)), ["Splinter Cell Combo"], "ours is the list, whatever the game's file says");
        assert_eq!(names(Some(&crate::datapath::mods_settings_text(&[]))), Vec::<String>::new(), "ours switched every mod off");
    }

    #[test]
    fn a_data_folder_that_is_no_game_does_not_take_the_start_over() {
        let saved = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", "")]);
        let tool_made = install(&[("data/menus.toml", "x")]);
        assert_eq!(find_install_from(tool_made.path(), None, Some(saved.path())), Ok(Some(saved.path().to_path_buf())));
        let real = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", "")]);
        assert_eq!(find_install_from(real.path(), None, Some(saved.path())), Ok(None), "a real data folder here is read in place");
    }

    #[test]
    fn the_launchers_saved_install_wins_over_the_folder_it_starts_in() {
        let saved = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", "")]);
        let here = install(&[("data/map/a.rsb", ""), ("data/texture/a.rsb", "")]);
        assert_eq!(launcher_root(here.path(), None, Some(saved.path())), Ok(saved.path().to_path_buf()), "the folder chosen in LIBRARY");
        // A saved folder that is no install any more: the start folder's
        let gone = here.path().join("gone");
        assert_eq!(launcher_root(here.path(), None, Some(&gone)), Ok(here.path().to_path_buf()));
        // --game-dir still wins, and is refused with the reason when it is no install
        assert_eq!(launcher_root(here.path(), Some(here.path()), Some(saved.path())), Ok(here.path().to_path_buf()));
        assert!(launcher_root(here.path(), Some(&gone), Some(saved.path())).is_err());
        // Nothing saved and no install here: the folder it starts in, as before
        let empty = install(&[("readme.txt", "")]);
        assert_eq!(launcher_root(empty.path(), None, None).map(|p| p.as_path() == empty.path() || is_install(&p)), Ok(true));
    }

    #[test]
    fn a_later_engine_folder_is_no_install_for_rr() {
        let gr = install(&[
            ("Data/Shell/IKE.RES", ""), ("Data/Textures/a.rsb", ""), ("Mods/Origmiss/ModsCont.txt", ""), ("Mods/Origmiss/CommandMaps/m.rsb", ""),
        ]);
        assert!(!is_install(gr.path()));
        let error = find_install(Some(gr.path()), None).unwrap_err();
        assert!(error.contains("Ghost Recon") && error.contains("cannot play"), "{error}");
    }

    #[test]
    fn an_install_has_maps_and_textures() {
        let dir = std::env::temp_dir().join(format!("rogue-reborn-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Data/Map")).unwrap();
        assert!(!is_install(&dir));
        std::fs::create_dir_all(dir.join("Data/TEXTURE")).unwrap();
        assert!(is_install(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_exact_match_wins_then_the_first_sorted() {
        let Some(dir) = case_sensitive_dir("pick") else { return };
        for name in ["a.txt", "A.txt", "B.txt", "b.TXT"] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        assert_eq!(resolve(&dir.join("a.txt")), Some(dir.join("a.txt")));
        assert_eq!(resolve(&dir.join("A.txt")), Some(dir.join("A.txt")));
        assert_eq!(resolve(&dir.join("b.txt")), Some(dir.join("B.txt")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // The overlay a language and a reticle set make, set the way the settings would
    fn chosen(root: &Path, language: usize, set: Option<&str>) -> Overlay {
        Overlay { language, reticles: set.and_then(|name| reticle_source(root, name)), ours: false }
    }

    fn read_over(root: &Path, over: &Overlay, path: &str) -> Option<String> {
        let sources = with_folders(sources_of(root));
        resolve_with(&sources, over, Path::new(path)).map(|p| std::fs::read_to_string(p).unwrap())
    }

    const FONTS: [(&str, &str); 3] = [("data/font/fonts.fdf", "plain"), ("data/font/fontsFR.fdf", "french"), ("data/font/fontsIT.fdf", "italian")];

    #[test]
    fn language_picks_fonts_fdf() {
        let dir = install(&FONTS);
        let root = dir.path();
        // English is the plain file; French and Italian are their own, however the request is cased
        assert_eq!(read_over(root, &chosen(root, 0, None), "data/font/fonts.fdf").as_deref(), Some("plain"));
        assert_eq!(read_over(root, &chosen(root, 1, None), "data/font/fonts.fdf").as_deref(), Some("french"));
        assert_eq!(read_over(root, &chosen(root, 4, None), "data/FONT/Fonts.FDF").as_deref(), Some("italian"));
        // The other files in the folder are not touched
        assert_eq!(read_over(root, &chosen(root, 1, None), "data/font/fontsIT.fdf").as_deref(), Some("italian"));
        // An absolute request (the menus find the folder first) is the language's too
        let absolute = root.join("data/font/fonts.fdf");
        let sources = with_folders(sources_of(root));
        let found = resolve_with(&sources, &chosen(root, 1, None), &absolute).unwrap();
        assert_eq!(std::fs::read_to_string(found).unwrap(), "french");
    }

    #[test]
    fn missing_language_file_uses_english() {
        let dir = install(&FONTS);
        let root = dir.path();
        // There is no fontsDE.fdf, nor fontsES.fdf, and an index past the list is English
        assert_eq!(read_over(root, &chosen(root, 2, None), "data/font/fonts.fdf").as_deref(), Some("plain"));
        assert_eq!(read_over(root, &chosen(root, 3, None), "data/font/fonts.fdf").as_deref(), Some("plain"));
        assert_eq!(read_over(root, &chosen(root, 9, None), "data/font/fonts.fdf").as_deref(), Some("plain"));
        // A mod's own fonts.fdf still beats data's, in any language: the original's copy changes only data's file
        std::fs::create_dir_all(root.join("mods/Fonty/font")).unwrap();
        std::fs::write(root.join("mods/Fonty/font/fonts.fdf"), "mod").unwrap();
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Fonty\"\n").unwrap();
        assert_eq!(read_over(root, &chosen(root, 2, None), "data/font/fonts.fdf").as_deref(), Some("mod"));
        assert_eq!(read_over(root, &chosen(root, 1, None), "data/font/fonts.fdf").as_deref(), Some("mod"));
    }

    #[test]
    fn reticle_set_overrides_reticules_txt() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("data/texture/reticuleCenter.rsb", "game"), ("data/texture/other.rsb", "game"),
            ("rets/Dot - Red/data/kit/reticules.txt", "dot"), ("rets/Dot - Red/data/texture/reticuleCenter.rsb", "dot"),
            ("rets/Rogue Spear - Original/data/kit/reticules.txt", "rs"), ("rets/notaset/readme.txt", "no data folder"),
            ("mods/Gun Pack/kit/reticules.txt", "mod")]);
        let root = dir.path();
        assert_eq!(reticle_sets(root), ["Dot - Red", "Rogue Spear - Original"]);
        // A set of the user's own whose name starts with a dot is listed like any other, whatever it is called
        for name in [".Night", ".Night.lock", ".Night.old-12-1", ".Kenney.part-1-0"] {
            std::fs::create_dir_all(root.join("rets").join(name).join("data")).unwrap();
            assert_eq!(reticle_sets(root), [name, "Dot - Red", "Rogue Spear - Original"]);
            std::fs::remove_dir_all(root.join("rets").join(name)).unwrap();
        }
        // The launcher's work folder is no set
        std::fs::create_dir_all(root.join("rets/.launcher-work/data")).unwrap();
        assert_eq!(reticle_sets(root), ["Dot - Red", "Rogue Spear - Original"]);
        std::fs::remove_dir_all(root.join("rets/.launcher-work")).unwrap();
        // No set: the game's own files
        assert_eq!(read_over(root, &chosen(root, 0, None), "data/kit/reticules.txt").as_deref(), Some("game"));
        // A set's files replace data's, the rest of data stays, and another set is another file
        let dot = chosen(root, 0, Some("Dot - Red"));
        assert_eq!(read_over(root, &dot, "data/kit/reticules.txt").as_deref(), Some("dot"));
        assert_eq!(read_over(root, &dot, "DATA/Texture/reticuleCenter.RSB").as_deref(), Some("dot"));
        assert_eq!(read_over(root, &dot, "data/texture/other.rsb").as_deref(), Some("game"));
        assert_eq!(read_over(root, &chosen(root, 0, Some("Rogue Spear - Original")), "data/kit/reticules.txt").as_deref(), Some("rs"));
        // A set the install does not have changes nothing
        assert_eq!(read_over(root, &chosen(root, 0, Some("No Such Set")), "data/kit/reticules.txt").as_deref(), Some("game"));
        // A listed mod still beats the set, which changes only the data folder's files
        std::fs::write(root.join("ModsSettings.txt"), "\"\\mods\\Gun Pack\"\n").unwrap();
        assert_eq!(read_over(root, &dot, "data/kit/reticules.txt").as_deref(), Some("mod"));
        assert_eq!(read_over(root, &dot, "data/texture/reticuleCenter.rsb").as_deref(), Some("dot"));
        // A listing has the set's files too
        let sources = with_folders(sources_of(root));
        let listed = list_in(&layers(&sources, &dot), Path::new("data/texture"), true);
        let texts: Vec<String> = listed.iter().map(|p| format!("{}={}", p.file_name().unwrap().to_string_lossy(), std::fs::read_to_string(p).unwrap())).collect();
        assert_eq!(texts, ["other.rsb=game", "reticuleCenter.rsb=dot"]);
    }

    #[test]
    fn a_reticle_set_in_our_data_folder_is_offered_and_read_without_touching_the_install() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("rets/Dot - Red/data/kit/reticules.txt", "dot")]);
        let ours = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ours.path().join("rets/Kenney/data/kit")).unwrap();
        std::fs::write(ours.path().join("rets/Kenney/data/kit/reticules.txt"), "kenney").unwrap();
        let root = dir.path();
        assert_eq!(reticle_sets_with(root, Some(ours.path())), ["Dot - Red", "Kenney"]);
        assert_eq!(reticle_sets(root), ["Dot - Red"], "the install's own sets only");
        let kenney = reticle_source_with(root, Some(ours.path()), "Kenney").unwrap();
        assert_eq!(std::fs::read_to_string(kenney.dir.join("kit/reticules.txt")).unwrap(), "kenney");
        assert!(reticle_source_with(root, Some(ours.path()), "Dot - Red").is_some());
        assert!(reticle_source_with(root, None, "Kenney").is_none());
    }

    // An install with a set called Kenney, and a mod with a list of its own, hid the crosshair the launcher made
    #[test]
    fn no_set_and_no_mod_of_the_install_hides_a_set_the_launcher_made() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("data/texture/a.rsb", "game"), ("rets/Kenney/data/kit/reticules.txt", "theirs"),
            ("rets/Kenney (launcher)/data/kit/reticules.txt", "theirs too"), ("mods/Gun Pack/kit/reticules.txt", "mod")]);
        std::fs::write(dir.path().join("ModsSettings.txt"), "\"\\mods\\Gun Pack\"\n").unwrap();
        let (root, data) = (dir.path(), tempfile::tempdir().unwrap());
        let ours = our_sets_for(data.path(), root).join("rets/Kenney/data/kit");
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::write(ours.join("reticules.txt"), "ours").unwrap();
        // An older launcher's set, in the folder all installs shared
        std::fs::create_dir_all(data.path().join("rets/Custom/data/kit")).unwrap();
        std::fs::write(data.path().join("rets/Custom/data/kit/reticules.txt"), "old custom").unwrap();
        assert_eq!(reticle_sets_with(root, Some(data.path())), ["Kenney", "Custom", "Kenney (launcher)"]);
        let read = |name: &str| {
            let over = reticle_overlay(root, Some(data.path()), Some(name));
            let by_path = read_over(root, &over, "data/kit/reticules.txt");
            let by_dirs = resolve_dirs(&sources_of(root), &over, Path::new("kit/reticules.txt")).map(|p| std::fs::read_to_string(p).unwrap());
            assert_eq!(by_path, by_dirs, "{name}");
            by_path.unwrap()
        };
        assert_eq!(read(&our_set_name("Kenney")), "ours");
        assert_eq!((read("Kenney"), read("Custom")), ("mod".to_string(), "mod".to_string()), "the others stay under the mods");
        std::fs::remove_file(root.join("ModsSettings.txt")).unwrap();
        assert_eq!((read(&our_set_name("Kenney")), read("Kenney"), read("Custom")), ("ours".to_string(), "theirs".to_string(), "old custom".to_string()), "an old saved name still reads");
        // Another install has none of it
        let other = install(&[("data/kit/reticules.txt", "other")]);
        assert_eq!(reticle_sets_with(other.path(), Some(data.path())), ["Custom"]);
    }

    #[test]
    fn only_a_set_the_launcher_made_has_extras() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("data/kit/reticules-rr.txt", "stray"), ("rets/Dot/data/kit/reticules-rr.txt", "theirs")]);
        let (root, data) = (dir.path(), tempfile::tempdir().unwrap());
        let ours = our_sets_for(data.path(), root).join("rets/Kenney/data/kit");
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::write(ours.join("reticules-rr.txt"), "ours").unwrap();
        let read = |name: Option<&str>| extras_of(&reticle_overlay(root, Some(data.path()), name)).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!(read(Some(&our_set_name("Kenney"))).as_deref(), Some("ours"));
        assert_eq!((read(Some("Dot")), read(None)), (None, None));
    }

    #[test]
    fn a_reticle_set_is_kept_by_its_name_when_another_folder_is_added_ahead() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("rets/Dot - Red/data/kit/reticules.txt", "dot"), ("rets/Zed/data/kit/reticules.txt", "zed")]);
        let root = dir.path();
        assert_eq!(reticle_sets(root), ["Dot - Red", "Zed"]);
        assert_eq!(read_over(root, &chosen(root, 0, Some("Dot - Red")), "data/kit/reticules.txt").as_deref(), Some("dot"));
        // A set that sorts first joins: the same name is still the same set
        std::fs::create_dir_all(root.join("rets/Aaa/data/kit")).unwrap();
        std::fs::write(root.join("rets/Aaa/data/kit/reticules.txt"), "aaa").unwrap();
        assert_eq!(reticle_sets(root), ["Aaa", "Dot - Red", "Zed"]);
        assert_eq!(read_over(root, &chosen(root, 0, Some("Dot - Red")), "data/kit/reticules.txt").as_deref(), Some("dot"));
        assert_eq!(read_over(root, &chosen(root, 0, Some("Zed")), "data/kit/reticules.txt").as_deref(), Some("zed"));
    }

    #[test]
    fn a_derived_value_is_made_again_when_the_view_changes_and_the_old_one_stays_alive() {
        static KEPT: ByChanges<String> = ByChanges::new();
        let first = KEPT.get_at(7, || "first".to_string());
        assert!(Arc::ptr_eq(&first, &KEPT.get_at(7, || unreachable!("the same view reads nothing again"))));
        let second = KEPT.get_at(8, || "second".to_string());
        assert_eq!((first.as_str(), second.as_str()), ("first", "second"), "a holder of the old value keeps it");
        assert_eq!(Arc::strong_count(&first), 1, "nothing else holds it: it goes with the holder, not the run");
    }

    #[test]
    fn two_installs_and_their_mods_give_each_its_own_data_in_one_process() {
        let make = |mod_text: &str| {
            let dir = install(&[("data/kit/a.txt", "game"), ("mods/M/kit/a.txt", mod_text)]);
            std::fs::write(dir.path().join(crate::datapath::MODS_SETTINGS), "\"\\mods\\M\"\n").unwrap();
            dir
        };
        let (one, two) = (make("one"), make("two"));
        let read = |dir: &tempfile::TempDir| {
            let view = make_view(dir.path().to_path_buf(), false, Play::Menus);
            assert_eq!(view.mods, ["M"]);
            let found = resolve_from(&view.roots, Path::new("data/kit/a.txt")).unwrap();
            std::fs::read_to_string(found).unwrap()
        };
        assert_eq!((read(&one).as_str(), read(&two).as_str()), ("one", "two"));
        std::fs::write(two.path().join(crate::datapath::MODS_SETTINGS), "// none\n").unwrap();
        assert_eq!(read_after_change(&two), "game", "a mod switched off is no longer read");
        fn read_after_change(dir: &tempfile::TempDir) -> String {
            let view = make_view(dir.path().to_path_buf(), false, Play::Menus);
            std::fs::read_to_string(resolve_from(&view.roots, Path::new("data/kit/a.txt")).unwrap()).unwrap()
        }
    }

    #[test]
    fn a_name_with_a_non_ascii_capital_lists_and_resolves_under_one_folding_rule() {
        let Some(dir) = case_sensitive_dir("fold") else { return };
        std::fs::create_dir_all(dir.join("data/Texte")).unwrap();
        std::fs::write(dir.join("data/Texte/\u{c9}CLAIR.TXT"), "x").unwrap();
        let listed = list_from(&[dir.join("data")], "data/texte");
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(resolve(&dir.join("data/texte/\u{e9}clair.txt")), Some(dir.join("data/Texte/\u{c9}CLAIR.TXT")));
        assert_eq!(resolve(&dir.join("data/TEXTE/\u{c9}clair.txt")), Some(dir.join("data/Texte/\u{c9}CLAIR.TXT")));
        assert_eq!(find_listed_file(&dir.join("data/Texte"), "\u{e9}clair.txt", Some(&[dir.join("data")])).as_deref().map(Path::new), Some(dir.join("data/Texte/\u{c9}CLAIR.TXT").as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_folding_rule_serves_every_lookup() {
        assert_eq!(fold("Texte\\\u{c9}CLAIR"), "texte/\u{e9}clair");
        assert!(same_name("\u{c9}t\u{e9}", "\u{e9}T\u{c9}"));
        assert!(!same_name("a", "b"));
    }

    #[test]
    fn a_path_with_backslashes_and_a_name_in_any_case_find_the_same_file() {
        let Some(dir) = case_sensitive_dir("backslash") else { return };
        std::fs::create_dir_all(dir.join("data/Texte")).unwrap();
        std::fs::write(dir.join("data/Texte/\u{c9}CLAIR.TXT"), "x").unwrap();
        let want = Some(dir.join("data/Texte/\u{c9}CLAIR.TXT"));
        assert_eq!(resolve(&dir.join("data").join("texte\\\u{e9}clair.txt")), want);
        // A listed name is found by its name in any case, upper-case non-ASCII included
        let found = |name: &str| find_listed_file(&dir.join("data\\texte"), name, Some(&[dir.join("data")]));
        assert_eq!(found("\u{c9}CLAIR.TXT"), want);
        assert_eq!(found("\u{e9}clair.txt"), want);
        assert_eq!(list_from(&[dir.join("data")], "data\\TEXTE").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reader_with_its_own_folders_gets_the_language_and_the_reticle_set_too() {
        let dir = install(&[("data/kit/reticules.txt", "game"), ("data/font/fonts.fdf", "plain"), ("data/font/fontsFR.fdf", "french"),
            ("rets/Dot/data/kit/reticules.txt", "dot"), ("mods/Gun Pack/kit/other.txt", "mod")]);
        let root = dir.path();
        let dirs = sources_of(root);
        let read = |over: &Overlay, rel: &str| resolve_dirs(&dirs, over, Path::new(rel)).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!(read(&Overlay::default(), "kit/reticules.txt").as_deref(), Some("game"));
        assert_eq!(read(&chosen(root, 0, Some("Dot")), "kit/reticules.txt").as_deref(), Some("dot"));
        assert_eq!(read(&chosen(root, 1, None), "font/fonts.fdf").as_deref(), Some("french"));
        // The same answer as the install in use reads
        let sources = with_folders(dirs.clone());
        let over = chosen(root, 1, Some("Dot"));
        for rel in ["kit/reticules.txt", "font/fonts.fdf"] {
            assert_eq!(read(&over, rel), resolve_with(&sources, &over, &Path::new("data").join(rel)).map(|p| std::fs::read_to_string(p).unwrap()));
        }
    }

    #[test]
    fn what_was_read_is_read_again_when_the_choices_change() {
        let cache: ByChanges<u32> = ByChanges::new();
        let mut made = 0;
        let mut ask = |generation| *cache.get_at(generation, || { made += 1; made });
        assert_eq!((ask(5), ask(5)), (1, 1), "made once for one set of choices");
        assert_eq!(ask(6), 2, "made again after a change");
        assert_eq!(ask(6), 2);
    }
}
