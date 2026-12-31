//! The music. Black Ops plays Rogue Spear's CD audio, ripped to `trackNN.ogg` (the original
//! game plays them through the CD player; the Black Ops wrapper reads the OGGs in their place),
//! in a `music` folder next to `data`, and its own action music, `data/sound/music/trackNN.wav`.
//!
//! No mission, plan, map or text file names a track: the game's own code picks them, from a
//! table of track numbers in its built-in settings (the CD's first track is data, so the
//! settings' track 1 is the CD's track 2). This is what it plays, from a study of the game:
//! - the main menu: track 2, over and over;
//! - planning and the loading screen: one of tracks 9 to 14, over and over, which stops when
//!   the mission has loaded;
//! - the mission itself: no CD track. Whenever no music plays a clock runs, and after 30 to 60 s
//!   (half that with a terrorist within 5 m of the man you play) one of `track11.wav` to
//!   `track15.wav` plays once; every seventh is one of `track16.wav` to `track20.wav`. A short
//!   sting (`track31.wav` to `track33.wav`, once) cuts it when the player's own operative is
//!   incapacitated or killed. Nothing else starts music: not a fight, a contact, a terrorist,
//!   a hostage or a teammate going down;
//! - the debrief: track 5 when the mission is won, track 4 when it is lost, once; a mission's
//!   track still playing is cut.
//!
//! The `music_mission` setting's `plus` plays the CD through a mission, one track after another,
//! in place of the mission's own tracks, from one of the two tracks the original keeps for its
//! game (7 and 8), picked by the map's name or by an optional `music.txt` in the music folder
//! (`cl01 7` or `cl01 track07`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A track of music: its number and its file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub number: u32,
    pub path: PathBuf,
}

/// One of planning's tracks by chance, which planning and a mission's load each take
pub fn planning_track(seed: &mut u64) -> u32 {
    PLANNING_TRACKS[((crate::util::next_rng(seed) >> 32) % PLANNING_TRACKS.len() as u64) as usize]
}

/// The track a mission's load plays, over and over; none when the folder has not the one picked
pub fn load_track<'a>(tracks: &'a [Track], seed: &mut u64) -> Option<&'a Track> {
    let number = planning_track(seed);
    tracks.iter().find(|t| t.number == number)
}

/// The main menu's track, played over and over
pub const MENU_TRACK: u32 = 2;
/// The debrief's track when the mission is won, played once
pub const WON_TRACK: u32 = 5;
/// The debrief's track when the mission is lost, played once
pub const LOST_TRACK: u32 = 4;
/// The debrief's track when the mission is won and nobody is incapacitated or dead
pub const WON_CLEAN_TRACK: u32 = 3;
/// The tracks of planning and the loading screen, one of them over and over
pub const PLANNING_TRACKS: [u32; 6] = [9, 10, 11, 12, 13, 14];
/// The two tracks the original keeps for its game (it plays one to try the music setting)
pub const GAME_TRACKS: [u32; 2] = [7, 8];
/// The stings of the player going down: `trackNN.wav`, one of them once. The folder's WAVs
/// 34 to 38 are never asked for by the original's code
pub const ACTION_TRACKS: [u32; 3] = [31, 32, 33];
/// The least time from one piece of action music to the next, in seconds: the original lets
/// the same music in again only 10 seconds after it last chose
pub const ACTION_GAP: f32 = 10.0;

/// What plays in a mission (`music_mission`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionMusic {
    /// The original: a track now and then, a sting when the player goes down
    Par,
    /// The CD as well, one track after another
    Plus,
}

/// The names of the `music_mission` setting's values, in order
pub const MISSION_MUSIC_NAMES: [&str; 2] = ["original", "soundtrack"];

impl MissionMusic {
    pub fn from_index(i: usize) -> MissionMusic {
        if i == 1 { MissionMusic::Plus } else { MissionMusic::Par }
    }
}

/// How a mission ended, for the music of its debrief
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Won, with someone incapacitated or dead
    Won,
    /// Won with nobody incapacitated or dead
    WonClean,
    Lost,
}

/// The track the debrief plays, once
pub fn end_track(end: End) -> u32 {
    match end {
        End::Won => WON_TRACK,
        End::WonClean => WON_CLEAN_TRACK,
        End::Lost => LOST_TRACK,
    }
}

/// `trackNN.ogg` or `trackNN.wav` (any case): the number, and whether it is an OGG
fn track_name(file: &str) -> Option<(u32, bool)> {
    let lower = file.to_ascii_lowercase();
    let (stem, ext) = lower.rsplit_once('.')?;
    let ogg = match ext {
        "ogg" => true,
        "wav" => false,
        _ => return None,
    };
    Some((stem.strip_prefix("track")?.parse().ok()?, ogg))
}

/// The tracks in a folder, by number; where a number is both an OGG and a WAV the OGG is the one
pub fn scan(dir: &Path) -> Vec<Track> {
    let mut found: HashMap<u32, (bool, PathBuf)> = HashMap::new();
    // The first folder of the search path to have a track number keeps it, but an OGG beats a WAV
    for path in crate::gamedata::files(dir) {
        let Some((number, ogg)) = path.file_name().and_then(|n| track_name(&n.to_string_lossy())) else { continue };
        if found.get(&number).is_none_or(|(had_ogg, _)| ogg && !had_ogg) {
            found.insert(number, (ogg, path));
        }
    }
    let mut tracks: Vec<Track> = found.into_iter().map(|(number, (_, path))| Track { number, path }).collect();
    tracks.sort_by_key(|t| t.number);
    tracks
}

/// The folders the CD's tracks are looked for in, in order, from the folder the game runs in
pub const CD_FOLDERS: [&str; 2] = ["music", "data/music"];
/// The folder of the action music
pub const ACTION_FOLDER: &str = "data/sound/music";

// A folder under the game's root. The engine's own (the current folder) gives the bare name, so a
// data/ folder is read through the search path with the mods' folders in it
fn under(root: &Path, folder: &str) -> PathBuf {
    if root.as_os_str().is_empty() || root == Path::new(".") { PathBuf::from(folder) } else { root.join(folder) }
}

/// The first of `CD_FOLDERS` (under `root`) that has any tracks, and its tracks
pub fn find_cd(root: &Path) -> Option<(PathBuf, Vec<Track>)> {
    CD_FOLDERS.iter().map(|f| under(root, f)).find_map(|dir| {
        let tracks = scan(&dir);
        (!tracks.is_empty()).then_some((dir, tracks))
    })
}

/// The action music there is under `root`: the `ACTION_TRACKS` of `ACTION_FOLDER`
pub fn find_action(root: &Path) -> Vec<Track> {
    find_action_in(root, &crate::exe_tables::current())
}

/// The mission's own tracks there are under `root`: the `AMBIENT_TRACKS` and `LATE_TRACKS` of `ACTION_FOLDER`,
/// which are Black Ops's (another game's program is not read for its own)
pub fn find_ambient(root: &Path) -> Vec<Track> {
    if !crate::exe_tables::current().plays_ambient() {
        return Vec::new();
    }
    scan(&under(root, ACTION_FOLDER)).into_iter().filter(|t| AMBIENT_TRACKS.contains(&t.number) || LATE_TRACKS.contains(&t.number)).collect()
}

/// `find_action` with the program's tables given
pub fn find_action_in(root: &Path, exe: &crate::exe_tables::ExeTables) -> Vec<Track> {
    // The engine's own folder (the current one) is the search path's data/; another is read as it is
    let wanted = exe.action_tracks();
    scan(&under(root, ACTION_FOLDER)).into_iter().filter(|t| wanted.contains(&t.number)).collect()
}

/// The map's name from its path: `data/map/cl01/cl01.map` is `cl01`
pub fn map_name(map_path: &Path) -> String {
    map_path.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// A `music.txt`: a map's name and its track, a line each (`cl01 7`, `cl01 track07`)
pub fn parse_overrides(text: &str) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("");
        let mut it = line.split_whitespace();
        let (Some(map), Some(track)) = (it.next(), it.next()) else { continue };
        let digits = track.to_ascii_lowercase();
        let digits = digits.trim_start_matches("track");
        let digits = digits.split('.').next().unwrap_or("");
        if let Ok(n) = digits.parse() {
            out.insert(map.to_ascii_lowercase(), n);
        }
    }
    out
}

// FNV-1a: no two runs differ
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// The track the `plus` soundtrack starts a mission with: the one `overrides` names if there is
/// such a track, else one of `GAME_TRACKS` by the map's name (the same each time), else the
/// first track there is that is not the menu's
pub fn plus_first<'a>(map: &str, tracks: &'a [Track], overrides: &HashMap<String, u32>) -> Option<&'a Track> {
    let map = map.to_ascii_lowercase();
    if let Some(t) = overrides.get(&map).and_then(|n| tracks.iter().find(|t| t.number == *n)) {
        return Some(t);
    }
    let game: Vec<&Track> = tracks.iter().filter(|t| GAME_TRACKS.contains(&t.number)).collect();
    if !game.is_empty() {
        return Some(game[(hash(&map) % game.len() as u64) as usize]);
    }
    tracks.iter().find(|t| t.number != MENU_TRACK).or(tracks.first())
}

/// The track the `plus` soundtrack plays after `current` ends: the next on the CD, round to the
/// first after the last, as the original's CD player does when it plays through the disc. The
/// menu's track is passed over, as long as there is another.
pub fn plus_next(current: u32, tracks: &[Track]) -> Option<&Track> {
    let usable: Vec<&Track> = tracks.iter().filter(|t| t.number != MENU_TRACK).collect();
    let usable = if usable.is_empty() { tracks.iter().collect() } else { usable };
    usable.iter().find(|t| t.number > current).or(usable.first()).copied()
}

/// The stings of a mission: which piece plays, and when. A piece plays once when the player's
/// operative goes down, never the one before it, and never sooner than `ACTION_GAP` after the
/// last; he must be up again and go down again for another to play.
#[derive(Clone, Debug, Default)]
pub struct Action {
    last: Option<u32>,
    at: Option<f32>,
    // The player has been seen up since the last piece: the next time he goes down may have one
    spent: bool,
    count: u64,
}

impl Action {
    /// The mission starts again: the first time the player goes down has a sting at once, but not
    /// the piece played last
    pub fn restart(&mut self) {
        self.at = None;
        self.spent = false;
    }

    /// The piece to start now, if any, given whether the player's operative is down (incapacitated
    /// or dead) at `now` seconds and the pieces there are
    pub fn update<'a>(&mut self, down: bool, now: f32, tracks: &'a [Track]) -> Option<&'a Track> {
        if !down {
            self.spent = false;
            return None;
        }
        if self.spent || self.at.is_some_and(|at| now - at < ACTION_GAP) {
            return None;
        }
        let wanted = crate::exe_tables::current().action_tracks();
        let pool: Vec<&Track> = tracks.iter().filter(|t| wanted.contains(&t.number)).collect();
        let fresh: Vec<&Track> = pool.iter().copied().filter(|t| Some(t.number) != self.last).collect();
        let pool = if fresh.is_empty() { pool } else { fresh };
        if pool.is_empty() {
            return None;
        }
        self.count += 1;
        let pick = pool[(hash(&format!("{}:{}", self.count, now.to_bits())) % pool.len() as u64) as usize];
        self.last = Some(pick.number);
        self.at = Some(now);
        self.spent = true;
        Some(pick)
    }
}

/// The tracks a mission plays between its long silences, and those every seventh one is from
pub const AMBIENT_TRACKS: std::ops::RangeInclusive<u32> = 11..=15;
pub const LATE_TRACKS: std::ops::RangeInclusive<u32> = 16..=20;
/// After this many of `AMBIENT_TRACKS` the next is one of `LATE_TRACKS`
pub const AMBIENT_EVERY: u32 = 6;
/// The silence before a track: drawn between these, in seconds
pub const AMBIENT_WAIT: (f32, f32) = (30.0, 60.0);
/// A terrorist this near the man the player plays halves the wait, measured flat
pub const NEAR_REACH: f32 = 500.0;
/// How often that is looked at, in seconds
pub const NEAR_LOOK: f32 = 1.0;

/// Whether any of `terrorists` is within `NEAR_REACH` of the man the player plays, on the level's plan (no
/// height counts); never with no such man. Nothing asks whether they are alive or seen.
pub fn terrorist_near(man: Option<[f32; 3]>, terrorists: impl IntoIterator<Item = [f32; 3]>) -> bool {
    let Some(man) = man else { return false };
    terrorists.into_iter().any(|t| (t[0] - man[0]).powi(2) + (t[2] - man[2]).powi(2) <= NEAR_REACH * NEAR_REACH)
}

/// The clock of a mission's music: it runs while no music plays, and when it passes the wait (half of it with a
/// terrorist near) one track starts
#[derive(Clone, Debug)]
pub struct Ambient {
    seed: u64,
    draws: u64,
    wait: f32,
    waited: f32,
    near: bool,
    // Seconds since `near` was last looked at
    looked: f32,
    // The tracks of `AMBIENT_TRACKS` since the last of `LATE_TRACKS`
    count: u32,
    last: Option<u32>,
}

impl Ambient {
    pub fn new(seed: u64) -> Ambient {
        let mut a = Ambient { seed, draws: 0, wait: 0.0, waited: 0.0, near: false, looked: NEAR_LOOK, count: 0, last: None };
        a.stopped();
        a
    }

    // A number in 0..1, the next of this clock's
    fn draw(&mut self) -> f32 {
        self.draws += 1;
        let mut x = self.seed.wrapping_add(self.draws.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((x ^ (x >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    /// The silence now being waited out (not halved)
    pub fn wait(&self) -> f32 {
        self.wait
    }

    /// The music has stopped (or the mission starts): the clock starts again with a new wait
    pub fn stopped(&mut self) {
        self.waited = 0.0;
        self.wait = AMBIENT_WAIT.0 + (AMBIENT_WAIT.1 - AMBIENT_WAIT.0) * self.draw();
    }

    /// `dt` seconds with no music playing: the track of `tracks` to start now, if any. `near` says whether a
    /// terrorist is near the man the player plays. A number with no file is passed over.
    pub fn update<'a>(&mut self, dt: f32, near: &mut dyn FnMut() -> bool, tracks: &'a [Track]) -> Option<&'a Track> {
        self.looked += dt;
        if self.looked >= NEAR_LOOK {
            self.looked = 0.0;
            self.near = near();
        }
        self.waited += dt;
        if self.waited < if self.near { self.wait / 2.0 } else { self.wait } {
            return None;
        }
        let late = self.count >= AMBIENT_EVERY;
        self.count = if late { 0 } else { self.count + 1 };
        let range = if late { LATE_TRACKS } else { AMBIENT_TRACKS };
        let pool: Vec<&Track> = tracks.iter().filter(|t| range.contains(&t.number)).collect();
        let fresh: Vec<&Track> = pool.iter().copied().filter(|t| Some(t.number) != self.last).collect();
        let pool = if fresh.is_empty() { pool } else { fresh };
        if pool.is_empty() {
            self.stopped();
            return None;
        }
        let pick = pool[((self.draw() * pool.len() as f32) as usize).min(pool.len() - 1)];
        self.last = Some(pick.number);
        self.waited = 0.0;
        Some(pick)
    }
}

/// The volume to play at, from the setting and the master volume
pub fn volume(setting: f32, master: f32) -> f32 {
    setting.clamp(0.0, 1.0) * master.clamp(0.0, 1.0)
}

/// What the music's switches stop of what is playing: (the CD track, the action music). ACTION MUSIC
/// off (`on`) stops nothing that is playing, so MENU MUSIC off (`menu`) stops the track. The disc played
/// through a mission over and over (`soundtrack`, a setting) goes with its ACTION MUSIC box too.
pub fn switched_off(on: bool, menu: bool, soundtrack: bool) -> (bool, bool) {
    (!menu || (!on && soundtrack), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missions_load_plays_one_of_the_planning_tracks_by_chance() {
        let cd = tracks(&[2, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
        let mut seed = 1;
        let got: std::collections::BTreeSet<u32> = (0..200).filter_map(|_| load_track(&cd, &mut seed).map(|t| t.number)).collect();
        assert_eq!(got.into_iter().collect::<Vec<_>>(), [9, 10, 11, 12, 13, 14]);
        assert!(load_track(&tracks(&[2, 7]), &mut seed).is_none(), "no such track: silence");
    }

    fn tracks(numbers: &[u32]) -> Vec<Track> {
        numbers.iter().map(|&n| Track { number: n, path: PathBuf::from(format!("track{n:02}.ogg")) }).collect()
    }

    // The CD as Black Ops has it: tracks 2 to 14
    fn cd() -> Vec<Track> {
        tracks(&(2..=14).collect::<Vec<_>>())
    }

    #[test]
    fn action_music_off_stops_nothing_that_is_playing() {
        assert_eq!(switched_off(false, true, false), (false, false));
        assert_eq!(switched_off(true, false, false), (true, false));
        assert_eq!(switched_off(false, false, false), (true, false));
        assert_eq!(switched_off(false, true, true), (true, false));
        assert_eq!(switched_off(true, true, true), (false, false));
    }

    #[test]
    fn reads_track_names_of_any_case() {
        assert_eq!(track_name("track07.ogg"), Some((7, true)));
        assert_eq!(track_name("TRACK14.WAV"), Some((14, false)));
        assert_eq!(track_name("i_map.wav"), None);
        assert_eq!(track_name("track.ogg"), None);
        assert_eq!(track_name("track03.txt"), None);
    }

    #[test]
    fn the_original_plays_no_cd_track_in_a_mission_and_par_is_the_default() {
        assert_eq!(MissionMusic::from_index(0), MissionMusic::Par);
        assert_eq!(MissionMusic::from_index(1), MissionMusic::Plus);
        assert_eq!(MissionMusic::from_index(7), MissionMusic::Par);
        assert_eq!(MISSION_MUSIC_NAMES, ["original", "soundtrack"]);
    }

    #[test]
    fn a_win_with_nobody_down_plays_track_three() {
        assert_eq!((end_track(End::WonClean), end_track(End::Won), end_track(End::Lost)), (3, 5, 4));
    }

    #[test]
    fn the_debrief_plays_five_when_won_and_four_when_lost() {
        assert_eq!(end_track(End::Won), 5);
        assert_eq!(end_track(End::Lost), 4);
        // Neither is a track of the menu, of planning or of the plus soundtrack's start
        for t in [end_track(End::Won), end_track(End::Lost)] {
            assert_ne!(t, MENU_TRACK);
            assert!(!PLANNING_TRACKS.contains(&t) && !GAME_TRACKS.contains(&t));
        }
    }

    #[test]
    fn plus_starts_a_map_on_a_game_track_and_the_same_each_time() {
        let t = cd();
        let none = HashMap::new();
        let a = plus_first("cl01", &t, &none).unwrap();
        assert_eq!(a, plus_first("CL01", &t, &none).unwrap());
        // Never the menu's, the debrief's or a planning track: the training maps among them
        for map in ["cl01", "rm05", "bt09", "ew03", "mp02", "td05", "k01", "range", "office", "two_story", "m00"] {
            let n = plus_first(map, &t, &none).unwrap().number;
            assert!(GAME_TRACKS.contains(&n), "{map}: {n}");
        }
        // Both game tracks are used
        let picked: std::collections::HashSet<u32> = (0..40).map(|i| plus_first(&format!("map{i}"), &t, &none).unwrap().number).collect();
        assert_eq!(picked.len(), 2, "{picked:?}");
    }

    #[test]
    fn an_override_wins_when_the_track_exists() {
        let t = cd();
        let o = parse_overrides("cl01 4\r\n// a comment\nRM05 track03.ogg\nbt09 99\nnonsense\n");
        assert_eq!(plus_first("cl01", &t, &o).unwrap().number, 4);
        assert_eq!(plus_first("rm05", &t, &o).unwrap().number, 3);
        // bt09's track is not there: the pick is the map's own
        assert!(GAME_TRACKS.contains(&plus_first("bt09", &t, &o).unwrap().number));
        assert!(plus_first("cl01", &[], &o).is_none());
    }

    #[test]
    fn without_the_game_tracks_plus_starts_on_the_first_that_is_not_the_menus() {
        assert_eq!(plus_first("cl01", &tracks(&[2, 3, 4]), &HashMap::new()).unwrap().number, 3);
        assert_eq!(plus_first("cl01", &tracks(&[2]), &HashMap::new()).unwrap().number, 2);
    }

    #[test]
    fn plus_plays_through_the_disc_and_does_not_repeat_a_track() {
        let t = cd();
        assert_eq!(plus_next(7, &t).unwrap().number, 8);
        assert_eq!(plus_next(8, &t).unwrap().number, 9);
        // After the last it goes round, past the menu's track
        assert_eq!(plus_next(14, &t).unwrap().number, 3);
        // A whole round plays each track but the menu's once before any plays again
        let mut n = 7;
        let mut seen = Vec::new();
        for _ in 0..12 {
            n = plus_next(n, &t).unwrap().number;
            seen.push(n);
        }
        seen.sort();
        assert_eq!(seen, (3..=14).collect::<Vec<_>>());
        // With one track only, it is that one
        assert_eq!(plus_next(7, &tracks(&[7])).unwrap().number, 7);
        assert!(plus_next(7, &[]).is_none());
    }

    fn wavs() -> Vec<Track> {
        [11, 20, 31, 32, 33, 38].iter().map(|&n| Track { number: n, path: PathBuf::from(format!("track{n}.wav")) }).collect()
    }

    #[test]
    fn the_player_up_no_sting() {
        let w = wavs();
        let mut a = Action::default();
        for i in 0..100 {
            assert!(a.update(false, i as f32, &w).is_none());
        }
    }

    #[test]
    fn the_player_going_down_starts_one_sting_once() {
        let w = wavs();
        let mut a = Action::default();
        let first = a.update(true, 5.0, &w).unwrap().number;
        assert!(ACTION_TRACKS.contains(&first), "{first}");
        // It is not started again while he stays down, however long
        for i in 0..600 {
            assert!(a.update(true, 5.0 + i as f32 * 0.1, &w).is_none());
        }
    }

    #[test]
    fn going_down_again_has_a_new_sting_but_not_within_the_gap() {
        let w = wavs();
        let mut a = Action::default();
        let first = a.update(true, 5.0, &w).unwrap().number;
        a.update(false, 6.0, &w);
        // Too soon after the last
        assert!(a.update(true, 5.0 + ACTION_GAP - 0.5, &w).is_none());
        let second = a.update(true, 5.0 + ACTION_GAP, &w).unwrap().number;
        assert_ne!(first, second, "the same piece twice in a row");
        assert!(ACTION_TRACKS.contains(&second));
    }

    #[test]
    fn a_restart_lets_the_first_fall_have_a_sting_at_once_but_not_the_same_piece() {
        let w = wavs();
        let mut a = Action::default();
        let first = a.update(true, 5.0, &w).unwrap().number;
        a.restart();
        // Within the gap and with him not seen up: a restart is a new mission
        let again = a.update(true, 6.0, &w).unwrap().number;
        assert_ne!(first, again);
    }

    #[test]
    fn the_stings_are_only_tracks_31_to_33() {
        // The other WAVs of the folder are never played
        let mut a = Action::default();
        let only_others: Vec<Track> = wavs().into_iter().filter(|t| !ACTION_TRACKS.contains(&t.number)).collect();
        assert!(a.update(true, 1.0, &only_others).is_none());
        // With one piece only, each fall has it
        let one: Vec<Track> = wavs().into_iter().filter(|t| t.number == 32).collect();
        let mut a = Action::default();
        assert_eq!(a.update(true, 1.0, &one).unwrap().number, 32);
        a.update(false, 2.0, &one);
        assert_eq!(a.update(true, 20.0, &one).unwrap().number, 32);
    }

    fn ambient_wavs() -> Vec<Track> {
        AMBIENT_TRACKS.chain(LATE_TRACKS).map(|n| Track { number: n, path: PathBuf::from(format!("track{n}.wav")) }).collect()
    }

    // Steps of 0.1 s until a track starts: how long that took, and its number
    fn until(a: &mut Ambient, near: bool, tracks: &[Track]) -> Option<(f32, u32)> {
        (1..1000).find_map(|i| a.update(0.1, &mut || near, tracks).map(|t| (i as f32 * 0.1, t.number)))
    }

    #[test]
    fn a_track_starts_when_the_drawn_wait_has_passed_and_the_next_wait_is_drawn_when_it_ends() {
        let t = ambient_wavs();
        let mut a = Ambient::new(7);
        let mut waits = Vec::new();
        for _ in 0..20 {
            let wait = a.wait();
            assert!((30.0..=60.0).contains(&wait), "{wait}");
            let (after, _) = until(&mut a, false, &t).unwrap();
            assert!((after - wait).abs() < 0.15, "{after} for a wait of {wait}");
            a.stopped();
            waits.push(wait);
        }
        assert!(waits.windows(2).any(|w| w[0] != w[1]), "{waits:?}");
        assert_ne!(Ambient::new(1).wait(), Ambient::new(2).wait());
    }

    #[test]
    fn a_terrorist_near_halves_the_wait() {
        let t = ambient_wavs();
        let mut a = Ambient::new(3);
        let wait = a.wait();
        let (after, _) = until(&mut a, true, &t).unwrap();
        assert!((after - wait / 2.0).abs() < 1.2, "{after} for a wait of {wait}");
    }

    #[test]
    fn a_terrorist_near_is_looked_for_once_a_second() {
        let t = ambient_wavs();
        let mut a = Ambient::new(3);
        let mut looks = 0;
        for _ in 0..100 {
            a.update(0.1, &mut || {
                looks += 1;
                false
            }, &t);
        }
        assert!((9..=11).contains(&looks), "{looks}");
    }

    #[test]
    fn six_of_eleven_to_fifteen_then_one_of_sixteen_to_twenty_and_again_never_twice_running() {
        let t = ambient_wavs();
        let mut a = Ambient::new(11);
        let mut played = Vec::new();
        for _ in 0..70 {
            played.push(until(&mut a, false, &t).unwrap().1);
            a.stopped();
        }
        for (i, n) in played.iter().enumerate() {
            let range = if i % 7 == 6 { LATE_TRACKS } else { AMBIENT_TRACKS };
            assert!(range.contains(n), "pick {i}: {played:?}");
        }
        assert!(played.windows(2).all(|w| w[0] != w[1]), "{played:?}");
    }

    #[test]
    fn a_missing_track_is_passed_over() {
        let t: Vec<Track> = ambient_wavs().into_iter().filter(|t| [12, 14].contains(&t.number)).collect();
        let mut a = Ambient::new(5);
        for _ in 0..6 {
            assert!([12, 14].contains(&until(&mut a, false, &t).unwrap().1));
            a.stopped();
        }
        // The seventh is one of 16 to 20: none is there, so none plays, and the count starts again
        assert!(until(&mut a, false, &t).map_or(true, |(_, n)| [12, 14].contains(&n)));
        assert!(Ambient::new(5).update(1000.0, &mut || false, &[]).is_none());
    }

    #[test]
    fn near_is_flat_within_five_metres_of_the_players_man() {
        let man = Some([100.0, 0.0, 100.0]);
        assert!(terrorist_near(man, [[400.0, 900.0, 500.0]]));
        assert!(!terrorist_near(man, [[401.0, 0.0, 500.0]]));
        assert!(!terrorist_near(None, [[100.0, 0.0, 100.0]]));
    }

    #[test]
    fn the_map_name_is_the_files() {
        assert_eq!(map_name(Path::new("data/map/CL01/cl01.map")), "cl01");
        assert_eq!(map_name(Path::new("data/map/rm05")), "rm05");
    }

    #[test]
    fn volume_is_the_setting_times_the_master() {
        assert_eq!(volume(0.5, 1.0), 0.5);
        assert_eq!(volume(0.5, 0.5), 0.25);
        assert_eq!(volume(2.0, 1.0), 1.0);
        assert_eq!(volume(-1.0, 1.0), 0.0);
    }

    #[test]
    fn scan_prefers_an_ogg_to_a_wav_of_the_same_number() {
        let dir = std::env::temp_dir().join(format!("rr-music-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["track05.wav", "track05.ogg", "TRACK06.WAV", "i_map.wav", "notes.txt"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let found = scan(&dir);
        assert_eq!(found.iter().map(|t| t.number).collect::<Vec<_>>(), vec![5, 6]);
        assert!(found[0].path.to_string_lossy().ends_with("track05.ogg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_action_music_is_looked_for_apart_from_the_cd() {
        let root = std::env::temp_dir().join(format!("rr-music-root-{}", std::process::id()));
        let wav = root.join(ACTION_FOLDER);
        std::fs::create_dir_all(&wav).unwrap();
        for f in ["track11.wav", "track31.wav", "Track33.WAV", "track38.wav"] {
            std::fs::write(wav.join(f), b"x").unwrap();
        }
        // No CD folder: the action music is not taken for the CD
        assert!(find_cd(&root).is_none());
        assert_eq!(find_action(&root).iter().map(|t| t.number).collect::<Vec<_>>(), vec![31, 33]);
        std::fs::create_dir_all(root.join("music")).unwrap();
        std::fs::write(root.join("music/track02.ogg"), b"x").unwrap();
        let (dir, cd) = find_cd(&root).unwrap();
        assert!(dir.ends_with("music"));
        assert_eq!(cd.iter().map(|t| t.number).collect::<Vec<_>>(), vec![2]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    // The CD tracks are OGG: the player must read them
    #[test]
    fn a_real_ogg_track_decodes() {
        use rodio::Source;
        let Some((_, found)) = find_cd(Path::new(".")) else {
            eprintln!("SKIPPED: no music folder, so no OGG is decoded");
            return;
        };
        let Some(t) = found.iter().find(|t| t.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ogg"))) else {
            eprintln!("SKIPPED: no OGG track in the music folder");
            return;
        };
        let file = std::fs::File::open(&t.path).unwrap();
        let len = file.metadata().unwrap().len();
        let d = rodio::Decoder::builder().with_data(file).with_byte_len(len).build().unwrap();
        assert!(d.sample_rate().get() >= 22050 && d.channels().get() >= 1);
        let heard: Vec<f32> = d.take(200_000).collect();
        assert_eq!(heard.len(), 200_000);
        assert!(heard.iter().any(|v| v.abs() > 0.01), "{} is silent", t.path.display());
    }

    #[test]
    fn the_real_music_has_the_tracks_the_original_plays() {
        let Some((dir, found)) = find_cd(Path::new(".")) else {
            eprintln!("SKIPPED: no music folder, so no real track is looked for");
            return;
        };
        let have = |n: u32| found.iter().any(|t| t.number == n);
        for n in [MENU_TRACK, WON_TRACK, LOST_TRACK, GAME_TRACKS[0], GAME_TRACKS[1]] {
            assert!(have(n), "no track {n} in {}", dir.display());
        }
        assert!(plus_first("cl01", &found, &HashMap::new()).is_some());
    }

    #[test]
    fn the_real_action_music_is_there() {
        if !Path::new(ACTION_FOLDER).is_dir() {
            eprintln!("SKIPPED: no {ACTION_FOLDER}");
            return;
        }
        let found = find_action_in(Path::new("."), &crate::exe_tables::ExeTables::none_for(true));
        assert_eq!(found.iter().map(|t| t.number).collect::<Vec<_>>(), ACTION_TRACKS.to_vec());
    }

    #[test]
    fn the_programs_own_sting_range_picks_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(ACTION_FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        for n in [31, 40, 41, 42] {
            std::fs::write(folder.join(format!("track{n}.wav")), b"").unwrap();
        }
        let t = crate::exe_tables::ExeTables::parse("[music]\nsting = [40, 41]\n").unwrap();
        let found: Vec<u32> = find_action_in(dir.path(), &t).iter().map(|t| t.number).collect();
        assert_eq!(found, vec![40, 41]);
    }
}
