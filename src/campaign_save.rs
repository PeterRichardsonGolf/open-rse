//! Campaign save files: the campaign record (`camp0000.cmp`), each campaign's folder with one
//! `<mission>.sav` per mission reached, the new / branch / delete operations on them, and the
//! between-missions healing of a roster entry. Data only: no screen reads this yet.
//!
//! Where the files go is a decision of this engine. The original keeps them in
//! `mods/<pack>/save/` inside the game install. The install is read-only here, so everything
//! written goes to a folder in the user data folder, one per install and pack, with the same file
//! names and formats inside. The install's own `save/` folder is read too, so a user's original
//! campaigns are listed; a campaign found there is played on by writing its next files to the
//! user data folder (read first), and the install's files stay as they were.

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// The most campaigns a pack's save folder lists
const MAX_CAMPAIGNS: usize = 64;

/// The most characters a campaign's name has when typed
pub const NAME_LIMIT: usize = 32;

/// First line of a `.cmp`
const CMP_HEADER: &str = "//-- CAMPAIGN --";

/// Health states of a roster entry
pub const HEALTHY: u32 = 0;
pub const WOUNDED: u32 = 1;
pub const INCAPACITATED: u32 = 2;
pub const DEAD: u32 = 3;

/// Why a campaign operation did not happen
#[derive(Debug)]
pub enum SaveError {
    /// The typed name is empty, or has no letter and no digit
    NameRefused,
    /// Another campaign already has this name (in any case)
    NameTaken,
    /// All the campaign numbers are used
    NoFreeNumber,
    /// The file is not in the format
    Bad(String),
    Io(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::NameRefused => write!(f, "the campaign name is refused"),
            SaveError::NameTaken => write!(f, "a campaign has this name already"),
            SaveError::NoFreeNumber => write!(f, "no free campaign number"),
            SaveError::Bad(why) => write!(f, "bad save file: {why}"),
            SaveError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        SaveError::Io(e)
    }
}

fn bad<T>(why: &str) -> Result<T, SaveError> {
    Err(SaveError::Bad(why.to_string()))
}

// ---------------------------------------------------------------------------------------------
// Where the files are

/// The two places a pack's campaigns are kept: the install's own `save/` folder (read only) and
/// the user data folder's (read and written)
#[derive(Clone, Debug)]
pub struct SaveRoots {
    pub install: Option<PathBuf>,
    pub user: PathBuf,
}

/// The entry of `dir` called `name`, in any case; the exact spelling wins
fn find_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    let mut hits: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
        .collect();
    hits.sort();
    hits.into_iter().next()
}

/// Copies the folder `from` (files and folders, links skipped) to `to`, which must not exist yet:
/// into a temporary folder first, then renamed, so a copy cut short leaves nothing half made
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let kind = e.file_type()?;
            if kind.is_dir() {
                copy(&e.path(), &to.join(e.file_name()))?;
            } else if kind.is_file() {
                std::fs::copy(e.path(), to.join(e.file_name()))?;
            }
        }
        Ok(())
    }
    let temporary = to.with_extension("rr-copy");
    let _ = std::fs::remove_dir_all(&temporary);
    copy(from, &temporary)?;
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&temporary, to)
}

impl SaveRoots {
    /// The roots for `pack` of the install at `install_root`, with the written files under `user_dir`
    /// (the engine's user data folder): `<user_dir>/saves/<install key>/<pack>`
    pub fn for_pack(install_root: &Path, pack: &str, user_dir: &Path) -> SaveRoots {
        let here = std::env::current_dir().unwrap_or_default();
        SaveRoots::for_pack_in(install_root, pack, user_dir, &here)
    }

    /// for_pack, with the folder the process runs in named (`here`). The first time the install's
    /// own folder is asked for, the saves an earlier build kept for the same install under the "."
    /// key are copied into it (the old folder is kept)
    pub fn for_pack_in(install_root: &Path, pack: &str, user_dir: &Path, here: &Path) -> SaveRoots {
        let install = find_ci(install_root, "mods")
            .and_then(|m| find_ci(&m, pack))
            .and_then(|p| find_ci(&p, "save"))
            .filter(|p| p.is_dir());
        let saves = user_dir.join("saves");
        let user = saves.join(crate::datapath::install_key(install_root)).join(pack);
        if !user.exists() {
            if let Some(old) = crate::datapath::old_dot_key(install_root, here).map(|k| saves.join(k).join(pack)).filter(|o| o.is_dir() && *o != user) {
                if let Err(e) = copy_tree(&old, &user) {
                    eprintln!("campaign saves: {} not copied to {}: {e}", old.display(), user.display());
                }
            }
        }
        SaveRoots { install, user }
    }

    fn places(&self) -> Vec<&Path> {
        let mut v = vec![self.user.as_path()];
        v.extend(self.install.as_deref());
        v
    }

    // A file (or folder) of the save area by name, the user data folder first
    fn find(&self, name: &str) -> Option<PathBuf> {
        self.places().into_iter().find_map(|d| find_ci(d, name))
    }

    // Every name in the save area ending in `ending`, once each (the user data folder's hide the install's), sorted
    fn names_ending(&self, ending: &str) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for dir in self.places() {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_ascii_lowercase().ends_with(ending))
                .collect();
            names.sort();
            for n in names {
                if seen.insert(n.to_ascii_lowercase()) {
                    out.push(n);
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// The campaign record, `camp%04d.cmp`

/// What a `.cmp` holds, one value to a line (CR LF on disk): the header line, then the name in
/// quotes, the folder name, the difficulty, a flag, and one more value
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CampaignRecord {
    pub name: String,
    /// The campaign's folder, the file's own base name (`camp0003`)
    pub folder: String,
    /// 0, 1 or 2: recruit, veteran, elite
    pub difficulty: u32,
    pub flag: bool,
    /// The last value; written, never read by the game. Kept as it was.
    pub tail: String,
}

impl CampaignRecord {
    pub fn parse(text: &str) -> Result<CampaignRecord, SaveError> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        if lines.next() != Some(CMP_HEADER) {
            return bad("a campaign file starts with its header line");
        }
        let name = lines.next().and_then(|l| l.strip_prefix('"')?.strip_suffix('"')).ok_or_else(|| SaveError::Bad("the name is not in quotes".into()))?;
        let folder = lines.next().ok_or_else(|| SaveError::Bad("no folder".into()))?;
        let number = |l: Option<&str>| l.and_then(|l| l.parse::<u32>().ok()).ok_or_else(|| SaveError::Bad("a value is not a number".into()));
        let difficulty = number(lines.next())?;
        let flag = number(lines.next())? != 0;
        let tail = lines.next().unwrap_or("").to_string();
        Ok(CampaignRecord { name: name.to_string(), folder: folder.to_string(), difficulty, flag, tail })
    }

    pub fn to_text(&self) -> String {
        let flag = u32::from(self.flag);
        format!("{CMP_HEADER}\r\n\"{}\"\r\n{}\r\n{}\r\n{flag}\r\n{}\r\n", self.name, self.folder, self.difficulty, self.tail)
    }
}

/// A campaign of the pack's save area
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Campaign {
    /// The `.cmp` file's base name, as on disk (`camp0000`)
    pub stem: String,
    pub record: CampaignRecord,
}

/// The first letter of the campaign's difficulty word, for the list row `[E] NAME`; the three
/// words are the screen's RECRUIT / VETERAN / ELITE texts as loaded. None when the difficulty is
/// not 0 to 2: no letter is shown then.
pub fn difficulty_letter(difficulty: u32, words: [&str; 3]) -> Option<char> {
    words.get(difficulty as usize).and_then(|w| w.chars().next())
}

/// The campaign list's row text: `[?] ` with the difficulty's letter, then the name
pub fn list_row(c: &Campaign, words: [&str; 3]) -> String {
    match difficulty_letter(c.record.difficulty, words) {
        Some(l) => format!("[{l}] {}", c.record.name),
        None => c.record.name.clone(),
    }
}

/// Every campaign of the save area, at most the first 64 `.cmp` files, sorted ascending by name
/// (byte compare). A file that cannot be read is left out.
pub fn list_campaigns(roots: &SaveRoots) -> Vec<Campaign> {
    let mut out: Vec<Campaign> = roots
        .names_ending(".cmp")
        .into_iter()
        .take(MAX_CAMPAIGNS)
        .filter_map(|file| {
            let stem = file[..file.len() - ".cmp".len()].to_string();
            let path = roots.find(&file)?;
            let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
            Some(Campaign { stem, record: CampaignRecord::parse(&text).ok()? })
        })
        // A record whose folder is not one plain name in the save area is left out: it would read or write elsewhere
        .filter(|c| plain_name(&c.stem) && plain_name(&c.record.folder))
        .collect();
    // A folder named by two or more records belongs to the record of its own name alone; with none such, to none
    let shared: Vec<String> = {
        let mut seen = BTreeSet::new();
        out.iter().map(|c| c.record.folder.to_ascii_lowercase()).filter(|f| !seen.insert(f.clone())).collect()
    };
    out.retain(|c| !shared.contains(&c.record.folder.to_ascii_lowercase()) || c.stem.eq_ignore_ascii_case(&c.record.folder));
    out.sort_by(|a, b| a.record.name.as_bytes().cmp(b.record.name.as_bytes()).then_with(|| a.stem.cmp(&b.stem)));
    out
}

/// Whether a typed campaign name can be used: not empty, and with a letter or a digit in it
pub fn name_ok(name: &str) -> bool {
    let has_letter = name.chars().any(|c| c.to_uppercase().ne(c.to_lowercase()));
    let has_digit = name.chars().any(|c| c.is_ascii_digit());
    !name.is_empty() && (has_letter || has_digit)
}

/// Whether a campaign has this name, compared in upper case
pub fn name_taken(campaigns: &[Campaign], name: &str) -> bool {
    let want = name.to_uppercase();
    campaigns.iter().any(|c| c.record.name.to_uppercase() == want)
}

fn stem_for(number: usize) -> String {
    format!("camp{number:04}")
}

// Write a file by a temporary name and rename it over the target
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("rr-new");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Whether a campaign's folder or file name is one plain name: no path, no drive, no separator, not `.` or `..`
pub fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

/// The campaign's folder in the user data folder, where its files are written: refused when the record's folder is not
/// a plain name, or the folder there is a link (a write would land wherever it points)
fn user_folder(roots: &SaveRoots, c: &Campaign) -> Result<PathBuf, SaveError> {
    if !plain_name(&c.record.folder) {
        return bad("the campaign's folder is not a plain name");
    }
    let dir = find_ci(&roots.user, &c.record.folder).unwrap_or_else(|| roots.user.join(&c.record.folder));
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return bad("the campaign's folder is a link");
    }
    Ok(dir)
}

// The name checks, then the first number whose .cmp and folder are in neither place, its folder made (so no other
// maker takes it). The record is not written: `publish` does, once the campaign is whole.
fn reserve_campaign(roots: &SaveRoots, name: &str, difficulty: u32) -> Result<Campaign, SaveError> {
    if !name_ok(name) {
        return Err(SaveError::NameRefused);
    }
    if name_taken(&list_campaigns(roots), name) {
        return Err(SaveError::NameTaken);
    }
    std::fs::create_dir_all(&roots.user)?;
    for stem in (0..MAX_CAMPAIGNS).map(stem_for) {
        if roots.find(&format!("{stem}.cmp")).is_some() || roots.find(&stem).is_some() {
            continue;
        }
        match std::fs::create_dir(roots.user.join(&stem)) {
            Ok(()) => {
                let record = CampaignRecord { name: name.to_string(), folder: stem.clone(), difficulty, flag: true, tail: "0".to_string() };
                return Ok(Campaign { stem, record });
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(SaveError::NoFreeNumber)
}

// The campaign's record written: from now on it is listed
fn publish(roots: &SaveRoots, c: &Campaign) -> Result<(), SaveError> {
    Ok(write_atomic(&roots.user.join(format!("{}.cmp", c.stem)), c.record.to_text().as_bytes())?)
}

// A campaign that could not be made whole: its folder goes again (it was empty when reserved)
fn unreserve(roots: &SaveRoots, c: &Campaign) {
    let _ = std::fs::remove_dir_all(roots.user.join(&c.record.folder));
}

/// A new campaign: its `.cmp` at the first free number, and its empty folder
pub fn new_campaign(roots: &SaveRoots, name: &str, difficulty: u32) -> Result<Campaign, SaveError> {
    let c = reserve_campaign(roots, name, difficulty)?;
    publish(roots, &c).inspect_err(|_| unreserve(roots, &c))?;
    Ok(c)
}

/// A new campaign whose mission `mission` save `make` gives (from the `.cmp` file's name): the record is written only once
/// that save is, so a campaign that could not be made leaves nothing listed and its name free
pub fn new_campaign_starting(roots: &SaveRoots, name: &str, difficulty: u32, mission: &str, make: impl FnOnce(&str) -> SaveFile) -> Result<Campaign, SaveError> {
    let c = reserve_campaign(roots, name, difficulty)?;
    let made = write_sav(roots, &c, mission, &make(&format!("{}.cmp", c.stem))).and_then(|()| publish(roots, &c));
    made.inspect_err(|_| unreserve(roots, &c))?;
    Ok(c)
}

/// A branch: a new campaign with the source's difficulty, holding a copy of the source's `.sav`
/// of each of `missions` (the mission file names from mission 0 to the selected one). Every copy must be a save that
/// reads: when one is missing or is not, nothing is made and the error names it. The list that comes back with the
/// campaign is the copies that failed, always empty.
pub fn branch_campaign(roots: &SaveRoots, source: &Campaign, name: &str, missions: &[String]) -> Result<(Campaign, Vec<String>), SaveError> {
    let made = reserve_campaign(roots, name, source.record.difficulty)?;
    let copy_all = || -> Result<(), SaveError> {
        let to = user_folder(roots, &made)?;
        for m in missions {
            let file = sav_name(m);
            let bytes = find_in_folder(roots, &source.record.folder, &file)
                .and_then(|from| std::fs::read(from).ok())
                .filter(|bytes| SaveFile::parse(bytes).is_ok())
                .ok_or_else(|| SaveError::Bad(format!("could not copy {file}")))?;
            write_atomic(&to.join(&file), &bytes)?;
        }
        publish(roots, &made)
    };
    copy_all().inspect_err(|_| unreserve(roots, &made))?;
    Ok((made, Vec::new()))
}

/// What a delete left
#[derive(Debug, PartialEq, Eq)]
pub enum Deleted {
    Gone,
    /// The install's own copy of the campaign cannot be removed: it is listed still
    StillInInstall,
}

/// Deletes the user data folder's `.cmp` of the campaign and every file of its folder there, then the folder
pub fn delete_campaign(roots: &SaveRoots, c: &Campaign) -> Result<Deleted, SaveError> {
    if !plain_name(&c.stem) {
        return bad("the campaign's file is not a plain name");
    }
    let dir = user_folder(roots, c)?;
    if let Some(cmp) = find_ci(&roots.user, &format!("{}.cmp", c.stem)) {
        std::fs::remove_file(cmp)?;
    }
    if dir.is_dir() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(match roots.find(&format!("{}.cmp", c.stem)) {
        Some(_) => Deleted::StillInInstall,
        None => Deleted::Gone,
    })
}

// ---------------------------------------------------------------------------------------------
// A campaign's folder: one `<mission>.sav` per mission reached

/// The file name of a mission's save: the mission file's name without its extension, plus `.sav`
pub fn sav_name(mission: &str) -> String {
    let stem = mission.rsplit_once('.').map_or(mission, |(s, _)| s);
    format!("{stem}.sav")
}

// A file in the campaign's folder, the user data folder first
fn find_in_folder(roots: &SaveRoots, folder: &str, file: &str) -> Option<PathBuf> {
    roots.places().into_iter().find_map(|d| find_ci(&find_ci(d, folder)?, file))
}

/// The positions in `missions` (the pack's mission list, mission file names) that the campaign
/// has reached: those whose `.sav` is in its folder, ascending
pub fn reached_missions(roots: &SaveRoots, c: &Campaign, missions: &[String]) -> Vec<usize> {
    let mut have = BTreeSet::new();
    for dir in roots.places() {
        if let Some(folder) = find_ci(dir, &c.record.folder) {
            for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                have.insert(e.file_name().to_string_lossy().to_ascii_lowercase());
            }
        }
    }
    (0..missions.len()).filter(|&i| have.contains(&sav_name(&missions[i]).to_ascii_lowercase())).collect()
}

/// Whether the campaign's record is the install's own (its `save/` folder's), not one the player
/// made: the user data folder has no `.cmp` of its name to hide it
pub fn is_shipped(roots: &SaveRoots, c: &Campaign) -> bool {
    let file = format!("{}.cmp", c.stem);
    find_ci(&roots.user, &file).is_none() && roots.install.as_deref().is_some_and(|d| find_ci(d, &file).is_some())
}

/// What the picked MISSIONS row lets the campaign's buttons do
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    /// RESUME
    pub resume: bool,
    /// BRANCH and VIEW RESULTS
    pub older: bool,
    /// PRACTICE
    pub practice: bool,
    /// LONE WOLF and TERRORIST HUNT (whether the game shows them at all is the screen's to say)
    pub lone_wolf_hunt: bool,
}

/// The buttons the picked row of a campaign's reached missions allows: `row` counted from 0 among the
/// `rows` reached, `total` the pack's campaign missions. The newest row of an unfinished campaign can
/// only be resumed; an older row, or the campaign's last mission, can be branched from, viewed,
/// played alone or hunted, and practised unless `practice_off`; only the last mission is resumed.
pub fn rights(row: usize, rows: usize, total: usize, practice_off: bool) -> Rights {
    if rows == 0 {
        return Rights::default();
    }
    let i = row + 1;
    if i == rows && rows < total {
        Rights { resume: true, ..Rights::default() }
    } else {
        Rights { resume: i == total, older: true, practice: !practice_off, lone_wolf_hunt: true }
    }
}

/// The newest mission reached: the highest position in the list
pub fn newest_reached(reached: &[usize]) -> Option<usize> {
    reached.iter().copied().max()
}

/// Reads one mission's save of the campaign
/// Reads one mission's save of the campaign: refused when the file says it is another mission's
pub fn read_sav(roots: &SaveRoots, c: &Campaign, mission: &str) -> Result<SaveFile, SaveError> {
    if !plain_name(&c.record.folder) {
        return bad("the campaign's folder is not a plain name");
    }
    let path = find_in_folder(roots, &c.record.folder, &sav_name(mission)).ok_or_else(|| SaveError::Bad("no save for this mission".into()))?;
    let file = SaveFile::parse(&std::fs::read(path)?)?;
    if !sav_name(&file.mission).eq_ignore_ascii_case(&sav_name(mission)) {
        return Err(SaveError::Bad(format!("the save is of {}, not {mission}", file.mission)));
    }
    Ok(file)
}

/// Writes one mission's save into the campaign's folder in the user data folder
pub fn write_sav(roots: &SaveRoots, c: &Campaign, mission: &str, save: &SaveFile) -> Result<(), SaveError> {
    let path = user_folder(roots, c)?.join(sav_name(mission));
    Ok(write_atomic(&path, &save.to_bytes()?)?)
}

/// Takes one mission's save out of the campaign's folder in the user data folder (a save written and then undone)
pub fn remove_sav(roots: &SaveRoots, c: &Campaign, mission: &str) -> Result<(), SaveError> {
    Ok(std::fs::remove_file(user_folder(roots, c)?.join(sav_name(mission)))?)
}

/// The operatives a campaign mission's roster has tired, for a game started as `start`: the roster of the mission's own
/// save, for the start `campaign:at:PACK:FOLDER:MISSION`. None for a practice and every other start, or without the save
pub fn tired_at_start(install_root: &Path, user_dir: &Path, start: &str) -> Vec<String> {
    let parts: Vec<&str> = start.split(':').collect();
    let ["campaign", "at", pack, folder, mission] = parts[..] else { return Vec::new() };
    let roots = SaveRoots::for_pack(install_root, pack, user_dir);
    let campaign = list_campaigns(&roots).into_iter().find(|c| c.record.folder.eq_ignore_ascii_case(folder));
    let save = campaign.and_then(|c| read_sav(&roots, &c, mission).ok());
    save.map_or_else(Vec::new, |s| s.roster.into_iter().filter(|e| e.fatigued).map(|e| e.name).collect())
}

// ---------------------------------------------------------------------------------------------
// The save file, `<mission>.sav`

/// One roster entry's saved state. A field the notes give by its place only keeps its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterEntry {
    /// The operative's actor file (`Arnavisc.act`)
    pub name: String,
    /// 0 healthy, 1 wounded, 2 incapacitated, 3 dead
    pub health: u32,
    pub wound: u32,
    /// Carried and written back as it is; the weeks rule and the results step change it
    pub carry_a: u32,
    pub fatigued: bool,
    /// Carried and written back as it is
    pub carry_b: u8,
    pub went_last: bool,
    pub available: bool,
}

// The chunk ids, in file order; each chunk is `u32 id, u32 byte length, body`
const CHUNK_HEADER: u32 = 0;
const CHUNK_ROSTER: u32 = 1;
const CHUNK_RESULTS: u32 = 2;

// Reads little-endian values from a byte slice
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], SaveError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or_else(|| SaveError::Bad("the file ends early".into()))?;
        let got = &self.bytes[self.at..end];
        self.at = end;
        Ok(got)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], SaveError> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    fn u32(&mut self) -> Result<u32, SaveError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u8(&mut self) -> Result<u8, SaveError> {
        Ok(self.array::<1>()?[0])
    }

    // A string: its length counting the closing NUL, then the bytes and the NUL. One byte one
    // character (Latin-1), so the bytes come back as they were.
    fn string(&mut self) -> Result<String, SaveError> {
        let len = self.u32()? as usize;
        let raw = self.take(len)?;
        let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
        Ok(raw.iter().map(|&b| b as char).collect())
    }

    fn rest(&mut self) -> &'a [u8] {
        let r = &self.bytes[self.at..];
        self.at = self.bytes.len();
        r
    }

    fn end(&self) -> Result<(), SaveError> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            bad("there is more in the file than its parts")
        }
    }
}

fn put_string(out: &mut Vec<u8>, s: &str) {
    out.extend((s.chars().count() as u32 + 1).to_le_bytes());
    out.extend(s.chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')));
    out.push(0);
}

/// What a `.sav` holds, in three chunks
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFile {
    /// The mission file name (`CL01.MIS`)
    pub mission: String,
    /// The campaign file name (`camp0003.cmp`)
    pub campaign_file: String,
    /// The roster's second count, carried as it is
    pub roster_second: u32,
    pub roster: Vec<RosterEntry>,
    /// The mission's results, bytes as saved, when the file has them
    pub results: Option<Vec<u8>>,
}

impl SaveFile {
    pub fn parse(bytes: &[u8]) -> Result<SaveFile, SaveError> {
        let mut file = Reader { bytes, at: 0 };
        let mut chunk = |want: u32| -> Result<Reader<'_>, SaveError> {
            if file.u32()? != want {
                return bad("the chunks are not in order");
            }
            let len = file.u32()? as usize;
            Ok(Reader { bytes: file.take(len)?, at: 0 })
        };
        let mut c0 = chunk(CHUNK_HEADER)?;
        let mission = c0.string()?;
        let campaign_file = c0.string()?;
        c0.end()?;
        let mut c1 = chunk(CHUNK_ROSTER)?;
        let count = c1.u32()?;
        let roster_second = c1.u32()?;
        let mut roster = Vec::new();
        for _ in 0..count {
            roster.push(RosterEntry {
                name: c1.string()?,
                health: c1.u32()?,
                wound: c1.u32()?,
                carry_a: c1.u32()?,
                fatigued: c1.u8()? != 0,
                carry_b: c1.u8()?,
                went_last: c1.u8()? != 0,
                available: c1.u8()? != 0,
            });
        }
        c1.end()?;
        let mut c2 = chunk(CHUNK_RESULTS)?;
        let results = (c2.u8()? == 1).then(|| c2.rest().to_vec());
        if results.is_none() {
            c2.end()?;
        }
        file.end()?;
        Ok(SaveFile { mission, campaign_file, roster_second, roster, results })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, SaveError> {
        let mut out = Vec::new();
        let mut chunk = |id: u32, body: Vec<u8>| {
            out.extend(id.to_le_bytes());
            out.extend((body.len() as u32).to_le_bytes());
            out.extend(body);
        };
        let mut c0 = Vec::new();
        put_string(&mut c0, &self.mission);
        put_string(&mut c0, &self.campaign_file);
        chunk(CHUNK_HEADER, c0);
        let mut c1 = Vec::new();
        c1.extend((self.roster.len() as u32).to_le_bytes());
        c1.extend(self.roster_second.to_le_bytes());
        for e in &self.roster {
            put_string(&mut c1, &e.name);
            for v in [e.health, e.wound, e.carry_a] {
                c1.extend(v.to_le_bytes());
            }
            c1.extend([u8::from(e.fatigued), e.carry_b, u8::from(e.went_last), u8::from(e.available)]);
        }
        chunk(CHUNK_ROSTER, c1);
        let mut c2 = vec![u8::from(self.results.is_some())];
        c2.extend(self.results.iter().flatten());
        chunk(CHUNK_RESULTS, c2);
        Ok(out)
    }
}

/// One member of a saved mission's results
#[derive(Clone, Debug, PartialEq)]
pub struct ResultMember {
    /// The actor file's name (`First Last`), the face's bitmap file name, the designation
    pub name: String,
    pub face: String,
    pub designation: String,
    pub byte_24: u8,
    /// 0 healthy, 1 wounded, 2 incapacitated, 3 dead
    pub health: u32,
    pub wounds: u32,
    pub fired: u32,
    pub taken: u32,
    pub hit_percent: f32,
    pub kills: u32,
    pub word_44: u32,
    pub byte_48: u8,
    pub byte_49: u8,
    pub fatigued: bool,
    pub team: u32,
    pub word_5c: u32,
}

/// One objective of a saved mission's results
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultObjective {
    pub reason: String,
    pub text: String,
    pub state: u32,
    pub kind: u32,
}

/// A mission's results as chunk 2 of a save holds them (after its flag byte). The members' leg wounds are
/// not in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Results {
    pub won: bool,
    pub aborted: bool,
    pub elapsed: f32,
    pub word_8: u32,
    pub members: Vec<ResultMember>,
    pub objectives: Vec<ResultObjective>,
}

impl Results {
    /// Reads the bytes `SaveFile::results` keeps; the record must end where they do
    pub fn parse(bytes: &[u8]) -> Result<Results, SaveError> {
        let mut r = Reader { bytes, at: 0 };
        let won = r.u8()? != 0;
        let aborted = r.u8()? != 0;
        let elapsed = f32::from_bits(r.u32()?);
        let word_8 = r.u32()?;
        let mut members = Vec::new();
        for _ in 0..r.u32()? {
            members.push(ResultMember {
                name: r.string()?,
                face: r.string()?,
                designation: r.string()?,
                byte_24: r.u8()?,
                health: r.u32()?,
                wounds: r.u32()?,
                fired: r.u32()?,
                taken: r.u32()?,
                hit_percent: f32::from_bits(r.u32()?),
                kills: r.u32()?,
                word_44: r.u32()?,
                byte_48: r.u8()?,
                byte_49: r.u8()?,
                fatigued: r.u8()? != 0,
                team: r.u32()?,
                word_5c: r.u32()?,
            });
        }
        let mut objectives = Vec::new();
        for _ in 0..r.u32()? {
            objectives.push(ResultObjective { reason: r.string()?, text: r.string()?, state: r.u32()?, kind: r.u32()? });
        }
        r.end()?;
        Ok(Results { won, aborted, elapsed, word_8, members, objectives })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![u8::from(self.won), u8::from(self.aborted)];
        out.extend(self.elapsed.to_bits().to_le_bytes());
        out.extend(self.word_8.to_le_bytes());
        out.extend((self.members.len() as u32).to_le_bytes());
        for m in &self.members {
            for s in [&m.name, &m.face, &m.designation] {
                put_string(&mut out, s);
            }
            out.push(m.byte_24);
            for v in [m.health, m.wounds, m.fired, m.taken] {
                out.extend(v.to_le_bytes());
            }
            out.extend(m.hit_percent.to_bits().to_le_bytes());
            out.extend(m.kills.to_le_bytes());
            out.extend(m.word_44.to_le_bytes());
            out.extend([m.byte_48, m.byte_49, u8::from(m.fatigued)]);
            out.extend(m.team.to_le_bytes());
            out.extend(m.word_5c.to_le_bytes());
        }
        out.extend((self.objectives.len() as u32).to_le_bytes());
        for o in &self.objectives {
            put_string(&mut out, &o.reason);
            put_string(&mut out, &o.text);
            out.extend(o.state.to_le_bytes());
            out.extend(o.kind.to_le_bytes());
        }
        out
    }
}

impl RosterEntry {
    /// A new campaign's start: healthy, no wound, not fatigued, nobody available
    pub fn reset_for_new(&mut self) {
        self.health = HEALTHY;
        self.wound = 0;
        self.carry_a = 0;
        self.fatigued = false;
        self.available = false;
    }

    /// A member's result written into the entry after a won mission
    pub fn add_result(&mut self, health: u32, wound: u32, carry: u32) {
        self.health = health;
        self.wound += wound;
        self.carry_a += carry;
        self.went_last = true;
    }
}

/// The weeks-since-last-mission rule at planning entry. `weeks` is the mission's "Number of
/// weeks since last mission", `reserve` whether the entry is a reserve, `stamina` the operative's
/// stamina rating (the sixth of the roster's ratings).
pub fn heal(entry: &mut RosterEntry, weeks: i32, reserve: bool, stamina: i32) {
    if weeks > 0 {
        entry.fatigued = false;
    }
    if reserve {
        entry.wound = 0;
        entry.carry_a = 0;
        entry.health = HEALTHY;
    } else if entry.wound > 0 && weeks > 0 && entry.health != DEAD {
        let wound = i64::from(entry.wound) - i64::from(weeks);
        entry.carry_a = (f64::from(entry.carry_a) - f64::from(weeks) * 0.5).trunc().max(0.0) as u32;
        if wound <= 0 {
            entry.wound = 0;
            entry.health = HEALTHY;
        } else {
            entry.wound = wound as u32;
            if i64::from(entry.wound) < i64::from(stamina) / 10 {
                entry.health = WOUNDED;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_row_of_an_unfinished_campaign_only_resumes() {
        // Two of three missions reached, the second row picked
        assert_eq!(rights(1, 2, 3, false), Rights { resume: true, older: false, practice: false, lone_wolf_hunt: false });
        // A campaign that reached nothing has no row to act on
        assert_eq!(rights(0, 0, 3, false), Rights::default());
    }

    #[test]
    fn an_older_row_offers_the_five_choices() {
        // BRANCH and VIEW RESULTS (older), PRACTICE, LONE WOLF and TERRORIST HUNT; not RESUME
        assert_eq!(rights(0, 2, 3, false), Rights { resume: false, older: true, practice: true, lone_wolf_hunt: true });
        // The flag that turns PRACTICE off leaves the other four
        assert_eq!(rights(0, 2, 3, true), Rights { resume: false, older: true, practice: false, lone_wolf_hunt: true });
    }

    #[test]
    fn a_finished_campaign_resumes_its_last_mission() {
        // Every mission reached: the last row resumes and has the five choices too
        assert_eq!(rights(2, 3, 3, false), Rights { resume: true, older: true, practice: true, lone_wolf_hunt: true });
        // And every older row has its five choices
        for row in 0..2 {
            assert_eq!(rights(row, 3, 3, false), Rights { resume: false, older: true, practice: true, lone_wolf_hunt: true });
        }
    }

    #[test]
    fn saves_kept_under_the_old_dot_key_are_taken_into_the_installs_own_folder() {
        let install = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        // A campaign the game saved while it named its install "."
        let old = user.path().join("saves").join("_").join("Pack");
        std::fs::create_dir_all(old.join("camp0003")).unwrap();
        std::fs::write(old.join("camp0003.cmp"), "x").unwrap();
        std::fs::write(old.join("camp0003").join("cl03.sav"), "y").unwrap();
        let r = SaveRoots::for_pack_in(install.path(), "Pack", user.path(), install.path());
        assert_eq!(r.user, user.path().join("saves").join(crate::datapath::install_key(install.path())).join("Pack"));
        assert!(r.user.join("camp0003.cmp").exists() && r.user.join("camp0003").join("cl03.sav").exists(), "the old folder's saves are in the install's own folder");
        assert!(old.join("camp0003").join("cl03.sav").exists(), "the old folder is kept");
        // Once the install's own folder exists, the old one is not copied again over it
        std::fs::write(old.join("camp0003").join("cl04.sav"), "z").unwrap();
        let r = SaveRoots::for_pack_in(install.path(), "Pack", user.path(), install.path());
        assert!(!r.user.join("camp0003").join("cl04.sav").exists());
        // An install the process does not run in takes nothing from the old "." folder
        let other = tempfile::tempdir().unwrap();
        let r = SaveRoots::for_pack_in(other.path(), "Pack", user.path(), install.path());
        assert!(!r.user.join("camp0003.cmp").exists());
    }

    fn roots() -> (tempfile::TempDir, tempfile::TempDir, SaveRoots) {
        let install = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(install.path().join("mods/Pack/save")).unwrap();
        let r = SaveRoots::for_pack(install.path(), "pack", user.path());
        (install, user, r)
    }

    fn entry(name: &str) -> RosterEntry {
        RosterEntry { name: name.into(), health: 0, wound: 0, carry_a: 0, fatigued: false, carry_b: 1, went_last: false, available: true }
    }

    fn sample() -> SaveFile {
        SaveFile {
            mission: "CL01.MIS".into(),
            campaign_file: "camp0003.cmp".into(),
            roster_second: 30,
            roster: vec![entry("Arnavisc.act"), RosterEntry { health: 2, wound: 5, carry_a: 7, fatigued: true, ..entry("Haider.act") }],
            results: Some(vec![1, 2, 3, 4]),
        }
    }

    #[test]
    fn the_cmp_text_is_read_and_written_as_the_original_has_it() {
        let text = "//-- CAMPAIGN --\r\n\"RAINBOW\"\r\ncamp0001\r\n1\r\n1\r\n0\r\n";
        let r = CampaignRecord::parse(text).unwrap();
        assert_eq!(r, CampaignRecord { name: "RAINBOW".into(), folder: "camp0001".into(), difficulty: 1, flag: true, tail: "0".into() });
        assert_eq!(r.to_text(), text);
        assert!(CampaignRecord::parse("RAINBOW\r\n").is_err());
    }

    #[test]
    fn the_sav_round_trips_and_keeps_its_chunks() {
        let s = sample();
        let bytes = s.to_bytes().unwrap();
        assert_eq!(&bytes[..8], &[0, 0, 0, 0, 30, 0, 0, 0], "chunk 0 starts the file; its length 4+9+4+13 = 30");
        assert_eq!(SaveFile::parse(&bytes).unwrap(), s);
        let none = SaveFile { results: None, ..s };
        assert_eq!(SaveFile::parse(&none.to_bytes().unwrap()).unwrap(), none);
        assert!(SaveFile::parse(&bytes[..bytes.len() - 1]).is_err(), "cut short is refused");
    }

    #[test]
    fn names_are_checked_by_the_rule() {
        assert!(name_ok("Alpha") && name_ok("7") && name_ok("a 1"));
        assert!(!name_ok("") && !name_ok("  ") && !name_ok("-+-"));
    }

    #[test]
    fn a_new_campaign_takes_the_first_free_number_and_lists_by_name() {
        let (install, _user, r) = roots();
        // The install has camp0000 already
        std::fs::write(install.path().join("mods/Pack/save/camp0000.cmp"), "//-- CAMPAIGN --\r\n\"ZULU\"\r\ncamp0000\r\n0\r\n1\r\n0\r\n").unwrap();
        let a = new_campaign(&r, "alpha", 2).unwrap();
        assert_eq!(a.stem, "camp0001");
        assert!(r.user.join("camp0001").is_dir() && r.user.join("camp0001.cmp").is_file());
        assert!(matches!(new_campaign(&r, "ALPHA", 0), Err(SaveError::NameTaken)));
        assert!(matches!(new_campaign(&r, "!!", 0), Err(SaveError::NameRefused)));
        let names: Vec<String> = list_campaigns(&r).iter().map(|c| c.record.name.clone()).collect();
        assert_eq!(names, ["ZULU", "alpha"], "byte order: upper case first");
        let words = ["RECRUIT", "VETERAN", "ELITE"];
        assert_eq!(list_row(&a, words), "[E] alpha");
    }

    #[test]
    fn sixty_four_campaigns_is_the_limit() {
        let (_i, _u, r) = roots();
        for n in 0..64 {
            new_campaign(&r, &format!("c{n}"), 0).unwrap();
        }
        assert!(matches!(new_campaign(&r, "one more", 0), Err(SaveError::NoFreeNumber)));
        assert_eq!(list_campaigns(&r).len(), 64);
    }

    // The start of a campaign mission names its pack, folder and mission; a practice and every other start name no save
    #[test]
    fn the_tired_operatives_are_those_the_missions_save_marks() {
        let (install, user, r) = roots();
        let c = new_campaign(&r, "main", 1).unwrap();
        write_sav(&r, &c, "CL01.MIS", &sample()).unwrap();
        let tired = |start: String| tired_at_start(install.path(), user.path(), &start);
        assert_eq!(tired(format!("campaign:at:pack:{}:cl01.mis", c.stem)), ["Haider.act"]);
        for start in [format!("campaign:at:pack:{}", c.stem), format!("campaign:at:pack:{}:CL02.MIS", c.stem), "campaign:at:pack:camp0042:CL01.MIS".to_string(), "custom_mission:2:1:0:20".to_string()] {
            assert!(tired(start.clone()).is_empty(), "{start}");
        }
    }

    #[test]
    fn missions_are_reached_when_their_sav_exists_and_a_branch_copies_up_to_one() {
        let (install, _user, r) = roots();
        let missions: Vec<String> = ["CL01.MIS", "CL02.MIS", "CL03.MIS"].iter().map(|s| s.to_string()).collect();
        let c = new_campaign(&r, "main", 1).unwrap();
        assert!(reached_missions(&r, &c, &missions).is_empty());
        for m in &missions[..2] {
            write_sav(&r, &c, m, &SaveFile { mission: m.clone(), ..sample() }).unwrap();
        }
        assert_eq!(reached_missions(&r, &c, &missions), [0, 1]);
        assert_eq!(newest_reached(&[0, 1]), Some(1));
        assert_eq!(read_sav(&r, &c, "cl02.mis").unwrap(), SaveFile { mission: "CL02.MIS".into(), ..sample() }, "any case");
        // A branch up to the first mission
        let (b, failed) = branch_campaign(&r, &c, "side", &missions[..1]).unwrap();
        assert!(failed.is_empty());
        assert_eq!(b.record.difficulty, 1);
        assert_eq!(reached_missions(&r, &b, &missions), [0]);
        // Up to a mission that was never reached: the copy fails and nothing is made
        assert!(branch_campaign(&r, &c, "side2", &missions).is_err());
        // Delete
        assert_eq!(delete_campaign(&r, &b).unwrap(), Deleted::Gone);
        assert!(!r.user.join(&b.stem).exists() && !r.user.join(format!("{}.cmp", b.stem)).exists());
        assert!(install.path().join("mods/Pack/save").read_dir().unwrap().next().is_none(), "the install is never written");
    }

    #[test]
    fn an_install_campaign_is_listed_and_played_on_in_our_folder() {
        let (install, _user, r) = roots();
        let save = install.path().join("mods/Pack/save");
        std::fs::create_dir_all(save.join("CAMP0000")).unwrap();
        std::fs::write(save.join("camp0000.cmp"), "//-- CAMPAIGN --\r\n\"OLD\"\r\ncamp0000\r\n0\r\n1\r\n0\r\n").unwrap();
        std::fs::write(save.join("CAMP0000").join("cl01.SAV"), sample().to_bytes().unwrap()).unwrap();
        let missions = vec!["CL01.MIS".to_string(), "CL02.MIS".to_string()];
        let c = &list_campaigns(&r)[0];
        assert_eq!(reached_missions(&r, c, &missions), [0], "found in any case");
        let mut next = sample();
        next.mission = "CL02.MIS".into();
        write_sav(&r, c, "CL02.MIS", &next).unwrap();
        assert_eq!(reached_missions(&r, c, &missions), [0, 1]);
        assert!(!save.join("camp0000").join("CL02.sav").exists());
        assert_eq!(delete_campaign(&r, c).unwrap(), Deleted::StillInInstall);
    }

    #[test]
    fn the_weeks_rule_heals_and_never_raises_the_dead() {
        let mut a = RosterEntry { health: 2, wound: 5, carry_a: 4, fatigued: true, ..entry("A.act") };
        heal(&mut a, 2, false, 20);
        assert_eq!((a.wound, a.carry_a, a.fatigued), (3, 3, false));
        assert_eq!(a.health, 2, "still incapacitated while the wound is above the line");
        heal(&mut a, 2, false, 20);
        assert_eq!((a.wound, a.health), (1, WOUNDED), "1 is below 20 / 10");
        let mut b = RosterEntry { health: 2, wound: 3, ..entry("B.act") };
        heal(&mut b, 1, false, 25);
        assert_eq!(b.health, 2, "the line is a whole number: 25 / 10 is 2, and a wound of 2 is not below it");
        heal(&mut a, 3, false, 20);
        assert_eq!((a.wound, a.health, a.carry_a), (0, HEALTHY, 0));
        let mut dead = RosterEntry { health: DEAD, wound: 9, fatigued: true, ..entry("D.act") };
        heal(&mut dead, 4, false, 20);
        assert_eq!((dead.health, dead.wound, dead.fatigued), (DEAD, 9, false));
        let mut r = RosterEntry { health: 1, wound: 9, carry_a: 9, ..entry("R.act") };
        heal(&mut r, 0, true, 20);
        assert_eq!((r.health, r.wound, r.carry_a), (HEALTHY, 0, 0));
        let mut none = RosterEntry { health: 1, wound: 2, fatigued: true, ..entry("N.act") };
        heal(&mut none, 0, false, 20);
        assert_eq!((none.health, none.wound, none.fatigued), (1, 2, true), "no weeks, no change");
    }

    #[test]
    fn a_new_campaign_resets_and_a_result_marks_the_member() {
        let mut e = RosterEntry { health: 3, wound: 4, carry_a: 5, fatigued: true, ..entry("X.act") };
        e.reset_for_new();
        assert_eq!((e.health, e.wound, e.carry_a, e.fatigued, e.available), (0, 0, 0, false, false));
        e.add_result(1, 2, 3);
        assert_eq!((e.health, e.wound, e.carry_a, e.went_last), (1, 2, 3, true));
    }

    #[test]
    fn results_are_read_and_written_back_byte_for_byte() {
        let r = Results {
            won: true,
            aborted: false,
            elapsed: 114.25,
            word_8: 0,
            members: vec![ResultMember { name: "Al Ace".into(), face: "ace.bmp".into(), designation: "[ No Designation ]".into(), byte_24: 250, health: 1, wounds: 2, fired: 7, taken: 1, hit_percent: 42.5, kills: 3, word_44: 0, byte_48: 0, byte_49: 0, fatigued: true, team: 1, word_5c: u32::MAX }],
            objectives: vec![ResultObjective { reason: String::new(), text: "Rescue".into(), state: 1, kind: 1 }],
        };
        let bytes = r.to_bytes();
        assert_eq!(Results::parse(&bytes).unwrap(), r);
        assert!(Results::parse(&bytes[..bytes.len() - 1]).is_err());
        let mut more = bytes.clone();
        more.push(0);
        assert!(Results::parse(&more).is_err(), "it ends where the chunk does");
    }

    fn cmp_text(name: &str, folder: &str) -> String {
        format!("//-- CAMPAIGN --\r\n\"{name}\"\r\n{folder}\r\n0\r\n1\r\n0\r\n")
    }

    fn save_of(mission: &str) -> SaveFile {
        SaveFile { mission: mission.to_ascii_uppercase(), ..sample() }
    }

    #[test]
    fn a_record_whose_folder_leaves_the_save_area_is_not_listed() {
        let (_install, user, r) = roots();
        std::fs::create_dir_all(&r.user).unwrap();
        let outside = user.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.sav"), b"keep").unwrap();
        for (stem, folder) in [("camp0001", outside.display().to_string()), ("camp0002", "../../outside".to_string()), ("camp0003", "a/b".to_string()), ("camp0004", "..".to_string()), ("camp0005", "a:b".to_string())] {
            std::fs::write(r.user.join(format!("{stem}.cmp")), cmp_text(stem, &folder)).unwrap();
        }
        assert!(list_campaigns(&r).is_empty(), "{:?}", list_campaigns(&r));
        // A record built by hand with such a folder is refused by every write and the delete
        let bad = Campaign { stem: "camp0002".into(), record: CampaignRecord { name: "X".into(), folder: "../../outside".into(), difficulty: 0, flag: true, tail: "0".into() } };
        assert!(write_sav(&r, &bad, "CL01.MIS", &save_of("CL01.MIS")).is_err());
        assert!(delete_campaign(&r, &bad).is_err());
        assert!(outside.join("keep.sav").is_file(), "nothing outside the save area changes");
    }

    #[test]
    #[cfg(unix)]
    fn a_campaign_folder_that_is_a_link_is_never_written_through() {
        let (_install, user, r) = roots();
        let target = user.path().join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        let c = new_campaign(&r, "LINKED", 0).unwrap();
        std::fs::remove_dir(r.user.join(&c.record.folder)).unwrap();
        std::os::unix::fs::symlink(&target, r.user.join(&c.record.folder)).unwrap();
        assert!(write_sav(&r, &c, "CL01.MIS", &save_of("CL01.MIS")).is_err());
        assert!(std::fs::read_dir(&target).unwrap().next().is_none(), "nothing is written through the link");
        std::fs::write(target.join("keep"), b"k").unwrap();
        let _ = delete_campaign(&r, &c);
        assert!(target.join("keep").is_file(), "a delete never empties the link's target");
    }

    #[test]
    fn two_records_naming_one_folder_are_not_both_listed() {
        let (_install, _user, r) = roots();
        let c = new_campaign(&r, "MAIN", 0).unwrap();
        // A copy of MAIN's record under another file name, its folder still MAIN's
        std::fs::write(r.user.join("camp0007.cmp"), cmp_text("COPY", &c.record.folder)).unwrap();
        let listed: Vec<String> = list_campaigns(&r).iter().map(|k| k.stem.clone()).collect();
        assert_eq!(listed, [c.stem.clone()], "the folder's own record only");
        // Two copies, neither the folder's own: neither is listed
        std::fs::write(r.user.join("camp0008.cmp"), cmp_text("ONE", "camp0040")).unwrap();
        std::fs::write(r.user.join("camp0009.cmp"), cmp_text("TWO", "camp0040")).unwrap();
        assert!(list_campaigns(&r).iter().all(|k| k.record.folder != "camp0040"));
    }

    #[test]
    fn a_new_campaign_never_takes_a_folder_that_is_there_already() {
        let (_install, _user, r) = roots();
        // camp0000's folder is left over (its record gone), with a save in it
        std::fs::create_dir_all(r.user.join("camp0000")).unwrap();
        std::fs::write(r.user.join("camp0000").join("CL01.sav"), b"orphan").unwrap();
        let c = new_campaign(&r, "FRESH", 0).unwrap();
        assert_eq!(c.stem, "camp0001");
        assert_eq!(std::fs::read(r.user.join("camp0000").join("CL01.sav")).unwrap(), b"orphan");
    }

    #[test]
    fn a_new_campaign_is_listed_only_once_its_first_save_is_written() {
        let (_install, _user, r) = roots();
        // The first save cannot be written: a folder stands where the file goes
        let failed = new_campaign_starting(&r, "FIRST", 0, "CL01.MIS", |cmp| {
            std::fs::create_dir_all(r.user.join("camp0000").join("CL01.sav")).unwrap();
            SaveFile { campaign_file: cmp.to_string(), ..save_of("CL01.MIS") }
        });
        assert!(failed.is_err());
        assert!(list_campaigns(&r).is_empty(), "no record of a campaign with no save");
        assert!(!r.user.join("camp0000.cmp").exists());
        // The same name can be used again, and the made one is whole
        let c = new_campaign_starting(&r, "FIRST", 0, "CL01.MIS", |cmp| SaveFile { campaign_file: cmp.to_string(), ..save_of("CL01.MIS") }).unwrap();
        assert_eq!(read_sav(&r, &c, "CL01.MIS").unwrap().campaign_file, format!("{}.cmp", c.stem));
        assert_eq!(list_campaigns(&r).len(), 1);
    }

    #[test]
    fn a_branch_with_a_save_it_cannot_copy_makes_nothing() {
        let (_install, _user, r) = roots();
        let missions: Vec<String> = ["CL01.MIS", "CL02.MIS"].iter().map(|s| s.to_string()).collect();
        let c = new_campaign(&r, "MAIN", 1).unwrap();
        write_sav(&r, &c, "CL01.MIS", &save_of("CL01.MIS")).unwrap();
        // CL02's save is there but is not a save
        std::fs::write(r.user.join(&c.record.folder).join("CL02.sav"), b"not a save").unwrap();
        assert!(branch_campaign(&r, &c, "SIDE", &missions).is_err());
        assert_eq!(list_campaigns(&r).len(), 1, "no branch is listed");
        assert!(!r.user.join("camp0001").exists(), "and no folder is left");
        // A missing save the same
        assert!(branch_campaign(&r, &c, "SIDE", &[missions[0].clone(), "CL03.MIS".to_string()]).is_err());
        assert_eq!(list_campaigns(&r).len(), 1);
        // A whole branch copies parseable saves
        let (b, failed) = branch_campaign(&r, &c, "SIDE", &missions[..1]).unwrap();
        assert!(failed.is_empty());
        assert_eq!(read_sav(&r, &b, "CL01.MIS").unwrap(), save_of("CL01.MIS"));
    }

    #[test]
    fn a_save_of_another_mission_is_refused() {
        let (_install, _user, r) = roots();
        let c = new_campaign(&r, "MAIN", 1).unwrap();
        // CL01's save put in CL02's place
        std::fs::write(r.user.join(&c.record.folder).join("CL02.sav"), save_of("CL01.MIS").to_bytes().unwrap()).unwrap();
        assert!(read_sav(&r, &c, "CL02.MIS").is_err());
        write_sav(&r, &c, "CL01.MIS", &save_of("CL01.MIS")).unwrap();
        assert!(read_sav(&r, &c, "cl01.mis").is_ok(), "its own, in any case");
    }

    // The install's own campaigns, when this machine has them: each file read and written back
    // byte for byte
    #[test]
    fn the_installs_own_files_round_trip_byte_for_byte() {
        let Some(root) = std::env::var_os("RR_BO_INSTALL").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("rr-bo-install"))) else { return };
        let mods = root.join("mods");
        let (mut cmps, mut savs, mut results) = (0, 0, 0);
        for pack in std::fs::read_dir(&mods).into_iter().flatten().flatten() {
            let save = pack.path().join("save");
            for e in std::fs::read_dir(&save).into_iter().flatten().flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "cmp") {
                    let bytes = std::fs::read(&p).unwrap();
                    let r = CampaignRecord::parse(&String::from_utf8_lossy(&bytes)).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                    assert_eq!(r.to_text().as_bytes(), &bytes[..], "{}", p.display());
                    cmps += 1;
                } else if p.is_dir() {
                    for s in std::fs::read_dir(&p).into_iter().flatten().flatten() {
                        let bytes = std::fs::read(s.path()).unwrap();
                        let f = SaveFile::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", s.path().display()));
                        assert_eq!(f.to_bytes().unwrap(), bytes, "{}", s.path().display());
                        if let Some(raw) = &f.results {
                            let r = Results::parse(raw).unwrap_or_else(|e| panic!("results of {}: {e}", s.path().display()));
                            assert_eq!(&r.to_bytes(), raw, "results of {}", s.path().display());
                            results += 1;
                        }
                        savs += 1;
                    }
                }
            }
        }
        eprintln!("round trip: {cmps} .cmp and {savs} .sav files ({results} with results) under {}", mods.display());
    }
}
