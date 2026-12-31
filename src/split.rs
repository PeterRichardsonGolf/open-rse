//! par+: splitscreen
//! A terrorist hunt for up to four on one screen: one hidden server and a window without a border for each player, each played
//! with a controller of its own.
//!
//! `rr --couch --hunt MISSION --plan FILE --seat TEAM=PAD ...` is the starter. It runs rrsrv and a copy of itself for each
//! player, and waits for the server to end or for the last window to close. Each program ends when the pipe it holds from its
//! starter closes, so a starter that dies leaves nothing running.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rogue_reborn::net::client::Client;
use rogue_reborn::net::host::{AGAIN, HostedServer, STARTUP, gone_words};
use rogue_reborn::net::proto::{LobbyCommand, RoundResults};
use rogue_reborn::net::round::{Outcome, Pause, Phase, RoundState};
use rogue_reborn::binds::Input;
use rogue_reborn::pad::detect::PadId;

use crate::args::Args;

/// This PC, as the server and its windows meet: by number, since its name can lead to an address the game's sockets do not take
const HERE: std::net::Ipv4Addr = std::net::Ipv4Addr::LOCALHOST;
/// The most players one screen is shared by
pub const MOST: usize = 4;
/// The HUD's size in a window that is a part of the screen, which is read from across the room
const HUD_SCALE: &str = "1.5";
/// The volume of every window but the first, so that four of each sound are not as loud as four
const OTHERS_VOLUME: &str = "0.35";

/// Where a window goes, in the screen's pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// The windows of `players` on the screen `[x, y, width, height]`: two one above the other, four a quarter each, and of three
/// the first the whole upper half. Together they cover the screen
pub fn areas(players: usize, [x, y, w, h]: [i32; 4]) -> Vec<Area> {
    let rows: &[i32] = match players.min(MOST) {
        0 => &[],
        1 => &[1],
        2 => &[1, 1],
        3 => &[1, 2],
        _ => &[2, 2],
    };
    // Where part `i` of `n` begins; the last has what is left over
    let edge = |whole: i32, i: i32, n: i32| if i == n { whole } else { whole / n * i };
    let n = rows.len() as i32;
    (0..n).zip(rows).flat_map(|(r, &columns)| (0..columns).map(move |c| {
        let ([left, right], [top, bottom]) = ([edge(w, c, columns), edge(w, c + 1, columns)], [edge(h, r, n), edge(h, r + 1, n)]);
        Area { x: x + left, y: y + top, w: (right - left) as u32, h: (bottom - top) as u32 }
    })).collect()
}

/// Copies the player's mods list and own reticles from his data folder `own` to the data folder `data` one of the game's
/// programs is given, so that all of them play what he has on
fn share_sets(own: &Path, data: &Path) -> std::io::Result<()> {
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let to = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                copy(&entry.path(), &to)?;
            } else {
                std::fs::copy(entry.path(), to)?;
            }
        }
        Ok(())
    }
    for folder in ["mods", "crosshairs", "rets"] {
        let from = own.join(folder);
        if from.is_dir() {
            copy(&from, &data.join("rogue-reborn").join(folder))?;
        }
    }
    Ok(())
}

/// A player as the starter is told of him: the team he leads, by its number in the plan, and his controller
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    pub team: usize,
    pub pad: PadId,
}

impl Seat {
    /// `TEAM=PAD`
    pub fn parse(word: &str) -> Option<Seat> {
        let (team, pad) = word.split_once('=')?;
        Some(Seat { team: team.parse().ok()?, pad: PadId(pad.to_string()) })
    }
}

/// What the window of player `i` (from 0) is started with. `server` is an address, on this PC or another; `party` is this
/// PC's own number there
pub fn window_args(seat: &Seat, i: usize, at: Area, server: &str, party: u32, config: &Path) -> Vec<String> {
    let mut words: Vec<String> = [
        "--connect", server,
        "--party", &party.to_string(),
        "--place", &i.to_string(),
        "--name", &format!("PLAYER {}", i + 1),
        "--window-at", &format!("{},{}", at.x, at.y),
        "--window-size", &format!("{}x{}", at.w, at.h),
        "--couch-pad", &seat.pad.0,
        "--config", &config.display().to_string(),
        "--exit-after",
        "--no-telemetry",
        "--exec", &format!("hud_scale {HUD_SCALE}"),
        // Two players' windows are far wider than high: the HUD's boxes go to their corners
        "--exec", &format!("hud_max_aspect {}", rogue_reborn::hud_modern::MAX_ASPECT_RANGE.1),
    ]
    .map(str::to_string)
    .to_vec();
    if i > 0 {
        words.extend(["--volume", OTHERS_VOLUME, "--exec", "music 0"].map(str::to_string));
    }
    words
}

/// What the server is started with, besides the host's own rules
pub fn server_args(args: &Args, port: u16, seed: u64) -> Vec<String> {
    let teams: Vec<String> = args.seats.iter().map(|s| s.team.to_string()).collect();
    let mut words: Vec<String> = vec![
        "--port".into(), port.to_string(),
        "--bind".into(), HERE.to_string(),
        "--hunt".into(), args.terrorists.unwrap_or(rogue_reborn::mission::HUNT_TERRORISTS).to_string(),
        "--mission".into(), args.hunt.clone().unwrap_or_default(),
        "--seats".into(), teams.join(","),
        "--seed".into(), seed.to_string(),
        "--watch-parent".into(),
    ];
    if let Some(plan) = &args.plan {
        words.extend(["--plan".into(), plan.display().to_string()]);
    }
    words
}

/// This window's own controller, and the folder where the windows lock theirs
static WINDOW: OnceLock<(PadId, PathBuf)> = OnceLock::new();

/// This window's place among them, from 0
static PLACE: OnceLock<usize> = OnceLock::new();

/// What a mark's name ends with in a split screen, where every window writes one at the same moment
pub fn mark_suffix() -> String {
    PLACE.get().map_or_else(String::new, |p| format!("-player{}", p + 1))
}

/// The mark key pressed in one window marks the moment in every window: the word is left in their folder
pub struct Marks {
    file: PathBuf,
    seen: Option<Vec<u8>>,
}

impl Marks {
    pub fn new(folder: &Path) -> Marks {
        let file = folder.join("mark");
        Marks { seen: std::fs::read(&file).ok(), file }
    }

    /// Ask every window for a mark, this one too
    pub fn ask(folder: &Path) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        if let Err(e) = std::fs::write(folder.join("mark"), now.to_string()) {
            eprintln!("split screen: the mark could not be passed on: {e}");
        }
    }

    /// Whether a mark was asked for since this was last asked
    pub fn asked(&mut self) -> bool {
        // An empty file is one being written
        let Some(now) = std::fs::read(&self.file).ok().filter(|b| !b.is_empty()) else { return false };
        let new = self.seen.as_ref() != Some(&now);
        self.seen = Some(now);
        new
    }
}

/// Set up as one of a split screen's windows, before anything else: it ends with its starter
pub fn set_up_window(args: &Args) {
    let Some(pad) = &args.couch_pad else { return };
    let _ = rogue_reborn::net::host::end_with_parent();
    let claims = args.config.as_deref().and_then(Path::parent).map_or_else(std::env::temp_dir, Path::to_path_buf);
    let _ = WINDOW.set((pad.clone(), claims));
    let _ = PLACE.set(args.place as usize);
}

/// This window's controller, in a split screen: it takes no mouse and no keyboard
pub fn window() -> Option<&'static (PadId, PathBuf)> {
    WINDOW.get()
}

/// What the server was last told of this window: whether its Start menu is open and its controller lost. The server keeps
/// each player's own, whatever the others pause for
#[derive(Default)]
pub struct Told {
    menu: bool,
    lost: bool,
}

impl Told {
    /// What the server is to be told now, a change at a time
    fn next(&mut self, phase: Phase, menu: bool, lost: bool) -> Option<LobbyCommand> {
        if phase != Phase::Open {
            return None;
        }
        if lost != self.lost {
            self.lost = lost;
            return Some(if lost { LobbyCommand::PadLost } else { LobbyCommand::PadBack });
        }
        if menu != self.menu {
            self.menu = menu;
            return Some(if menu { LobbyCommand::Pause } else { LobbyCommand::Resume });
        }
        None
    }

    /// Every frame of a window: the game stands still while its player has the menu open or no controller
    pub fn tell(&mut self, client: &mut Client, menu: bool, lost: bool) {
        self.tell_by(client.round.phase, menu, lost, |command| client.lobby(command));
    }

    fn tell_by(&mut self, phase: Phase, menu: bool, lost: bool, say: impl FnOnce(LobbyCommand) -> bool) {
        let was = (self.menu, self.lost);
        if self.next(phase, menu, lost).is_some_and(|command| !say(command)) {
            // Not said: it is still to be told
            (self.menu, self.lost) = was;
        }
    }
}

/// What a controller's button asks for once the hunt is over
pub fn after_hunt(round: &RoundState, input: Input) -> Option<LobbyCommand> {
    match input {
        _ if round.phase != Phase::Debrief => None,
        Input::PadA => Some(LobbyCommand::Again),
        Input::PadB => Some(LobbyCommand::EndHunt),
        _ => None,
    }
}

/// The lines over the view: who has paused the game, or how the hunt went. `again` and `end` are the buttons' names
pub fn words(round: &RoundState, results: Option<&RoundResults>, me: usize, name: &dyn Fn(usize) -> String, [again, end]: [&str; 2]) -> Vec<String> {
    match round.paused {
        Some(Pause::Menu(p)) if p as usize != me => return vec![format!("{} paused the game", name(p as usize))],
        Some(Pause::Menu(_)) => return Vec::new(),
        Some(Pause::PadLost(p)) => return vec![format!("Turn {}'s controller on again", name(p as usize))],
        None => {}
    }
    if !matches!(round.phase, Phase::Results | Phase::Debrief) || !matches!(round.last, Some(Outcome::HuntWon | Outcome::HuntLost)) {
        return Vec::new();
    }
    let mut lines = vec![if round.last == Some(Outcome::HuntWon) { "Hunt won" } else { "Hunt lost" }.to_string()];
    if let Some(r) = results.filter(|_| round.phase == Phase::Debrief) {
        lines.extend(r.rows.iter().map(|row| format!("{}: {} kills, {}% of shots hit", row.name, row.stats.kills, row.stats.hit_percent())));
        lines.push(format!("{again}: play again   {end}: back to the launcher"));
    }
    lines
}

/// The frame rate of one window, said every ten seconds
#[derive(Default)]
pub struct Rate {
    since: Option<Instant>,
    last: Option<Instant>,
    frames: u32,
    worst: Duration,
}

impl Rate {
    pub fn frame(&mut self) {
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        if let Some(last) = self.last.replace(now) {
            self.frames += 1;
            self.worst = self.worst.max(now - last);
        }
        let span = now - since;
        if span >= Duration::from_secs(10) {
            println!("split: {:.1} fps, worst frame {:.0} ms", f64::from(self.frames) / span.as_secs_f64(), self.worst.as_secs_f64() * 1000.0);
            (self.since, self.frames, self.worst) = (Some(now), 0, Duration::ZERO);
        }
    }
}

/// The players' windows, all stopped when this goes
struct Windows(Vec<Child>);

impl Windows {
    /// How many are still open
    fn open(&mut self) -> usize {
        self.0.iter_mut().filter_map(|c| matches!(c.try_wait(), Ok(None)).then_some(())).count()
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// How long the server has to end once every window has: it is what knows whether another hunt was asked for
const LAST_WORD: Duration = Duration::from_secs(2);

/// Waits while the server runs and a window is open, and tells the server of a window that ends. Whether the server ended by
/// itself, and with what
fn play(server: &mut HostedServer, windows: &mut Windows) -> Result<Option<i32>> {
    let mut gone = vec![false; windows.0.len()];
    let mut closed: Option<Instant> = None;
    loop {
        if !server.running() {
            if let Some(code @ (0 | AGAIN)) = server.code() {
                return Ok(Some(code));
            }
            // What it said before it stopped
            std::thread::sleep(Duration::from_millis(100));
            bail!("the server stopped with an error: {}", server.last_lines());
        }
        for (i, gone) in gone.iter_mut().enumerate().filter(|(_, g)| !**g) {
            if !matches!(windows.0[i].try_wait(), Ok(None)) {
                *gone = true;
                server.tell(&gone_words(i));
            }
        }
        if windows.open() == 0 && closed.get_or_insert_with(Instant::now).elapsed() >= LAST_WORD {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The screen: RR_SPLIT_SCREEN=WxH if set (for a test), else the primary monitor at its mode
fn screen() -> Result<[i32; 4]> {
    if let Some([w, h]) = std::env::var("RR_SPLIT_SCREEN").ok().and_then(|v| crate::args::size_of(&v)) {
        return Ok([0, 0, w as i32, h as i32]);
    }
    let mut glfw = glfw::init_no_callbacks().context("no display")?;
    glfw.with_primary_monitor(|_, monitor| {
        let monitor = monitor.context("no monitor found")?;
        let mode = monitor.get_video_mode().context("the monitor has no mode")?;
        let (x, y) = monitor.get_pos();
        Ok([x, y, mode.width as i32, mode.height as i32])
    })
}

/// The starter: the server and the windows, until the hunt is over or everyone has left. `rules` are the words for the
/// server that follow the commander's settings
pub fn run(args: &Args, rules: Vec<String>) -> Result<()> {
    if !(1..=MOST).contains(&args.seats.len()) || args.hunt.is_none() || args.plan.is_none() {
        bail!("--couch needs --hunt, --plan and one to four of --seat TEAM=PAD");
    }
    let exe = std::env::current_exe()?;
    let server_exe = exe.with_file_name(format!("rrsrv{}", std::env::consts::EXE_SUFFIX));
    // A folder of this game's own: the windows' copies of the config, the pads' locks and whatever the game keeps. The
    // player's files are only read
    let dir = std::env::temp_dir().join(format!("open-rse-split-{}", std::process::id()));
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot make {}", dir.display()))?;
    // Again is the same hunt started anew: the same teams, kits and settings, its terrorists placed from another seed
    let mut seed = args.seed;
    let ended = loop {
        match run_in(args, seed, rules.clone(), &exe, &server_exe, &dir) {
            Ok(true) => seed = None,
            Ok(false) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    ended
}

/// How many hunts' logs are kept
const LOGS: usize = 20;

/// Where this hunt's log goes: a file of its own in `split-logs` of the player's data folder. The oldest make way
fn log_file(data: Option<&Path>) -> Option<PathBuf> {
    let dir = data?.join("split-logs");
    std::fs::create_dir_all(&dir).ok()?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")).collect();
    old.sort();
    for p in old.iter().take((old.len() + 1).saturating_sub(LOGS)) {
        let _ = std::fs::remove_file(p);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Some(dir.join(format!("split-{now}.log")))
}

/// One hunt. Whether its players want another
fn run_in(args: &Args, seed: Option<u64>, rules: Vec<String>, exe: &Path, server_exe: &Path, dir: &Path) -> Result<bool> {
    let own = args.config_path().ok().and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    let at = areas(args.seats.len(), screen()?);
    let game_dir = rogue_reborn::gamedata::root();
    let seed = seed.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64));
    // A port that is free now
    let port = std::net::UdpSocket::bind((HERE, 0))?.local_addr()?.port();
    // Each program has a data folder of its own, with the player's mods and reticles in it
    let data_for = |folder: String| -> Result<PathBuf> {
        let data = dir.join(folder);
        if let Some(own) = rogue_reborn::gamedata::our_sets_root() {
            share_sets(&own, &data).context("cannot copy the mods list for the split screen")?;
        }
        Ok(data)
    };
    let mut server = Command::new(server_exe);
    server.args(server_args(args, port, seed)).args(rules).env("XDG_DATA_HOME", data_for("data".to_string())?);
    if let Some(d) = &game_dir {
        server.arg("--game-dir").arg(d);
    }
    let log = log_file(rogue_reborn::gamedata::our_sets_root().as_deref());
    let note = |words: &str| {
        println!("split: {words}");
        if let Some(mut f) = log.as_ref().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) {
            let _ = writeln!(f, "split: {words}");
        }
    };
    note(&format!("{} players, {} seed {seed}, build {}", args.seats.len(), args.hunt.as_deref().unwrap_or_default(), option_env!("GIT_HASH").unwrap_or("unknown")));
    let mut server = HostedServer::run_logged(server, STARTUP, log.as_deref())?;
    // Extra words for a test's windows, {n} the player's number
    let extra: Vec<String> = std::env::var("RR_SPLIT_ARGS").unwrap_or_default().split_whitespace().map(str::to_string).collect();
    // Each window leaves the others' controllers alone
    rogue_reborn::pad::detect::write_seated(dir, args.seats.iter().map(|s| &s.pad)).context("cannot note the controllers")?;
    let mut windows = Windows(Vec::new());
    for (i, (seat, area)) in args.seats.iter().zip(at).enumerate() {
        let config = dir.join(format!("player{}.cfg", i + 1));
        std::fs::write(&config, &own)?;
        let mut window = Command::new(exe);
        window.args(window_args(seat, i, area, &format!("{HERE}:{port}"), std::process::id(), &config));
        if let Some(d) = &game_dir {
            window.arg("--game-dir").arg(d);
        }
        window.args(extra.iter().map(|w| w.replace("{n}", &(i + 1).to_string()))).stdin(Stdio::piped()).env_remove("RR_FULLSCREEN");
        // Each its own, or the four write one another's live.json
        window.env("XDG_DATA_HOME", data_for(format!("data{}", i + 1))?);
        windows.0.push(window.spawn().context("could not start a window")?);
    }
    let ended = play(&mut server, &mut windows).inspect_err(|e| note(&format!("{e:#}")))?;
    note(match ended {
        Some(AGAIN) => "another hunt",
        Some(_) => "the server ended",
        None => "every window is closed",
    });
    Ok(ended == Some(AGAIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(areas: &[Area]) -> Vec<(i32, i32, u32, u32)> {
        areas.iter().map(|a| (a.x, a.y, a.w, a.h)).collect()
    }

    #[test]
    fn what_the_server_could_not_be_told_is_told_again() {
        let mut told = Told::default();
        let mut said = Vec::new();
        for room in [false, false, true, true] {
            told.tell_by(Phase::Open, true, false, |c| {
                said.push((c, room));
                room
            });
        }
        assert_eq!(said, [(LobbyCommand::Pause, false), (LobbyCommand::Pause, false), (LobbyCommand::Pause, true)]);
    }

    #[test]
    fn each_hunt_has_a_log_and_the_oldest_make_way() {
        let dir = std::env::temp_dir().join(format!("rr-split-logs-{}", std::process::id()));
        let logs = dir.join("split-logs");
        std::fs::create_dir_all(&logs).unwrap();
        (10..10 + LOGS).for_each(|n| std::fs::write(logs.join(format!("split-{n}.log")), "old").unwrap());
        std::fs::write(logs.join("his.txt"), "kept").unwrap();
        let file = log_file(Some(&dir)).unwrap();
        assert!(!logs.join("split-10.log").exists() && logs.join("split-11.log").exists() && logs.join("his.txt").exists());
        assert!(file.starts_with(&logs) && !file.exists());
        assert_eq!(log_file(None), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_players_are_top_and_bottom() {
        assert_eq!(at(&areas(2, [0, 0, 3840, 2160])), [(0, 0, 3840, 1080), (0, 1080, 3840, 1080)]);
    }

    #[test]
    fn four_players_have_a_quarter_each() {
        let four = areas(4, [0, 0, 3840, 2160]);
        assert_eq!(at(&four), [(0, 0, 1920, 1080), (1920, 0, 1920, 1080), (0, 1080, 1920, 1080), (1920, 1080, 1920, 1080)]);
        assert_eq!(at(&areas(1, [0, 0, 800, 600])), [(0, 0, 800, 600)]);
    }

    #[test]
    fn three_players_leave_no_part_of_the_screen_uncovered() {
        assert_eq!(at(&areas(3, [0, 0, 3840, 2160])), [(0, 0, 3840, 1080), (0, 1080, 1920, 1080), (1920, 1080, 1920, 1080)]);
        assert_eq!(at(&areas(3, [100, 50, 801, 601])), [(100, 50, 801, 300), (100, 350, 400, 301), (500, 350, 401, 301)], "nor a line of an odd one");
    }

    #[test]
    fn the_server_and_every_window_have_the_players_mods_and_reticles() {
        let dir = std::env::temp_dir().join(format!("rr-split-sets-{}", std::process::id()));
        let (own, data) = (dir.join("own"), dir.join("data2"));
        std::fs::create_dir_all(own.join("mods")).unwrap();
        std::fs::create_dir_all(own.join("crosshairs/key/deep")).unwrap();
        std::fs::write(own.join("mods/key.txt"), "One\nTwo\n").unwrap();
        std::fs::write(own.join("crosshairs/key/deep/a.png"), "a").unwrap();
        std::fs::write(own.join("live.json"), "his own").unwrap();
        share_sets(&own, &data).unwrap();
        let got = |f: &str| std::fs::read_to_string(data.join("rogue-reborn").join(f)).ok();
        assert_eq!((got("mods/key.txt").as_deref(), got("crosshairs/key/deep/a.png").as_deref(), got("live.json")), (Some("One\nTwo\n"), Some("a"), None));
        // The next hunt's list is the one he has then; and a player with neither has nothing to share
        std::fs::write(own.join("mods/key.txt"), "One\n").unwrap();
        share_sets(&own, &data).unwrap();
        assert_eq!(got("mods/key.txt").as_deref(), Some("One\n"));
        share_sets(&dir.join("none"), &data).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_screen_that_does_not_start_at_zero() {
        assert_eq!(at(&areas(2, [-1920, 100, 1920, 1080])), [(-1920, 100, 1920, 540), (-1920, 640, 1920, 540)]);
    }

    #[test]
    fn the_server_is_told_of_every_change_of_the_menu_and_the_controller() {
        let mut told = Told::default();
        let mut next = |menu, lost| told.next(Phase::Open, menu, lost);
        assert_eq!(next(false, false), None);
        assert_eq!(next(true, false), Some(LobbyCommand::Pause));
        assert_eq!(next(true, false), None, "once");
        // His controller goes with the menu open, whoever else has paused
        assert_eq!(next(true, true), Some(LobbyCommand::PadLost));
        assert_eq!(next(false, false), Some(LobbyCommand::PadBack));
        assert_eq!(next(false, false), Some(LobbyCommand::Resume));
        assert_eq!(next(false, false), None);
        assert_eq!(told.next(Phase::Debrief, true, true), None);
    }

    #[test]
    fn the_others_are_told_who_paused_and_the_buttons_wait_for_the_end() {
        let name = |s: usize| format!("PLAYER {}", s + 1);
        let say = |paused, me| words(&RoundState { paused, ..RoundState::default() }, None, me, &name, ["A", "B"]);
        assert_eq!(say(Some(Pause::Menu(1)), 0), ["PLAYER 2 paused the game"]);
        assert!(say(Some(Pause::Menu(1)), 1).is_empty(), "he has the menu before him");
        assert_eq!(say(Some(Pause::PadLost(1)), 1), ["Turn PLAYER 2's controller on again"]);
        assert!(say(None, 0).is_empty());
        let over = RoundState { phase: Phase::Debrief, last: Some(Outcome::HuntWon), ..RoundState::default() };
        assert_eq!(words(&over, None, 0, &name, ["A", "B"]), ["Hunt won"]);
        assert_eq!(after_hunt(&over, Input::PadA), Some(LobbyCommand::Again));
        assert_eq!(after_hunt(&over, Input::PadB), Some(LobbyCommand::EndHunt));
        assert_eq!(after_hunt(&RoundState::default(), Input::PadA), None);
    }

    #[test]
    fn a_mark_in_one_window_is_taken_once_by_each() {
        let dir = std::env::temp_dir().join(format!("rr-split-marks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut one, mut two) = (Marks::new(&dir), Marks::new(&dir));
        assert!(!one.asked());
        Marks::ask(&dir);
        assert!(one.asked() && two.asked());
        assert!(!one.asked() && !two.asked(), "once each");
        // A window that comes later is not asked for an old one
        assert!(!Marks::new(&dir).asked());
        Marks::ask(&dir);
        assert!(one.asked() && two.asked());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_window_reads_its_own_words_back() {
        let seat = Seat { team: 2, pad: PadId("path:/dev/hidraw 3=x".into()) };
        let area = Area { x: -1920, y: 1080, w: 1920, h: 1080 };
        let args = crate::args::parse(window_args(&seat, 3, area, "HOST", 77, Path::new("p4.cfg")).into_iter());
        assert_eq!((args.couch_pad, args.window_at, args.resolution), (Some(seat.pad), Some([-1920, 1080]), Some([1920, 1080])));
        assert_eq!((args.name.as_deref(), args.party, args.place), (Some("PLAYER 4"), Some(77), 3));
        assert_eq!((args.connect.as_deref(), args.exit_after), (Some("HOST"), true));
    }

    #[test]
    fn the_starter_reads_its_seats_and_tells_the_server() {
        let words = ["--couch", "--hunt", "rm05_tht", "--terrorists", "12", "--plan", "p.pln", "--seat", "2=serial:A", "--seat", "0=path:b=c"];
        let args = crate::args::parse(words.iter().map(|w| w.to_string()));
        assert!(args.couch);
        assert_eq!(args.seats, [Seat { team: 2, pad: PadId("serial:A".into()) }, Seat { team: 0, pad: PadId("path:b=c".into()) }]);
        assert_eq!(server_args(&args, 4000, 9).join(" "), format!("--port 4000 --bind {HERE} --hunt 12 --mission rm05_tht --seats 2,0 --seed 9 --watch-parent --plan p.pln"));
    }

    #[cfg(unix)]
    #[test]
    fn a_window_that_ends_leaves_the_others_playing() {
        let sleeps = |s: &str| Command::new("sleep").arg(s).spawn().unwrap();
        let mut server = Command::new("sh");
        server.args(["-c", "echo listening on port 1; exec sleep 30"]);
        let mut server = HostedServer::run(server, STARTUP).unwrap();
        let mut windows = Windows(vec![sleeps("0"), sleeps("1")]);
        let start = Instant::now();
        assert_eq!(play(&mut server, &mut windows).unwrap(), None, "the server is still there");
        assert!(start.elapsed() >= Duration::from_millis(900), "the second player played on");
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_ends_ends_all() {
        let mut server = Command::new("sh");
        server.args(["-c", "echo listening on port 1; exec sleep 0.3"]);
        let mut server = HostedServer::run(server, STARTUP).unwrap();
        let mut windows = Windows(vec![Command::new("sleep").arg("30").spawn().unwrap()]);
        assert_eq!(play(&mut server, &mut windows).unwrap(), Some(0));
        assert_eq!(windows.open(), 1);
        let left = windows.0[0].id();
        drop(windows);
        assert!(!Path::new(&format!("/proc/{left}")).exists(), "the window is closed by its starter");
        let mut bad = Command::new("sh");
        bad.args(["-c", "echo no such mission; exit 2"]);
        let why = HostedServer::run(bad, STARTUP).err().unwrap().to_string();
        assert!(why.contains("no such mission"), "{why}");
    }

    #[cfg(unix)]
    fn a_server(script: &str) -> HostedServer {
        let mut server = Command::new("sh");
        server.args(["-c", &format!("echo listening on port 1; {script}")]);
        HostedServer::run(server, STARTUP).unwrap()
    }

    // Every window closes as the hunt ends, a moment before the server does
    #[cfg(unix)]
    #[test]
    fn another_hunt_is_not_missed_when_the_windows_close_first() {
        let mut windows = Windows(vec![Command::new("true").spawn().unwrap()]);
        assert_eq!(play(&mut a_server("sleep 0.7; exit 3"), &mut windows).unwrap(), Some(AGAIN));
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_fails_is_no_end_of_a_hunt() {
        let mut windows = Windows(vec![Command::new("sleep").arg("30").spawn().unwrap()]);
        let why = play(&mut a_server("echo it broke; exit 101"), &mut windows).unwrap_err().to_string();
        assert!(why.contains("it broke"), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn the_server_hears_which_window_is_gone() {
        let mut windows = Windows(vec![Command::new("sleep").arg("30").spawn().unwrap(), Command::new("false").spawn().unwrap()]);
        let why = play(&mut a_server("read line; echo heard $line; exit 9"), &mut windows).unwrap_err().to_string();
        assert!(why.contains("heard gone 1"), "{why}");
        assert_eq!(rogue_reborn::net::host::gone_of(&gone_words(1)), Some(1));
    }
}
