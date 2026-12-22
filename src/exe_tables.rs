//! The small tables of the player's own game program, as `tools/exe_tables.py` reads them into the
//! extractor's cache (`open-rse/<sha256 of the program>/tables.toml`, beside the menus file): the
//! default splash pictures, the music tracks the program picks from, the credits slides, the custom
//! mission types and the training groups.
//!
//! A table the tool did not find in a build is not in its file, and the engine reads it as empty
//! for that game. Only Black Ops keeps the engine's own entries (its six mission types, its
//! training groups, its splash pictures) for what is missing; no other game falls back on them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use crate::shell::layout::{menus_cache_dir, Slide};
use crate::shell::toml::{self, Value};

/// The sha256 of the Black Ops program (R6BO.exe), the one build whose training group order and
/// terrorist-taking mission types the engine's fallbacks were written for
pub const BLACK_OPS_SHA256: &str = "dc1e7bd74158c2b388d334d996f6b0146cb4efd0cc0769335fa76e6413e1a9a1";

/// The program of the game in `root` the tables are made for: the first game program it holds
/// (`gamespec::PROGRAM_TITLES` order), else its first `.exe` by name
pub fn program_of(root: &Path) -> Option<PathBuf> {
    let entries = || std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
    if let Some((name, _)) = crate::gamespec::program_entry(root) {
        if let Some(found) = entries().find(|p| p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(name))) {
            return Some(found);
        }
    }
    let mut exes: Vec<PathBuf> = entries().filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))).collect();
    exes.sort();
    exes.into_iter().next()
}

/// The sha256 of the game's program (`program_of`)
fn program_sha(root: &Path) -> Option<String> {
    Some(crate::sha256::hex(&std::fs::read(program_of(root)?).ok()?))
}

/// The file of `name` in the extractor's cache for the game's program (`program_of`):
/// `<cache>/<sha256 of the program>/<name>`, when it exists; else, for a folder holding several
/// programs, the one cached under any other program's hash of the folder (by file name order)
pub fn cached_file(root: &Path, cache: Option<&Path>, name: &str) -> Option<PathBuf> {
    let cache = cache?;
    if let Some(own) = cache_path(root, cache, name).filter(|p| p.is_file()) {
        return Some(own);
    }
    let mut programs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .collect();
    programs.sort();
    programs.into_iter().find_map(|p| {
        let found = cache.join(crate::sha256::hex(&std::fs::read(p).ok()?)).join(name);
        found.is_file().then_some(found)
    })
}

fn cache_path(root: &Path, cache: &Path, name: &str) -> Option<PathBuf> {
    Some(cache.join(program_sha(root)?).join(name))
}

/// Whether `root` holds the Black Ops game: its program, its files, or the program's hash
fn is_black_ops(root: &Path, sha: Option<&str>) -> bool {
    sha == Some(BLACK_OPS_SHA256)
        || program_of(root).is_some_and(|p| p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case("R6BO.exe")))
        || crate::gamespec::detect(root).is_some_and(|g| g.id == crate::gamespec::GameId::BlackOps)
}

/// A custom mission type of the game
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissionType {
    /// The string key of the type's name
    pub key: String,
    /// The extension of its mission files
    pub ext: String,
    /// Whether it takes a number of terrorists
    pub terrorists: bool,
}

/// What the program's tables file holds (see the module's note); a missing entry is `None`/empty
#[derive(Clone, Debug, PartialEq)]
pub struct ExeTables {
    pub loading: Option<String>,
    pub debrief_fail: Option<String>,
    pub debrief_win: Option<String>,
    pub default_list: Option<String>,
    pub test_list: Option<String>,
    /// The first and the last track number of the sting played when the player goes down
    pub sting: Option<(u32, u32)>,
    pub slides_short: Vec<Slide>,
    pub slides_long: Vec<Slide>,
    /// The program the file was made from: None with no file
    pub sha256: Option<String>,
    /// The training groups' string keys in the program's order (none: not read)
    groups: Vec<String>,
    /// The game is Black Ops: the engine's own entries (its six mission types, its training
    /// groups) stand for what the file lacks
    black_ops: bool,
    types: Vec<MissionType>,
}

fn slides(v: Option<&Value>) -> Vec<Slide> {
    v.map(|a| a.array().iter().filter_map(|x| Some(Slide { bitmap: x.get("bitmap")?.str()?.to_string(), ms: x.get("ms").and_then(Value::int)? })).collect()).unwrap_or_default()
}

impl ExeTables {
    /// No file, for a game that is not Black Ops: it has no tables
    pub fn none() -> ExeTables {
        ExeTables::none_for(false)
    }

    /// No file: for Black Ops the engine's own entries, else nothing
    pub fn none_for(black_ops: bool) -> ExeTables {
        let types = if black_ops { crate::shell::content::MISSION_TYPES.iter().map(|(k, e, t)| MissionType { key: k.to_string(), ext: e.to_string(), terrorists: *t }).collect() } else { Vec::new() };
        ExeTables { loading: None, debrief_fail: None, debrief_win: None, default_list: None, test_list: None, sting: None, slides_short: Vec::new(), slides_long: Vec::new(), sha256: None, groups: Vec::new(), black_ops, types }
    }

    pub fn parse(text: &str) -> Result<ExeTables, String> {
        ExeTables::parse_for(text, false)
    }

    /// `parse`, `black_ops` saying the game is Black Ops (its program's hash says so too)
    pub fn parse_for(text: &str, black_ops: bool) -> Result<ExeTables, String> {
        let root = toml::parse(text)?;
        let word = |sec: &str, key: &str| root.get(sec).and_then(|s| s.get(key)).and_then(Value::str).map(str::to_string);
        let sting = root.get("music").and_then(|m| m.get("sting")).map(|v| v.array().iter().map(Value::int).collect::<Vec<_>>());
        let sting = match sting.as_deref() {
            Some([Some(lo), Some(hi)]) if 0 <= *lo && lo <= hi => Some((*lo as u32, *hi as u32)),
            _ => None,
        };
        let sha256 = word("source", "exe_sha256");
        let black_ops = black_ops || sha256.as_deref() == Some(BLACK_OPS_SHA256);
        let mut t = ExeTables {
            loading: word("splash", "loading"),
            debrief_fail: word("splash", "fail"),
            debrief_win: word("splash", "win"),
            default_list: word("splash", "default_list"),
            test_list: word("splash", "test_list"),
            sting,
            slides_short: slides(root.get("credits").and_then(|c| c.get("short"))),
            slides_long: slides(root.get("credits").and_then(|c| c.get("long"))),
            sha256,
            groups: root.get("tutorials").and_then(|g| g.get("groups")).map(|a| a.array().iter().filter_map(|x| x.str().map(str::to_string)).collect()).unwrap_or_default(),
            ..ExeTables::none_for(black_ops)
        };
        // The program's list is used as it is (any order, any members). The flag of a type that
        // takes a number of terrorists is Black Ops's own entry's, by the extension; another game's
        // types have none until it is read from its program.
        let own = ExeTables::none_for(true).types;
        let listed: Vec<MissionType> = root.get("missions").and_then(|m| m.get("types")).map(|a| a.array().iter().filter_map(|x| {
            let (key, ext) = (x.get("key")?.str()?.to_string(), x.get("ext")?.str()?.to_string());
            let terrorists = black_ops && own.iter().any(|o| o.ext == ext && o.terrorists);
            Some(MissionType { key, ext, terrorists })
        }).collect()).unwrap_or_default();
        if !listed.is_empty() {
            t.types = listed;
        }
        Ok(t)
    }

    /// The tables of the game in `root`, read from the cache folder given. None found, a file that
    /// does not read, or one made from another program: nothing (Black Ops: its own entries)
    pub fn read_in(root: &Path, cache: Option<&Path>) -> ExeTables {
        let sha = program_sha(root);
        let black_ops = is_black_ops(root, sha.as_deref());
        let (Some(cache), Some(sha)) = (cache, sha) else { return ExeTables::none_for(black_ops) };
        let file = cache.join(&sha).join("tables.toml");
        if !file.is_file() {
            return ExeTables::none_for(black_ops);
        }
        match read_file(&file, &sha, black_ops) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{}: {e} (make it again with tools/exe_tables.py)", file.display());
                ExeTables::none_for(black_ops)
            }
        }
    }

    /// The default splash pictures this program names, as `(loading, debrief fail, debrief win)`
    pub fn splash_pictures(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
        (self.loading.as_deref(), self.debrief_fail.as_deref(), self.debrief_win.as_deref())
    }

    /// The track numbers of the sting: the program's range, else Black Ops's own
    /// (`music::ACTION_TRACKS`), else none
    pub fn action_tracks(&self) -> Vec<u32> {
        match self.sting {
            Some((lo, hi)) => (lo..=hi).collect(),
            None if self.black_ops => crate::music::ACTION_TRACKS.to_vec(),
            None => Vec::new(),
        }
    }

    /// The credits slides: the long set when its first picture is there (`has`), else the short one
    pub fn credit_slides(&self, has: impl Fn(&str) -> bool) -> Vec<Slide> {
        match self.slides_long.first() {
            Some(first) if has(&first.bitmap) => self.slides_long.clone(),
            _ => self.slides_short.clone(),
        }
    }

    /// The string key of training group `n`: Black Ops's own list (`fallback`), else the program's
    /// own order from its file, else none
    pub fn tutorial_group(&self, n: usize, fallback: &[&'static str]) -> Option<String> {
        if self.black_ops {
            fallback.get(n).map(|k| k.to_string())
        } else {
            self.groups.get(n).cloned()
        }
    }

    /// The custom mission types, in the list's order
    pub fn mission_types(&self) -> &[MissionType] {
        &self.types
    }
}

/// The tables file `file`, which must read and say it was made from the program with `sha`
fn read_file(file: &Path, sha: &str, black_ops: bool) -> Result<ExeTables, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let t = ExeTables::parse_for(&text, black_ops)?;
    match t.sha256.as_deref() {
        Some(made) if made == sha => Ok(t),
        Some(_) => Err("it was made from another program".to_string()),
        None => Err("it does not say which program it was made from".to_string()),
    }
}

/// Whether the cache holds a file for the program in `root` that reads and was made from it
fn valid(root: &Path, cache: &Path) -> bool {
    let Some(sha) = program_sha(root) else { return false };
    let file = cache.join(&sha).join("tables.toml");
    read_file(&file, &sha, false).is_ok()
}

// The tables read for each game folder, until `reload`
static READ: RwLock<Vec<(PathBuf, Arc<ExeTables>)>> = RwLock::new(Vec::new());

/// The tables of the game the engine reads from now (`gamedata::root_or_here`)
pub fn current() -> Arc<ExeTables> {
    for_root(&crate::gamedata::root_or_here())
}

/// The tables of the game in `root` (its own, whatever install the engine reads from), read once
/// until `reload`
pub fn for_root(root: &Path) -> Arc<ExeTables> {
    if let Some((_, t)) = READ.read().unwrap_or_else(|e| e.into_inner()).iter().find(|(r, _)| r == root) {
        return Arc::clone(t);
    }
    let tables = Arc::new(ExeTables::read_in(root, menus_cache_dir().as_deref()));
    // The unit tests run in folders with no program, holding Black Ops's data: they are its game
    #[cfg(test)]
    let tables = if program_of(root).is_none() { Arc::new(ExeTables::none_for(true)) } else { tables };
    let mut all = READ.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(r, _)| r != root);
    all.push((root.to_path_buf(), Arc::clone(&tables)));
    tables
}

/// Reads the tables again at the next `current` or `for_root` (after the tool made the file)
pub fn reload() {
    READ.write().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Makes the tables file of the program in `root` when its cache lacks a good one (none, one that
/// does not read, or one made from another program), by running `tools/exe_tables.py` (found in one
/// of `tools`) through `run(script, program, cache)`, `cache` being the folder the engine reads
/// (the tool writes under the hash of the bytes it read). Returns what the player should be told:
/// nothing when a good file is there or was made, else why not (never silent).
pub fn ensure(root: &Path, cache: Option<&Path>, tools: &[PathBuf], run: impl Fn(&Path, &Path, &Path) -> Result<(), String>) -> Option<String> {
    let program = program_of(root)?;
    let cache = cache?;
    if valid(root, cache) {
        return None;
    }
    let name = program.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some(script) = tools.iter().map(|d| d.join("exe_tables.py")).find(|p| p.is_file()) else {
        return Some(format!("The tables of {name} were not read: tools/exe_tables.py was not found next to the game. The Black Ops values are used."));
    };
    match run(&script, &program, cache) {
        Ok(()) if valid(root, cache) => None,
        Ok(()) => Some(format!("The tables of {name} were not read: the program changed while they were made, or the file made does not read.")),
        Err(why) => Some(format!("The tables of {name} were not read: {why}. The Black Ops values are used.")),
    }
}

/// Whether the game in `root` has a program and no good tables file in the cache yet
pub fn needed(root: &Path) -> bool {
    needed_in(root, menus_cache_dir().as_deref())
}

/// `needed` with the cache folder given
pub fn needed_in(root: &Path, cache: Option<&Path>) -> bool {
    program_of(root).is_some() && cache.is_some_and(|c| !valid(root, c))
}

/// The folders the tool is looked for in: `RR_TOOLS` (for development), then `tools/` beside the
/// running program. The current folder is not trusted: a game folder could hold a script.
pub fn tool_dirs(current_exe: Option<&Path>, dev: Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = dev.map(PathBuf::from).into_iter().collect();
    dirs.extend(current_exe.and_then(Path::parent).map(|d| d.join("tools")));
    dirs
}

/// How long the tool may run before it is given up
pub const TOOL_SECONDS: u64 = 60;

/// `ensure` running the script with `python3 -I` (python3 is the one `PATH` names), killed after
/// `TOOL_SECONDS`. Blocks: run it on a thread.
pub fn ensure_here(root: &Path) -> Option<String> {
    let tools = tool_dirs(std::env::current_exe().ok().as_deref(), std::env::var_os("RR_TOOLS"));
    ensure(root, menus_cache_dir().as_deref(), &tools, |script, program, cache| {
        let mut child = std::process::Command::new("python3")
            .arg("-I").arg(script).arg("--exe").arg(program).arg("--cache").arg(cache)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "python3 is not installed (install Python 3 and start again)".to_string() } else { format!("python3 did not start: {e}") })?;
        let start = std::time::Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => {
                    let mut err = String::new();
                    if let Some(mut e) = child.stderr.take() {
                        let _ = std::io::Read::read_to_string(&mut e, &mut err);
                    }
                    return Err(err.lines().last().unwrap_or("the script failed").to_string());
                }
                Ok(None) if start.elapsed().as_secs() >= TOOL_SECONDS => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("it took more than {TOOL_SECONDS} seconds"));
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                Err(e) => return Err(e.to_string()),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // What `tools/exe_tables.py` writes for R6BO.exe (the dummy hash marks it as a fixture)
    const FIXTURE: &str = include_str!("../tools/fixtures/exe_tables.toml");

    fn known() -> String {
        FIXTURE.replace(&"0".repeat(64), BLACK_OPS_SHA256)
    }

    #[test]
    fn the_black_ops_file_is_what_the_fallbacks_are() {
        let t = ExeTables::parse(&known()).unwrap();
        let none = ExeTables::none_for(true);
        assert_eq!(t.splash_pictures(), (Some("r6bo_loading.bmp"), Some("R6BO_DbFail.bmp"), Some("R6BO_DbWin.bmp")));
        assert_eq!((t.default_list.as_deref(), t.test_list.as_deref()), (Some("DefaultSplash.spl"), Some("test.spl")));
        assert_eq!(t.action_tracks(), none.action_tracks());
        assert_eq!(t.mission_types(), none.mission_types());
        for n in 0..crate::shell::content::TUTORIAL_GROUPS.len() {
            assert_eq!(t.tutorial_group(n, &crate::shell::content::TUTORIAL_GROUPS), none.tutorial_group(n, &crate::shell::content::TUTORIAL_GROUPS));
        }
    }

    #[test]
    fn a_build_with_other_names_has_its_own() {
        let t = ExeTables::parse("[splash]\nloading = \"tmxx_loading.bmp\"\nfail = \"TMxx_DbFail.bmp\"\n\n[music]\nsting = [40, 41]\n").unwrap();
        assert_eq!(t.splash_pictures(), (Some("tmxx_loading.bmp"), Some("TMxx_DbFail.bmp"), None), "a name the file lacks is none, not Black Ops's");
        assert_eq!(t.action_tracks(), vec![40, 41]);
        assert_eq!(ExeTables::none().action_tracks(), Vec::<u32>::new(), "no range read, another game: no sting");
        assert_eq!(ExeTables::none_for(true).action_tracks(), crate::music::ACTION_TRACKS.to_vec());
    }

    #[test]
    fn a_file_of_the_wrong_shape_is_the_fallback() {
        let t = ExeTables::parse("[splash]\nloading = 5\nwin = [1]\n\n[music]\nsting = [\"a\", \"b\"]\n\n[credits]\nshort = [{ bitmap = 3, ms = \"x\" }]\n").unwrap();
        assert_eq!(t, ExeTables::none());
        let t = ExeTables::parse("[music]\nsting = [9, 3]\n").unwrap();
        assert_eq!(t.sting, None, "a range that runs backwards is none");
    }

    #[test]
    fn a_corrupt_file_is_the_fallback() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("R6BO.exe"), b"program").unwrap();
        let folder = cache.path().join(crate::sha256::hex(b"program"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tables.toml"), "[splash\nloading = = \"").unwrap();
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())), ExeTables::none_for(true), "R6BO.exe is Black Ops");
        std::fs::remove_file(root.path().join("R6BO.exe")).unwrap();
        std::fs::write(root.path().join("RogueSpear.exe"), b"program").unwrap();
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())), ExeTables::none(), "another game gets nothing");
    }

    #[test]
    fn the_training_groups_are_black_ops_own_or_the_programs_or_nothing() {
        let fallback = &crate::shell::content::TUTORIAL_GROUPS;
        assert_eq!(ExeTables::none().tutorial_group(0, fallback), None, "no file, another game: nothing");
        assert_eq!(ExeTables::none_for(true).tutorial_group(5, fallback).as_deref(), Some("TUT_GRP_LONE_WOLF"), "no file, Black Ops: its list");
        let bo = ExeTables::parse(&known()).unwrap();
        assert_eq!(bo.tutorial_group(5, fallback).as_deref(), Some("TUT_GRP_LONE_WOLF"));
        assert_eq!(bo.tutorial_group(6, fallback), None);
        let other = ExeTables::parse(FIXTURE).unwrap();
        assert_eq!(other.tutorial_group(0, fallback).as_deref(), Some("TUT_GRP_FIRE_AND_MOVEMENT"), "another build: the order its file lists");
        assert_eq!(other.tutorial_group(5, fallback), None);
        let take_down = ExeTables::parse("[tutorials]\ngroups = [\"A\", \"B\"]\n").unwrap();
        assert_eq!((take_down.tutorial_group(1, fallback).as_deref(), take_down.tutorial_group(2, fallback)), (Some("B"), None));
    }

    #[test]
    fn the_mission_types_are_the_programs_list_as_it_is() {
        let same = ExeTables::parse(&known()).unwrap();
        assert_eq!(same.mission_types().len(), 6);
        assert!(same.mission_types()[1].terrorists && !same.mission_types()[0].terrorists);
        let other = ExeTables::parse_for("[missions]\ntypes = [{ key = \"CMW_LONE_WOLF\", ext = \"lwf\" }, { key = \"CMW_NEW\", ext = \"new\" }]\n", true).unwrap();
        let keys: Vec<&str> = other.mission_types().iter().map(|t| t.key.as_str()).collect();
        assert_eq!(keys, vec!["CMW_LONE_WOLF", "CMW_NEW"], "any order, any members");
        assert!(other.mission_types()[0].terrorists, "Black Ops's own flag, by extension");
        let spear = ExeTables::parse("[missions]\ntypes = [{ key = \"SPM_TERRORIST_HUNT\", ext = \"tht\" }]\n").unwrap();
        assert_eq!(spear.mission_types(), &[MissionType { key: "SPM_TERRORIST_HUNT".into(), ext: "tht".into(), terrorists: false }][..], "another game's flag is not Black Ops's");
        assert_eq!(ExeTables::none().mission_types(), &[][..], "no list, another game: none");
        assert_eq!(ExeTables::none_for(true).mission_types().len(), 6, "no list, Black Ops: its six");
        assert_eq!(ExeTables::parse_for("[source]\nexe_sha256 = \"x\"\n", true).unwrap().mission_types().len(), 6);
    }

    #[test]
    fn the_long_credits_run_only_when_their_picture_is_there() {
        let t = ExeTables::parse(FIXTURE).unwrap();
        assert_eq!(t.credit_slides(|b| b == "credits_01")[0].bitmap, "credits_01");
        assert_eq!(t.credit_slides(|_| false)[0].bitmap, "credits_0");
    }

    #[test]
    fn the_cache_file_is_the_one_of_the_games_program() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.exe"), b"program").unwrap();
        std::fs::write(root.path().join("R6BO.exe"), b"black ops").unwrap();
        let folder = cache.path().join(crate::sha256::hex(b"program"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tables.toml"), "[splash]\nloading = \"x_loading.bmp\"\n").unwrap();
        // (Game.exe is first by name, but R6BO.exe is the game's program)
        let own = cache.path().join(crate::sha256::hex(b"black ops"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("tables.toml"), format!("[source]\nexe_sha256 = \"{}\"\n\n[splash]\nloading = \"y_loading.bmp\"\n", crate::sha256::hex(b"black ops"))).unwrap();
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())).loading.as_deref(), Some("y_loading.bmp"));
        assert_eq!(ExeTables::read_in(root.path(), None).loading, None);
    }

    #[test]
    fn the_tables_are_made_once_into_the_cache_the_engine_reads() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("R6BO.exe"), b"program").unwrap();
        let t = vec![tools.path().to_path_buf()];
        let asked = std::cell::RefCell::new(Vec::new());
        let run = |_: &Path, _: &Path, out: &Path| {
            asked.borrow_mut().push(out.to_path_buf());
            Err("python3 is not installed".to_string())
        };
        let said = ensure(root.path(), Some(cache.path()), &t, run);
        assert!(said.unwrap().contains("tools/exe_tables.py was not found"), "no script: said");
        std::fs::write(tools.path().join("exe_tables.py"), "").unwrap();
        let said = ensure(root.path(), Some(cache.path()), &t, run).unwrap();
        assert!(said.contains("R6BO.exe") && said.contains("python3 is not installed"), "{said}");
        let folder = cache.path().join(crate::sha256::hex(b"program"));
        assert_eq!(*asked.borrow(), vec![cache.path().to_path_buf()], "the tool is told the cache the engine reads, and names the file by what it read");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tables.toml"), format!("[source]\nexe_sha256 = \"{}\"\n", crate::sha256::hex(b"program"))).unwrap();
        assert_eq!(ensure(root.path(), Some(cache.path()), &t, run), None, "with the file there, nothing runs");
        assert_eq!(asked.borrow().len(), 1);
    }

    fn put(cache: &Path, program: &[u8], text: &str) -> PathBuf {
        let folder = cache.join(crate::sha256::hex(program));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("tables.toml"), text).unwrap();
        folder.join("tables.toml")
    }

    #[test]
    fn a_file_made_from_another_program_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.exe"), b"first").unwrap();
        let sha = |p: &[u8]| crate::sha256::hex(p);
        let made_from = |p: &[u8]| format!("[source]\nexe_sha256 = \"{}\"\n\n[splash]\nloading = \"x_loading.bmp\"\n", sha(p));
        // the program was replaced between the hash and the tool's read: the file is under the first hash, made from the second
        put(cache.path(), b"first", &made_from(b"second"));
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())).loading, None, "its own hash must be in it");
        put(cache.path(), b"first", &made_from(b"first"));
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())).loading.as_deref(), Some("x_loading.bmp"));
        put(cache.path(), b"first", "[splash]\nloading = \"y_loading.bmp\"\n");
        assert_eq!(ExeTables::read_in(root.path(), Some(cache.path())).loading, None, "a file that does not say what it was made from is not trusted");
    }

    #[test]
    fn a_cache_that_does_not_read_is_made_again() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let tools = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Game.exe"), b"program").unwrap();
        std::fs::write(tools.path().join("exe_tables.py"), "").unwrap();
        let t = vec![tools.path().to_path_buf()];
        let runs = std::cell::Cell::new(0);
        let run = |_: &Path, _: &Path, _: &Path| {
            runs.set(runs.get() + 1);
            Ok(())
        };
        for bad in ["", "[splash\nloading = = \"", "[splash]\nloading = \"a.bmp\"\n"] {
            let file = put(cache.path(), b"program", bad);
            assert!(needed_in(root.path(), Some(cache.path())), "{bad:?}");
            let before = runs.get();
            let _ = ensure(root.path(), Some(cache.path()), &t, run);
            assert_eq!(runs.get(), before + 1, "{bad:?} is made again");
            std::fs::remove_file(file).unwrap();
        }
        let good = format!("[source]\nexe_sha256 = \"{}\"\n", crate::sha256::hex(b"program"));
        put(cache.path(), b"program", &good);
        assert!(!needed_in(root.path(), Some(cache.path())));
        let before = runs.get();
        assert_eq!(ensure(root.path(), Some(cache.path()), &t, run), None);
        assert_eq!(runs.get(), before, "a file that reads and is this program's is left");
    }

    #[test]
    fn only_the_folder_beside_the_program_holds_trusted_tools() {
        let dirs = tool_dirs(Some(Path::new("/opt/rr/rrlaunch")), None);
        assert_eq!(dirs, vec![PathBuf::from("/opt/rr/tools")]);
        let dirs = tool_dirs(Some(Path::new("/opt/rr/rrlaunch")), Some("/dev/tools".into()));
        assert_eq!(dirs, vec![PathBuf::from("/dev/tools"), PathBuf::from("/opt/rr/tools")], "RR_TOOLS is for development");
    }
}
