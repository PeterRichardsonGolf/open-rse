//! Where the game's files are found: the active mods over `data/`, as the original's file finder
//! does.
//!
//! The original reads the active mods from `ModsSettings.txt` in the game folder: a comment line,
//! then one quoted `"\mods\<name>"` a line. Each mod folder mirrors `data/` (`bitmap/`, `shell/`,
//! `text/`...). The order the folders are searched in, campaign mods included, is
//! `gamedata::search_order`'s: this module only reads the file and keeps the list.
//!
//! Names are matched whatever their case, folder by folder: the data mixes `RSB` and `rsb`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::util::find_path;

/// The file that lists the active mods, in the game folder
pub const MODS_SETTINGS: &str = "ModsSettings.txt";

/// A screen's handle on the game's files: the one data view the engine reads (`gamedata::View`,
/// shared by reference count: `roots`, `mods`) and the screen's own state. `dp.roots` and `dp.mods`
/// read through to the view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataPath {
    view: Arc<crate::gamedata::View>,
    /// The game folder: the one holding `data/` (and `music/`, `mods/`)
    pub root: PathBuf,
    /// The MODS page's DISABLE DEFAULT boxes (primary, secondary, special, uniforms): that kit
    /// list is read from the listed mods only (the first `mods.len()` roots)
    pub disable_default: [bool; 4],
}

/// The comment line of our own that keeps the order of the active mods (the path order, the one
/// searched last first), as quoted names after it. The original skips every comment line, so it
/// still reads the file; a file without the line gives the original's order (name order).
pub const ORDER_LINE: &str = "// rr-order";

/// The first line of the file the original writes
const HEADER: &str = "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM";

/// The order our comment line keeps, empty when the file has none
pub fn read_mods_order(text: &str) -> Vec<String> {
    let Some(rest) = text.lines().map(str::trim).find_map(|l| l.strip_prefix(ORDER_LINE)) else { return Vec::new() };
    rest.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

/// The text of a `ModsSettings.txt` listing these mods, in the path order: the original's comment
/// line, our order line, then each mod's quoted line
pub fn mods_settings_text(active: &[String]) -> String {
    let order: String = active.iter().map(|n| format!(" \"{n}\"")).collect();
    let mut text = format!("{HEADER}\n{ORDER_LINE}{order}\n");
    for name in active {
        text.push_str(&format!("\"\\mods\\{name}\"\n"));
    }
    text
}

/// The file that keeps the mods active for the install in `root`, in our folder `dir`
/// (the engine's user data folder): one file for each install, named by the install's path.
pub fn our_mods_file(dir: &Path, root: &Path) -> PathBuf {
    dir.join("mods").join(format!("{}.txt", install_key(root)))
}

/// The install's path as one folder or file name (every character but letters and digits becomes `_`):
/// what keeps one install's files in our folder apart from another's. The path is the install's
/// real one, so the game and the launcher name it alike however each was given it ("." or the
/// full path)
pub fn install_key(root: &Path) -> String {
    let root = folder_of(root);
    let real = std::fs::canonicalize(root).or_else(|_| std::path::absolute(root)).unwrap_or_else(|_| root.to_path_buf());
    // A portable copy on a stick names a game folder that travels with it from its own folder, so that
    // the files kept for it are found when the stick's name changes
    let kept = crate::portable::shorten(&real);
    spelled_key(Path::new(&kept))
}

/// The folder a root names: an empty one, as a game started straight into a mission has, is the folder it runs in,
/// which the system knows by "." alone
fn folder_of(root: &Path) -> &Path {
    if root.as_os_str().is_empty() { Path::new(".") } else { root }
}

fn spelled_key(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// The key earlier builds gave the install when the game ran in its folder and named it ".":
/// kept files under it belong to the install `root` only when `root` is the folder `here` the
/// process runs in
pub(crate) fn old_dot_key(root: &Path, here: &Path) -> Option<String> {
    let real = |p: &Path| std::fs::canonicalize(folder_of(p)).ok();
    (real(root).is_some() && real(root) == real(here)).then(|| spelled_key(Path::new(".")))
}

/// The mods list we kept for the install, in `ModsSettings.txt`'s format; None when none was
/// saved (ModsSettings.txt is then read as the starting order)
pub fn read_our_mods(dir: &Path, root: &Path) -> Option<String> {
    let here = std::env::current_dir().unwrap_or_default();
    read_our_mods_in(dir, root, &here)
}

/// read_our_mods, with the folder the process runs in named (`here`): the list kept under the
/// install's key, else one an earlier build kept under the "." key for the install the process
/// runs in
pub fn read_our_mods_in(dir: &Path, root: &Path, here: &Path) -> Option<String> {
    let read = |file: PathBuf| std::fs::read(file).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    read(our_mods_file(dir, root)).or_else(|| old_dot_key(root, here).and_then(|k| read(dir.join("mods").join(format!("{k}.txt")))))
}

/// Keeps the list of active mods, in their order, in our folder: a temporary file first, then
/// renamed over it. The game's `ModsSettings.txt` is never written.
pub fn save_our_mods(dir: &Path, root: &Path, active: &[String]) -> std::io::Result<()> {
    let target = our_mods_file(dir, root);
    std::fs::create_dir_all(target.parent().unwrap_or(dir))?;
    let temporary = target.with_extension("rr-new");
    std::fs::write(&temporary, mods_settings_text(active))?;
    std::fs::rename(&temporary, &target)
}

/// The mod a `ModsSettings.txt` line names: `"\mods\<name>"` (either slash), the name one folder
/// of `mods/`. Anything else (a path that climbs out with `..`, an absolute or drive path, a name
/// with folders in it) is refused, with the reason.
pub fn mod_entry(line: &str) -> Result<Option<String>, String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with("//") {
        return Ok(None);
    }
    // One quoted folder, closed, with nothing after it but a comment
    let (inner, after) = line.strip_prefix('"').and_then(|l| l.split_once('"')).ok_or_else(|| format!("{line:?} is not a quoted mod folder"))?;
    let after = after.trim();
    if !(after.is_empty() || after.starts_with("//")) {
        return Err(format!("{line:?} has more after its quoted folder"));
    }
    let parts: Vec<&str> = inner.split(['\\', '/']).collect();
    match parts.as_slice() {
        ["", m, name] | [m, name] if crate::gamedata::same_name(m, "mods") => {
            let name = name.trim();
            if name.is_empty() || name == "." || name == ".." || name.contains(':') {
                return Err(format!("{inner:?} does not name a folder of mods/"));
            }
            Ok(Some(name.to_string()))
        }
        _ => Err(format!("{inner:?} is not \\mods\\<a folder>: refused")),
    }
}

/// The mods a `ModsSettings.txt` lists, in its order; a line that names none is left out
pub fn read_mods_settings(text: &str) -> Vec<String> {
    text.lines().filter_map(|line| match mod_entry(line) {
        Ok(name) => name,
        Err(e) => {
            eprintln!("{MODS_SETTINGS}: {e}");
            None
        }
    }).collect()
}

impl std::ops::Deref for DataPath {
    type Target = crate::gamedata::View;

    fn deref(&self) -> &crate::gamedata::View {
        &self.view
    }
}

// A path under data/ from the `/` or backslash separated text
fn rel_path(rel: &str) -> PathBuf {
    rel.split(['/', '\\']).filter(|p| !p.is_empty()).collect()
}

impl DataPath {
    /// The search path of the game in `root` (the folder holding `data/`, and `mods/` and
    /// `ModsSettings.txt` when there are mods), as `gamedata::sources_of` orders it for the menus.
    /// A mod listed whose folder is missing is left out.
    pub fn open(root: &Path) -> DataPath {
        DataPath::open_play(root, crate::gamedata::Play::Menus)
    }

    /// The search path of the install the engine reads from (`gamedata::root_or_here`: the one
    /// chosen with `--game-dir`, else the current folder), for a screen that opens its own
    pub fn current() -> DataPath {
        DataPath::open(&crate::gamedata::root_or_here())
    }

    /// The same for the set of a screen (`gamedata::Play`): the search path the whole engine is
    /// switched to when `root` is the install in use (see `gamedata::set_play`)
    pub fn open_play(root: &Path, play: crate::gamedata::Play) -> DataPath {
        // The install in use is the one value the engine holds; any other is made for the screen
        let view = if crate::gamedata::in_use(root) {
            crate::gamedata::current()
        } else {
            Arc::new(crate::gamedata::make_view(root.to_path_buf(), false, play))
        };
        DataPath { view, root: root.to_path_buf(), disable_default: [false; 4] }
    }

    /// The search path of a set of mods made on its own, even for the install in use: the engine's own is not
    /// changed (a game reads a campaign's lists and roster without switching to its mods)
    pub fn made_for(root: &Path, play: crate::gamedata::Play) -> DataPath {
        DataPath { view: Arc::new(crate::gamedata::make_view(root.to_path_buf(), false, play)), root: root.to_path_buf(), disable_default: [false; 4] }
    }

    /// Only `data/` under `root`, with no mods
    pub fn plain(root: &Path) -> DataPath {
        DataPath::from_parts(vec![root.join("data")], Vec::new(), root.to_path_buf())
    }

    /// A search path of these folders (the first searched first) and active mods, as a test
    /// makes one
    pub fn from_parts(roots: Vec<PathBuf>, mods: Vec<String>, root: PathBuf) -> DataPath {
        DataPath { view: Arc::new(crate::gamedata::View::of(roots, mods)), root, disable_default: [false; 4] }
    }

    /// The file at `rel` (such as `bitmap/mm_bg.rsb`) in the first root that has it
    pub fn find(&self, rel: &str) -> Option<PathBuf> {
        // A folder of that name in a layer does not hide the file in a later one
        crate::gamedata::resolve_in(&self.roots, &rel_path(rel)).filter(|p| p.is_file())
            .or_else(|| self.roots.iter().find_map(|r| find_path(r, rel).filter(|p| p.is_file())))
    }

    /// A file by its stem and extension in one of `dirs` (the first that has it), searched root by
    /// root: a mod's file in any of the folders wins over `data/`'s
    pub fn find_in(&self, dirs: &[&str], stem: &str, ext: &str) -> Option<PathBuf> {
        let name = format!("{stem}.{ext}");
        self.roots.iter().find_map(|r| dirs.iter().find_map(|d| find_path(r, &format!("{d}/{name}")).filter(|p| p.is_file())))
    }

    /// The roots a kit list is read from, the first searched first: all of them, or with its
    /// DISABLE DEFAULT box on (`which` 0 primary, 1 secondary, 2 special, 3 uniforms and models)
    /// the listed mods' only
    pub fn kit_roots(&self, which: usize) -> &[PathBuf] {
        let n = if self.disable_default[which] { self.mods.len().min(self.roots.len()) } else { self.roots.len() };
        &self.roots[..n]
    }

    /// The folder `rel` of the first root that has it
    pub fn dir(&self, rel: &str) -> Option<PathBuf> {
        self.roots.iter().find_map(|r| find_path(r, rel).filter(|p| p.is_dir()))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_install_has_one_key_however_its_path_is_spelled() {
        let game = tempfile::tempdir().unwrap();
        let plain = game.path().to_path_buf();
        let dotted = plain.join(".");
        let up = plain.join("sub").join("..");
        std::fs::create_dir_all(plain.join("sub")).unwrap();
        assert_eq!(install_key(&dotted), install_key(&plain));
        assert_eq!(install_key(&up), install_key(&plain));
        // The process's own folder spelled "." is the same install as its full path
        let here = std::env::current_dir().unwrap();
        assert_eq!(install_key(std::path::Path::new(".")), install_key(&here));
    }

    // A game started straight into a mission names no install: its root is the empty path, the folder it runs in
    #[test]
    fn a_game_that_names_no_install_reads_the_mods_list_of_the_folder_it_runs_in() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(install_key(Path::new("")), install_key(&here));
        assert_eq!(old_dot_key(Path::new(""), &here), old_dot_key(&here, &here));
        assert!(old_dot_key(Path::new(""), &here).is_some());
    }

    #[test]
    fn a_mods_list_kept_under_the_old_dot_key_is_still_read() {
        let game = tempfile::tempdir().unwrap();
        let ours = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(ours.path().join("mods")).unwrap();
        // Kept by a game that ran in the install's folder and named it "."
        std::fs::write(ours.path().join("mods").join("_.txt"), mods_settings_text(&["Alpha".to_string()])).unwrap();
        let read = read_our_mods_in(ours.path(), game.path(), game.path()).expect("the list kept under the old key");
        assert!(read.contains("Alpha"));
        // A list kept under the install's own key wins over the old one
        save_our_mods(ours.path(), game.path(), &["Beta".to_string()]).unwrap();
        let read = read_our_mods_in(ours.path(), game.path(), game.path()).unwrap();
        assert!(read.contains("Beta") && !read.contains("Alpha"));
        // Another install, not the one the process runs in, never reads the old "." list
        let other = tempfile::tempdir().unwrap();
        assert_eq!(read_our_mods_in(ours.path(), other.path(), game.path()), None);
    }
    use super::*;

    #[test]
    fn the_mods_file_is_read_as_the_original_writes_it() {
        let text = "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Playable John Clark\"\n\"\\mods\\UI #3 Rogue Spear\"\n\n";
        assert_eq!(read_mods_settings(text), ["Playable John Clark", "UI #3 Rogue Spear"]);
    }

    #[test]
    fn the_mod_order_is_kept_in_our_folder_and_the_games_file_is_never_written() {
        let game = tempfile::tempdir().unwrap();
        let ours = tempfile::tempdir().unwrap();
        let first = "// MODS SETTINGS - LIST OF MODS ACTIVE ON THIS SYSTEM\n\"\\mods\\Old\"\n";
        std::fs::write(game.path().join(MODS_SETTINGS), first).unwrap();
        assert_eq!(read_our_mods(ours.path(), game.path()), None, "nothing saved yet");
        save_our_mods(ours.path(), game.path(), &["Zed".to_string(), "Alpha".to_string()]).unwrap();
        let saved = read_our_mods(ours.path(), game.path()).unwrap();
        assert_eq!(read_mods_settings(&saved), ["Zed", "Alpha"]);
        assert_eq!(read_mods_order(&saved), ["Zed", "Alpha"]);
        assert_eq!(std::fs::read_to_string(game.path().join(MODS_SETTINGS)).unwrap(), first, "the game's file is untouched");
        assert!(!game.path().join("ModsSettings.txt.before-rr").exists());
        let other = tempfile::tempdir().unwrap();
        assert_eq!(read_our_mods(ours.path(), other.path()), None, "each install has its own");
        save_our_mods(ours.path(), game.path(), &[]).unwrap();
        assert_eq!(read_mods_settings(&read_our_mods(ours.path(), game.path()).unwrap()), Vec::<String>::new(), "an empty saved list is a list");
    }

    #[test]
    fn a_mod_line_names_one_folder_of_mods_and_nothing_else() {
        assert_eq!(mod_entry(r#""\mods\UI #3 Rogue Spear""#), Ok(Some("UI #3 Rogue Spear".to_string())));
        assert_eq!(mod_entry(r#""/mods/Take Down""#), Ok(Some("Take Down".to_string())));
        assert_eq!(mod_entry(r#""\mods\A"	// a note"#), Ok(Some("A".to_string())));
        assert_eq!(mod_entry("// MODS SETTINGS"), Ok(None));
        for bad in [r#""\mods\..""#, r#""\mods\..\..\etc""#, r#""C:\Windows""#, r#""\mods\a\b""#, r#""/etc/passwd""#, r#""\data""#, r#""\mods\C:x""#, r#""\mods\""#, "no quotes", r#""\mods\Unclosed"#, r#""\mods\A" trailing"#] {
            assert!(mod_entry(bad).is_err(), "{bad} must be refused");
        }
        assert_eq!(read_mods_settings("\"\\mods\\..\"\n\"\\mods\\Good\"\n"), ["Good"]);
    }

    #[test]
    fn a_screen_that_opens_its_own_reads_the_install_in_use_and_shares_its_view() {
        let ours = DataPath::current();
        assert!(Arc::ptr_eq(&ours.view, &crate::gamedata::current()), "one value, not a copy");
        assert_eq!(ours.roots, crate::gamedata::search_path());
        let elsewhere = tempfile::tempdir().unwrap();
        let other = DataPath::open(elsewhere.path());
        assert!(!Arc::ptr_eq(&other.view, &ours.view), "another folder is another view");
        assert_eq!(other.roots, [elsewhere.path().join("data")]);
    }

    #[test]
    fn the_mod_last_in_name_order_wins_over_the_others_and_over_data() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (folder, text) in [("data/bitmap", "data"), ("mods/Old/bitmap", "old"), ("mods/New/bitmap", "new")] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join("mm_bg.RSB"), text).unwrap();
        }
        std::fs::write(root.join("data/bitmap/only_data.rsb"), "d").unwrap();
        std::fs::write(root.join(MODS_SETTINGS), "// list\n\"\\mods\\Old\"\n\"\\mods\\New\"\n\"\\mods\\Gone\"\n").unwrap();
        let dp = DataPath::open(root);
        assert_eq!(dp.mods, ["New", "Old"], "in the path order, the one searched last first");
        let read = |p: Option<PathBuf>| std::fs::read_to_string(p.unwrap()).unwrap();
        assert_eq!(read(dp.find("bitmap/mm_bg.rsb")), "old", "the game sorts the listed mods by name and searches the last first");
        assert_eq!(read(dp.find_in(&["shell", "bitmap"], "only_data", "RSB")), "d");
        assert_eq!(read(DataPath::plain(root).find("bitmap/MM_BG.rsb")), "data");
    }
}
