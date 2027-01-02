//! Starting `rr` for a mission the launcher set up, and waiting for it to end

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::mission::Difficulty;

#[derive(Clone, Debug, PartialEq)]
pub struct ViewerSpec {
    pub install: PathBuf,
    pub map: PathBuf,
    pub mission: PathBuf,
}

/// What the launcher asks `rr` to play
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchSpec {
    /// The mission file's name without extension (`--mission`)
    pub mission: String,
    pub difficulty: Difficulty,
    /// The plan to play (`--plan`); `rr` uses the mission's own when none
    pub plan: Option<PathBuf>,
    /// Start in watch mode (`--observe`)
    pub observe: bool,
    /// The number of terrorists for the modes that take one (`--terrorists`)
    pub terrorists: Option<u32>,
    /// Teammates when playing alone (`--team`)
    pub team: Option<u32>,
    /// The game folder, passed through when the user set one (`--game-dir`)
    pub game_dir: Option<PathBuf>,
    /// Start in the menus on this state (`--shell --shell-return`), which is what the launcher's campaign entry sends;
    /// the mission, difficulty and the rest are then the menus' to choose
    pub shell_return: Option<String>,
    pub viewer: Option<ViewerSpec>,
    /// Walk the viewer's level as a game (`--later-walk`), with the people of the game `rr` plays
    pub walk: bool,
    /// With `walk`: a Terrorist Hunt on that level (`--later-hunt`), with the difficulty, terrorists and watch mode asked
    pub hunt: bool,
    /// Host a team game (`--host`) on this level (`--level`, the folder and the map's name), joining it as its host;
    /// the mission, difficulty and the rest are then the host's game's
    pub host: bool,
    pub level: Option<String>,
    /// A split-screen hunt (`--couch`): each player's team of the plan, by its number, and his controller
    pub couch: Vec<(usize, crate::pad::detect::PadId)>,
    /// Who comes along with them (`--backup`)
    pub backup: crate::net::seats::Backup,
    /// Join the game of the server at this address (`--connect`, host:port)
    pub connect: Option<String>,
    /// Play this recording back (`--play`): the replay alone, the mission's words left out
    pub play: Option<PathBuf>,
    /// Start fullscreen (`--fullscreen`)
    pub fullscreen: bool,
    /// The program ends when the game does, so the launcher shows again (`--exit-after`)
    pub exit_after: bool,
    /// The game keeps the extra stats RESULTS shows (`--results-stats`)
    pub results_stats: bool,
    /// The mission is a training course (`--course`)
    pub course: bool,
}

/// How a launch ended
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// `rr` ran and exited with this code (-1 when killed by a signal)
    Finished { code: i32 },
    /// `rr` could not be started: the reason, for the window to show
    FailedToStart(String),
}

/// The words after `rr` for `spec`
pub fn command_line(spec: &LaunchSpec) -> Vec<OsString> {
    let mut out = base_line(spec);
    if spec.fullscreen {
        out.push("--fullscreen".into());
    }
    // The map viewer is no game that goes back to the menus: it has nothing to exit
    if spec.exit_after && (spec.viewer.is_none() || spec.walk) {
        out.push("--exit-after".into());
    }
    // A game's results, not the map viewer's (it plays no mission)
    if spec.results_stats && spec.viewer.is_none() {
        out.push("--results-stats".into());
    }
    out
}

fn difficulty_word(difficulty: Difficulty) -> &'static str {
    match difficulty {
        Difficulty::Easy => "easy",
        Difficulty::Medium => "medium",
        Difficulty::Hard => "hard",
    }
}

fn base_line(spec: &LaunchSpec) -> Vec<OsString> {
    if let Some(file) = &spec.play {
        let mut out: Vec<OsString> = vec!["--play".into(), file.clone().into_os_string()];
        if let Some(dir) = &spec.game_dir {
            out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
        }
        return out;
    }
    if let Some(viewer) = &spec.viewer {
        let mut out: Vec<OsString> = vec![
            "--later-game".into(), viewer.install.clone().into_os_string(),
            "--later-map".into(), viewer.map.clone().into_os_string(),
            "--later-mission".into(), viewer.mission.clone().into_os_string(),
        ];
        if spec.walk {
            out.push("--later-walk".into());
            if spec.hunt {
                out.push("--later-hunt".into());
                out.extend(["--difficulty".into(), difficulty_word(spec.difficulty).into()]);
                if let Some(n) = spec.terrorists {
                    out.extend(["--terrorists".into(), n.to_string().into()]);
                }
                if spec.observe {
                    out.push("--observe".into());
                }
            }
            if let Some(dir) = &spec.game_dir {
                out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
            }
        }
        return out;
    }
    if let Some(state) = &spec.shell_return {
        // A campaign mission played from the squad's plan, and the launcher's PLAN, name that plan last
        let state = match &spec.plan {
            Some(plan) if [super::campaign::PLAY_STATE, super::campaign::WATCH_STATE, crate::shell::LAUNCHER_PLAN].iter().any(|p| state.starts_with(p)) => format!("{state}:{}", plan.display()),
            _ => state.clone(),
        };
        let mut out: Vec<OsString> = vec!["--shell".into(), "--shell-return".into(), state.into()];
        if let Some(dir) = &spec.game_dir {
            out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
        }
        return out;
    }
    // Network play: rr's host starts the team game's server on `--level` itself; a client is set up as its server says
    if spec.host || spec.connect.is_some() {
        let mut out: Vec<OsString> = match &spec.connect {
            Some(address) => vec!["--connect".into(), address.clone().into()],
            None => vec!["--host".into()],
        };
        if let (true, Some(level)) = (spec.host && spec.connect.is_none(), &spec.level) {
            out.extend(["--level".into(), level.clone().into()]);
        }
        // A hunt played together: its mission, how many terrorists and how hard
        if spec.host && spec.connect.is_none() && spec.level.is_none() && !spec.mission.is_empty() {
            out.extend(["--hunt".into(), spec.mission.clone().into(), "--difficulty".into(), difficulty_word(spec.difficulty).into()]);
            if let Some(n) = spec.terrorists {
                out.extend(["--terrorists".into(), n.to_string().into()]);
            }
        }
        if let Some(dir) = &spec.game_dir {
            out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
        }
        return out;
    }
    if !spec.couch.is_empty() {
        let mut out: Vec<OsString> = vec!["--couch".into(), "--hunt".into(), spec.mission.clone().into(), "--difficulty".into(), difficulty_word(spec.difficulty).into()];
        if let Some(n) = spec.terrorists {
            out.extend(["--terrorists".into(), n.to_string().into()]);
        }
        if let Some(plan) = &spec.plan {
            out.extend(["--plan".into(), plan.clone().into_os_string()]);
        }
        for (team, pad) in &spec.couch {
            out.extend(["--seat".into(), format!("{team}={}", pad.0).into()]);
        }
        if spec.backup != crate::net::seats::Backup::None {
            out.extend(["--backup".into(), spec.backup.word().into()]);
        }
        if let Some(dir) = &spec.game_dir {
            out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
        }
        return out;
    }
    let mut out: Vec<OsString> = vec!["--mission".into(), spec.mission.clone().into(), "--difficulty".into(), difficulty_word(spec.difficulty).into()];
    if let Some(plan) = &spec.plan {
        out.extend(["--plan".into(), plan.clone().into_os_string()]);
    }
    if spec.observe {
        out.push("--observe".into());
    }
    if spec.course {
        out.push("--course".into());
    }
    if let Some(n) = spec.terrorists {
        out.extend(["--terrorists".into(), n.to_string().into()]);
    }
    if let Some(n) = spec.team {
        out.extend(["--team".into(), n.to_string().into()]);
    }
    if let Some(dir) = &spec.game_dir {
        out.extend(["--game-dir".into(), dir.clone().into_os_string()]);
    }
    out
}

/// Runs `rr` (the program at `rr`) for `spec` and waits for it to exit
pub fn launch(spec: &LaunchSpec, rr: &Path) -> Outcome {
    launch_with(spec, rr, "", || {})
}

/// The same, calling `started` once the program is running (not when it could not be started)
pub fn launch_with(spec: &LaunchSpec, rr: &Path, attempt: &str, started: impl FnOnce()) -> Outcome {
    // rr writes this start's results under its attempt (`results_file::ATTEMPT_VAR`), and so does any game it starts
    match crate::own_console::quiet(std::process::Command::new(rr).args(command_line(spec))).env(crate::results_file::ATTEMPT_VAR, attempt).spawn() {
        Ok(mut child) => {
            started();
            match child.wait() {
                Ok(status) => Outcome::Finished { code: status.code().unwrap_or(-1) },
                Err(e) => Outcome::FailedToStart(format!("{}: {e}", rr.display())),
            }
        }
        Err(e) => Outcome::FailedToStart(format!("{}: {e}", rr.display())),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_courses_start_says_it_is_one() {
        let spec = LaunchSpec { mission: "m00_x".into(), course: true, ..Default::default() };
        assert_eq!(words(&spec), ["--mission", "m00_x", "--difficulty", "medium", "--course"]);
    }

    #[test]
    fn a_game_started_with_the_extra_stats_asks_rr_for_them() {
        let words = |spec: &LaunchSpec| command_line(spec).into_iter().map(|w| w.to_string_lossy().to_string()).collect::<Vec<_>>();
        let on = LaunchSpec { mission: "CL01".into(), results_stats: true, ..Default::default() };
        assert!(words(&on).contains(&"--results-stats".to_string()), "{:?}", words(&on));
        let menus = LaunchSpec { shell_return: Some("campaign".into()), results_stats: true, ..Default::default() };
        assert!(words(&menus).contains(&"--results-stats".to_string()), "{:?}", words(&menus));
        let off = LaunchSpec { mission: "CL01".into(), ..Default::default() };
        assert!(!words(&off).contains(&"--results-stats".to_string()));
    }
    use super::*;

    #[test]
    fn a_squads_plan_goes_with_the_fullscreen_and_exit_after_words() {
        let spec = LaunchSpec { mission: "cl01_hrc".to_string(), plan: Some("squad.pln".into()), fullscreen: true, exit_after: true, ..Default::default() };
        let words: Vec<String> = command_line(&spec).into_iter().map(|w| w.to_string_lossy().into_owned()).collect();
        let at = words.iter().position(|w| w == "--plan").expect("the plan");
        assert_eq!(words[at + 1], "squad.pln");
        assert!(words.contains(&"--fullscreen".to_string()) && words.contains(&"--exit-after".to_string()));
    }

    #[test]
    fn a_later_mission_opens_the_map_viewer() {
        let spec = LaunchSpec {
            viewer: Some(ViewerSpec {
                install: "Game Files".into(),
                map: "Map/Some Level.map".into(),
                mission: "Mission/Mission A.mis".into(),
            }),
            ..Default::default()
        };
        assert_eq!(words(&spec), ["--later-game", "Game Files", "--later-map",
            "Map/Some Level.map", "--later-mission", "Mission/Mission A.mis"]);
    }

    #[test]
    fn a_walk_names_the_later_game_its_map_and_mission_and_the_game_that_plays_it() {
        let viewer = ViewerSpec { install: "G".into(), map: "m.map".into(), mission: "a.mis".into() };
        let spec = LaunchSpec { viewer: Some(viewer), walk: true, game_dir: Some("B".into()), exit_after: true, ..Default::default() };
        assert_eq!(words(&spec), ["--later-game", "G", "--later-map", "m.map", "--later-mission", "a.mis", "--later-walk", "--game-dir", "B", "--exit-after"]);
    }

    #[test]
    fn a_hunt_on_a_later_map_walks_it_with_the_launchers_hunt_options() {
        let viewer = ViewerSpec { install: "G".into(), map: "m.map".into(), mission: "a.mis".into() };
        let spec = LaunchSpec { viewer: Some(viewer), walk: true, hunt: true, difficulty: Difficulty::Hard, terrorists: Some(12), observe: true, exit_after: true, ..Default::default() };
        assert_eq!(words(&spec), ["--later-game", "G", "--later-map", "m.map", "--later-mission", "a.mis", "--later-walk", "--later-hunt", "--difficulty", "hard", "--terrorists", "12", "--observe", "--exit-after"]);
    }

    fn words(spec: &LaunchSpec) -> Vec<String> {
        command_line(spec).into_iter().map(|w| w.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn the_command_line_names_mission_difficulty_and_plan() {
        let spec = LaunchSpec { mission: "CL16_ASL".into(), difficulty: Difficulty::Easy, plan: Some(PathBuf::from("p/mine.pln")), ..Default::default() };
        assert_eq!(words(&spec), ["--mission", "CL16_ASL", "--difficulty", "easy", "--plan", "p/mine.pln"]);
        let hunt = LaunchSpec { mission: "BT01_THT".into(), difficulty: Difficulty::Hard, terrorists: Some(30), team: Some(0), game_dir: Some(PathBuf::from("g")), ..Default::default() };
        assert_eq!(words(&hunt), ["--mission", "BT01_THT", "--difficulty", "hard", "--terrorists", "30", "--team", "0", "--game-dir", "g"]);
    }

    #[test]
    fn a_campaign_entry_starts_the_menus_on_its_state() {
        let spec = LaunchSpec { shell_return: Some("campaign:at:Alpha:camp0000".into()), mission: "x".into(), game_dir: Some(PathBuf::from("g")), ..Default::default() };
        assert_eq!(words(&spec), ["--shell", "--shell-return", "campaign:at:Alpha:camp0000", "--game-dir", "g"]);
    }

    #[test]
    fn a_campaign_play_state_names_the_squads_plan() {
        // PLAY in a campaign: the state ends with the plan file the launch thread wrote
        let spec = LaunchSpec { shell_return: Some("campaign:play:Alpha:camp0000:CL02.mis".into()), mission: "CL02".into(), plan: Some(PathBuf::from("d/squad-cl02.1-0.pln")), exit_after: true, ..Default::default() };
        assert_eq!(words(&spec), ["--shell", "--shell-return", "campaign:play:Alpha:camp0000:CL02.mis:d/squad-cl02.1-0.pln", "--exit-after"]);
        // Another state never takes the plan
        let at = LaunchSpec { shell_return: Some("campaign:at:Alpha:camp0000".into()), plan: Some(PathBuf::from("p.pln")), ..Default::default() };
        assert_eq!(words(&at), ["--shell", "--shell-return", "campaign:at:Alpha:camp0000"]);
    }

    #[test]
    fn the_launchers_planning_state_names_the_handed_plan() {
        let spec = LaunchSpec { shell_return: Some("launcher_plan:CL01_HRC:hard:-:0".into()), mission: "CL01_HRC".into(), plan: Some(PathBuf::from("d/squad.pln")), exit_after: true, ..Default::default() };
        assert_eq!(words(&spec), ["--shell", "--shell-return", "launcher_plan:CL01_HRC:hard:-:0:d/squad.pln", "--exit-after"]);
    }

    #[test]
    fn fullscreen_and_return_to_the_launcher_add_their_flags_to_a_mission() {
        let spec = LaunchSpec { mission: "RM01_ASL".into(), fullscreen: true, exit_after: true, game_dir: Some(PathBuf::from("g")), ..Default::default() };
        assert_eq!(words(&spec), ["--mission", "RM01_ASL", "--difficulty", "medium", "--game-dir", "g", "--fullscreen", "--exit-after"]);
        let only_full = LaunchSpec { mission: "RM01_ASL".into(), fullscreen: true, ..Default::default() };
        assert_eq!(words(&only_full), ["--mission", "RM01_ASL", "--difficulty", "medium", "--fullscreen"]);
        let only_exit = LaunchSpec { mission: "RM01_ASL".into(), exit_after: true, ..Default::default() };
        assert_eq!(words(&only_exit), ["--mission", "RM01_ASL", "--difficulty", "medium", "--exit-after"]);
    }

    #[test]
    fn the_campaign_entry_and_the_viewer_take_the_options_too() {
        let campaign = LaunchSpec { shell_return: Some("campaign:at:A:f".into()), fullscreen: true, exit_after: true, ..Default::default() };
        assert_eq!(words(&campaign), ["--shell", "--shell-return", "campaign:at:A:f", "--fullscreen", "--exit-after"]);
        let viewer = LaunchSpec {
            viewer: Some(ViewerSpec { install: "G".into(), map: "m.map".into(), mission: "a.mis".into() }),
            fullscreen: true, exit_after: true, ..Default::default()
        };
        assert_eq!(words(&viewer), ["--later-game", "G", "--later-map", "m.map", "--later-mission", "a.mis", "--fullscreen"]);
    }

    #[test]
    fn hosting_and_joining_use_rr_s_network_flags() {
        let host = LaunchSpec { host: true, level: Some("Arena/arena".into()), mission: "ignored".into(), game_dir: Some(PathBuf::from("g")), ..Default::default() };
        assert_eq!(words(&host), ["--host", "--level", "Arena/arena", "--game-dir", "g"]);
        let hunt = LaunchSpec { host: true, mission: "rm05_tht".into(), terrorists: Some(20), ..Default::default() };
        assert_eq!(words(&hunt), ["--host", "--hunt", "rm05_tht", "--difficulty", "medium", "--terrorists", "20"]);
        let join = LaunchSpec { connect: Some("server:4000".into()), fullscreen: true, exit_after: true, ..Default::default() };
        assert_eq!(words(&join), ["--connect", "server:4000", "--fullscreen", "--exit-after"]);
    }

    #[test]
    fn play_on_the_players_page_starts_a_split_screen_hunt() {
        let pad = |s: &str| crate::pad::detect::PadId(s.into());
        let spec = LaunchSpec { mission: "rm05_tht".into(), terrorists: Some(12), plan: Some("squad.pln".into()), couch: vec![(2, pad("serial:A")), (0, pad("path:b"))], exit_after: true, ..Default::default() };
        assert_eq!(words(&spec), ["--couch", "--hunt", "rm05_tht", "--difficulty", "medium", "--terrorists", "12", "--plan", "squad.pln", "--seat", "2=serial:A", "--seat", "0=path:b", "--exit-after"]);
        let men = words(&LaunchSpec { backup: crate::net::seats::Backup::Partner, ..spec });
        assert!(men.windows(2).any(|w| w == ["--backup", "partner"]), "{men:?}");
    }

    #[test]
    fn watch_mode_adds_observe() {
        let spec = LaunchSpec { mission: "RM01_ASL".into(), observe: true, ..Default::default() };
        assert_eq!(words(&spec), ["--mission", "RM01_ASL", "--difficulty", "medium", "--observe"]);
        // A replay plays the recording alone
        let replay = LaunchSpec { play: Some("rec/a.rrd".into()), mission: "RM01_ASL".into(), game_dir: Some("g".into()), exit_after: true, ..LaunchSpec::default() };
        assert_eq!(words(&replay), ["--play", "rec/a.rrd", "--game-dir", "g", "--exit-after"]);
    }

    #[test]
    fn a_launch_that_fails_reports_and_returns() {
        let dir = tempfile::tempdir().unwrap();
        let spec = LaunchSpec { mission: "RM01_ASL".into(), ..Default::default() };
        match launch(&spec, &dir.path().join("no-such-rr")) {
            Outcome::FailedToStart(why) => assert!(why.contains("no-such-rr"), "{why}"),
            other => panic!("expected FailedToStart, got {other:?}"),
        }
    }
}
