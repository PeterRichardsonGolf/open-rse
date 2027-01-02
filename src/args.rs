//! Command-line options; mainly for repeatable headless screenshots.

use std::path::PathBuf;
use rogue_reborn::binds::Input;
use rogue_reborn::impact::Surface;

/// The furthest `--hunt-safe-distance` takes, in metres (ours: far past any level's size)
const MOST_SAFE_METRES: u32 = 1000;

#[derive(Clone, Copy, Default)]
pub enum DarkmapBlend {
    Off,
    // The darkmap multiplies the base texture as it is, as the later engine draws it
    #[default]
    One,
    Two,
}

// Command-line options; mainly for repeatable headless screenshots
#[derive(Default)]
pub struct Args {
    pub later_game: Option<PathBuf>,
    pub later_map: Option<PathBuf>,
    /// --later-mission FILE: a mission's .mis whose placed objects the later-map viewer draws
    pub later_mission: Option<PathBuf>,
    /// Play the later game's level (`--later-walk`) rather than view it
    pub later_walk: bool,
    /// --later-hunt: walk the later game's level with a Terrorist Hunt on it
    pub later_hunt: bool,
    pub darkmap_blend: DarkmapBlend,
    /// --later-env off: ignore the level's .env (fog, far plane, sky) in the later-map viewer
    pub later_env_off: bool,
    /// A level by name, such as rm11 or citystreet_large, found under data/map
    pub level: Option<String>,
    /// A mission by name, such as m00_hr_office_1 (a training scenario) or cl01_hrc: its level,
    /// terrorists and hostages, and its plan's start
    pub mission: Option<String>,
    /// Start the mission from this plan file (the milestone plan the planning pages wrote) instead of
    /// the plan the mission names as its default
    pub plan: Option<PathBuf>,
    /// Start in the original's menus (the shell): what rr does without a level, a mission or a server
    pub shell: bool,
    /// Started from the shell: the screen and choices to go back to when the game ends
    pub from_shell: Option<String>,
    /// The mission is a training course the launcher started (`--course`); the menus' courses are told by `from_shell`
    pub course: bool,
    /// The shell starts on this screen with these choices (what --from-shell carried back)
    pub shell_return: Option<String>,
    pub list_levels: bool,
    /// Print the settings as data (`cvar::Table`), for the launcher's OPTIONS, and quit
    pub cvar_table: bool,
    /// Make the game's menus file from its program file and quit
    pub make_menus: bool,
    /// The program file for --make-menus (default: the game folder's)
    pub exe: Option<PathBuf>,
    /// Join the server at this address (host:port) instead of playing alone
    pub connect: Option<String>,
    /// The side to ask for, in a team game
    pub side: Option<rogue_reborn::sim::Side>,
    /// The name to ask for, joining a game; the server makes one up without it
    pub name: Option<String>,
    /// The party joined with (the players of one PC) and the place in it (par+: splitscreen)
    pub party: Option<u32>,
    pub place: u8,
    /// Start a server for a Team Survival game and join it as the host: on --level (or --map,
    /// or --demo), on this port, with these settings to begin with
    pub host: bool,
    /// With --host: a terrorist hunt played together on this mission (--hunt NAME), of --terrorists of them,
    /// in place of a Team Survival game
    pub hunt: Option<String>,
    /// Start a split-screen hunt (see `split`): `--hunt`, `--plan`, and a `--seat TEAM=PAD` for each player
    pub couch: bool,
    pub seats: Vec<crate::split::Seat>,
    /// The men who come along with a couch's players
    pub backup: rogue_reborn::net::seats::Backup,
    /// One of a split screen's windows: played with this controller alone, at this place on the screen, without a border
    pub couch_pad: Option<rogue_reborn::pad::detect::PadId>,
    pub window_at: Option<[i32; 2]>,
    pub port: Option<u16>,
    pub round_time: Option<String>,
    pub base_pair: Option<String>,
    pub no_friendly_fire: bool,
    pub max_players: Option<String>,
    /// Make the connection to the server worse, to see how the game copes: milliseconds each
    /// way, milliseconds of jitter, and the share of datagrams lost (0 to 1)
    pub sim_latency: f64,
    pub sim_jitter: f64,
    pub sim_loss: f32,
    /// Record the game to this file, to play back with --play. On a server, what the player saw
    /// (see net::record), which `rrsrv --check` plays back; M marks a moment in it.
    pub record: Option<PathBuf>,
    /// Play back a recorded game, which starts as it did when recorded
    pub play: Option<PathBuf>,
    /// The built-in box room instead of a level from the game
    pub demo: bool,
    /// Characters standing in the demo room (0 to 8, default 8), or the most a level places
    /// at its spawn points. Not counting you. Mission terrorists are not capped.
    pub npcs: Option<usize>,
    /// How many teammates play with you in a mission playing alone (three by default on a level
    /// with a mission, none elsewhere; 0 for none)
    pub team: Option<usize>,
    /// How many terrorists a Terrorist Hunt or Lone Wolf mission places (up to 30, or up to
    /// `mission::HUNT_MOST` uncapped; 30 without it)
    pub terrorists: Option<usize>,
    /// Ours: a hunt's terrorists start at least this many metres from the team's start
    /// (`--hunt-safe-distance`, the `hunt_safe_distance` setting without it; 0 is off)
    pub hunt_safe_distance: Option<u32>,
    /// Ours: a hunt may take more terrorists than the original's limits (`--hunt-uncapped`, the
    /// `hunt_uncapped` setting without it)
    pub hunt_uncapped: Option<bool>,
    /// A hunt's terrorists start in fire teams (`--hunt-teams`, the `hunt_teams` setting without it)
    pub hunt_teams: Option<bool>,
    pub map: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    /// Draws the loading screen the mission would show, hidden, saves it as a picture and quits
    /// before anything is loaded (`--loading-screenshot`, with the mission's own flags)
    pub loading_screenshot: Option<PathBuf>,
    /// A headless picture of the menus at a start, its movies played up to this many seconds into one
    pub movie_at: Option<f64>,
    /// How far into its turning the logo is in that picture, in milliseconds (`--loading-at`)
    pub loading_at_ms: u64,
    /// The map's first making shown this far on that picture (`--loading-percent`)
    pub loading_percent: Option<u8>,
    pub pos: Option<[f32; 3]>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub textured: bool,
    pub no_sky: bool,
    /// With --screenshot: the picture without the HUD (the launcher's mission pictures)
    pub no_hud: bool,
    pub portals: bool,
    /// Draw everything at full brightness, as before the level's light files were read
    pub flat_light: bool,
    /// The original's gamma for the 3D world (its ActionGammaValue; below 1 darkens, as its slider
    /// does). Without it the `gamma` setting decides, and that starts at 0.9.
    pub gamma: Option<f32>,
    /// Color each room's geometry and report the rooms the player is in
    pub rooms: bool,
    /// Write the F2 debug dump on the first frame and exit
    pub dump: bool,
    /// Draw every room instead of only the ones visible through portals
    pub no_cull: bool,
    /// Draw each room once for each path of portals it is seen through, cut at each portal
    /// and masked to its opening (the drawing before the rectangles), instead of whole
    /// within the screen rectangle of its portals as the original engine does
    pub portal_paths: bool,
    /// Draw the faces turned away from the camera too. By default they are left out (but
    /// for two-sided materials), as the original engine does.
    pub no_cull_backs: bool,
    /// Start with every door this far open (0 shut, 1 open)
    pub doors_open: Option<f32>,
    /// Rooms to leave out of the drawing, to find which one a stray surface belongs to
    pub hide_rooms: Vec<u32>,
    pub collisions: bool,
    /// How the level's soft sprites (shadows, light pools) are drawn: 0 as shipped, see `SPRITE_MODES`
    pub sprite_mode: u8,
    pub first_person: bool,
    /// Take no harm from anything, and don't flinch
    pub god: bool,
    /// For taking screenshots: Shift orbits the third-person view, and pictures leave out the debug text
    pub cinematic: bool,
    pub info: bool,
    pub spawn_zone: Option<String>,
    pub seed: Option<u64>,
    /// Which of the mission's difficulty files says where its terrorists are
    pub difficulty: rogue_reborn::mission::Difficulty,
    pub model: Option<PathBuf>,
    pub no_models: bool,
    pub no_sound: bool,
    /// Grenades each player starts with when playing alone (a server or a replay says for itself)
    pub grenades: Option<u32>,
    /// Master volume, 0.0..=1.0
    pub volume: Option<f32>,
    pub actor: Option<String>,
    pub model_yaw: Option<f32>,
    pub no_blink: bool,
    pub eyes_closed: bool,
    pub anim: Option<String>,
    pub anim_fps: Option<f32>,
    /// Frame rate cap (also turns vsync off)
    pub max_fps: Option<f32>,
    /// The game's install folder, the one with data/ in it
    pub game_dir: Option<PathBuf>,
    /// Fill the primary monitor, at --resolution or the monitor's own mode
    pub fullscreen: bool,
    /// A game the shell started ends the program when it ends, except for RETRY PLAN, instead of
    /// going back to the shell's menus (what the launcher asks for)
    pub exit_after: bool,
    /// Keep the extra stats for the results file this run, whatever the saved setting says (`--results-stats`, the
    /// launcher's own option)
    pub results_stats: bool,
    /// The window's size (1280x1024 without it), or the screen mode with --fullscreen: from
    /// --resolution, or its older name --window-size
    pub resolution: Option<[u32; 2]>,
    pub anim_frame: Option<f32>,
    // Mission spawn point to use, counting from 1
    pub spawn: Option<usize>,
    pub speed_scale: Option<f32>,
    // Multiplies the playback rate of the movement animations (default 1.5)
    pub anim_scale: Option<f32>,
    // Overrides for the player's movement set: slot=motion (walk, run, back, left, right, walk_left, walk_right, idle, fire, reload, reload_empty, throw, turn, crouch_down, stand_up, and crouch_ before idle, walk, run, back, left, right, reload, reload_empty, turn)
    pub player_anims: Vec<(String, String)>,
    pub third_person: bool,
    /// The mission starts in the original's observer mode: the EXECUTE page's WATCH MODE box ticked
    /// (all teams under the AI, no one controlled)
    pub observe: bool,
    // Moves the weapon in the hand, in the weapon model's axes (x right, -y forward, z up)
    pub weapon_offset: Option<[f32; 3]>,
    /// Draw the weapon in front of the camera in first person (the original game had no such view)
    #[cfg(feature = "viewmodel")]
    pub viewmodel: bool,
    /// Start with the lag meter shown (L toggles it while connected)
    pub lag_meter: bool,
    /// Bullet holes drawn for the surface hit, with splinters, sparks and dust, instead of the game sprites
    pub realistic_decals: bool,
    /// Treat every wall as this surface (wood, metal, concrete, earth, soft), to preview bullet holes
    pub decal_surface: Option<Surface>,
    /// How far the held weapon is moved from its class's place, in view units: right, up, forward
    #[cfg(feature = "viewmodel")]
    pub viewmodel_offset: Option<[f32; 3]>,
    pub view_orbit: f32,
    pub view_dist: Option<f32>,
    /// A fixed camera for pictures: x, y, z in map space, then yaw and pitch (--view-fixed)
    pub view_fixed: Option<[f32; 5]>,
    /// A dev camera at character n<i> (true) or player p<i> (false), from above it with ",top" (--view-actor)
    pub view_actor: Option<(bool, usize, bool)>,
    /// A picture of every moment due in a span of game time, for frame sequences: the folder, the
    /// seconds between pictures, and from when to when (--frames DIR EVERY FROM TO)
    pub frames: Option<(PathBuf, f32, f32, f32)>,
    pub hold: Option<String>,
    // Hold W for this many frames and print the position trace
    pub walk: Option<u32>,
    // Keys to press and release on given frames (--keys)
    pub keys: Vec<(Input, u32, Option<u32>)>,
    // Text to type on given frames (--type FRAME:TEXT)
    pub typed: Vec<(u32, String)>,
    // Console lines to run at startup (--exec)
    pub exec: Vec<String>,
    // The config file to load and save in place of the usual one (--config)
    pub config: Option<PathBuf>,
    /// Play the test lists (--testrun): empty for the lists with tests not done, `lint` to check
    /// them, `order` to print the cards a precheck plays in a session's order, or a list file or folder
    pub testrun: Option<String>,
    /// Where a test run goes on after a restart, which a restart adds itself (see testrun::queue_word)
    pub testrun_at: Option<String>,
    /// Stage one test's scene without a window on screen, to see that it stages what its card
    /// says (--testrun-setup LIST TEST, with --screenshot or --dump)
    pub testrun_setup: Option<(String, String)>,
    /// With --testrun-setup: play the scene through without anyone looking, measure its expect
    /// lines, and end with the result as the exit status (--testrun-check LIST TEST)
    pub testrun_check: bool,
    /// With --testrun-check: a card played first, to its end and with no report, so the checked
    /// card follows it as it does in a session (--after LIST:TEST)
    pub testrun_after: Option<(String, String)>,
    /// Play the recording of a test scene again, without a window on screen (--testrun-replay FILE
    /// or a mark's folder, with --screenshot or --dump)
    pub testrun_replay: Option<PathBuf>,
    /// Write a scene fixed as a regression test (--testrun regress LIST TEST)
    pub testrun_regress: Option<(String, String)>,
    /// With --testrun-setup: show the card in this phase once the scene is staged (--testrun-preview
    /// showing|armed|fail|keys|note|summary), to see the card with the pad on it, the tag panel,
    /// the on-screen keyboard, the note box or the summary without keys
    pub testrun_preview: Option<String>,
    /// Name the pad's buttons on the card as this pad has them printed, as if it were in use
    /// (--pad-labels steam|xbox|playstation)
    pub pad_labels: Option<rogue_reborn::testrun_keys::PadLabels>,
    /// Print what --testrun-setup and --testrun-check find as one line of JSON
    pub json: bool,
    /// With --testrun-check: save a picture every --clip-every seconds of game time over the whole
    /// scene into this folder, with a contact sheet (--clip DIR)
    pub clip_dir: Option<PathBuf>,
    pub clip_every: Option<f32>,
    /// With --testrun-check: write the scene's last frame, without the card, to this file (--ref-frame FILE)
    pub ref_frame: Option<PathBuf>,
    /// Write what the teammates and terrorists do to events.jsonl
    pub telemetry: bool,
    /// Keep no events file (a game writes one by default; a hidden run only with --telemetry)
    pub no_telemetry: bool,
    /// Leave out the level's own terrorists, as a test scene asks
    pub no_terrorists: bool,
    /// Sim rules a test scene turns off for its own game (`rules_off` of a card), by name
    pub rules_off: Vec<String>,
    /// A test scene played again: whether its hunt's terrorists ran their teams' drawn rules of engagement, as the scene
    /// was played (`testrun_replay::Header::hunt_rule`), read before the game starts so that they are made so
    pub scene_hunt_roe: Option<bool>,
    /// A test scene played again: whether its hunt's terrorists started in fire teams
    pub scene_hunt_teams: Option<bool>,
    /// The scene to play back was made before magazine pouches added to the guns: the plan's own magazines alone
    pub scene_no_pouches: bool,
    /// The scene to play back was made before teams started in file: its terrorists and hostages stand side by side
    pub scene_side_by_side: bool,
    /// The scene to play back was made before the hidden hunt starts: its terrorists are drawn as they were then
    pub scene_hunt_in_sight: bool,
    // Positions of the --exec, --keys and --type words. A restart drops them so they run only
    // once.
    pub once: Vec<usize>,
}

// Counts the words taken, so that --exec, --keys and --type can record their positions
struct Words<I> {
    words: I,
    taken: usize,
    // A word looked at and put back
    back: Option<String>,
}

impl<I: Iterator<Item = String>> Iterator for Words<I> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        let word = self.back.take().or_else(|| self.words.next());
        self.taken += usize::from(word.is_some());
        word
    }
}

impl<I: Iterator<Item = String>> Words<I> {
    // The next word, unless it is an option
    fn unless_option(&mut self) -> Option<String> {
        let word = self.next()?;
        if word.starts_with("--") {
            self.taken -= 1;
            self.back = Some(word);
            return None;
        }
        Some(word)
    }
}

// Each item is KEY:FROM-TO or KEY:FROM. The key goes down on frame FROM and up on frame TO.
// Without TO it never goes up, which suits the wheel.
pub fn parse_keys(text: &str) -> Vec<(Input, u32, Option<u32>)> {
    let one = |item: &str| {
        let (key, frames) = item.split_once(':')?;
        let input = Input::from_name(key)?;
        Some(match frames.split_once('-') {
            Some((from, to)) => {
                let (from, to) = (from.parse().ok()?, to.parse().ok()?);
                if to < from {
                    return None;
                }
                (input, from, Some(to))
            }
            None => (input, frames.parse().ok()?, None),
        })
    };
    text.split(',').filter(|item| !item.is_empty()).filter_map(|item| {
        let key = one(item);
        if key.is_none() {
            eprintln!("--keys expects KEY:FROM-TO or KEY:FROM, not {item:?}");
        }
        key
    }).collect()
}

impl Args {
    /// Whether the mission was entered as a training course
    pub fn course(&self) -> bool {
        self.course || self.from_shell.as_deref().is_some_and(|s| s.starts_with("training:"))
    }

    /// The player's config file: --config's, else the usual one. A hidden run (--screenshot or --dump)
    /// has none unless --config names one, so it cannot change the player's file.
    pub fn config_path(&self) -> Result<PathBuf, String> {
        match &self.config {
            Some(path) => Ok(path.clone()),
            None if self.screenshot.is_some() || self.dump => Err("a --screenshot or --dump run uses the defaults unless --config names a file".to_string()),
            None => rogue_reborn::config::default_path(),
        }
    }

    /// The gamma the level is lit and its textures are made with: --gamma's, else none (1) when the
    /// saved `use_action_gamma` setting is off, as the original starts a level, else the `gamma`
    /// setting saved in the config file, else the original's 0.9
    pub fn gamma_to_use(&self) -> f32 {
        self.gamma
            .or_else(|| (rogue_reborn::config::saved_value(&self.config_path(), "use_action_gamma").as_deref() == Some("0")).then_some(1.0))
            .or_else(|| rogue_reborn::config::saved_value(&self.config_path(), "gamma")?.parse().ok().filter(|g: &f32| g.is_finite() && *g > 0.0))
            .unwrap_or(rogue_reborn::lighting::DEFAULT_GAMMA)
    }

    /// The size the window opens at: --resolution's, else the saved RESOLUTION, else None (the
    /// monitor's own mode in fullscreen, the usual size in a window)
    pub fn window_resolution(&self) -> Option<[u32; 2]> {
        self.resolution.or_else(|| size_of(&rogue_reborn::config::saved_value(&self.config_path(), "video_resolution")?))
    }

    /// The saved TEXTURE FILTERING (0 to 5) and MIP SKIP settings the level's textures are made with
    pub fn texture_options(&self) -> (usize, bool) {
        let saved = |name: &str| rogue_reborn::config::saved_value(&self.config_path(), name);
        let filtering = saved("texture_filtering")
            .and_then(|v| v.parse().ok().or_else(|| crate::state::TEXTURE_FILTERING_NAMES.iter().position(|n| n.eq_ignore_ascii_case(&v))))
            .filter(|&n: &usize| n < crate::state::TEXTURE_FILTERING_NAMES.len());
        (filtering.unwrap_or(rogue_reborn::texture_options::DEFAULT_FILTERING), saved("mip_skip").and_then(|v| rogue_reborn::cvar::parse_bool(&v)) == Some(true))
    }
}

/// `n16`, `p0,top`: who the dev camera is put at, and whether from above
fn parse_view_actor(v: &str) -> Option<(bool, usize, bool)> {
    let (who, top) = match v.split_once(',') {
        Some((w, "top")) => (w, true),
        Some(_) => return None,
        None => (v, false),
    };
    let npc = match who.chars().next()? {
        'n' => true,
        'p' => false,
        _ => return None,
    };
    Some((npc, who[1..].parse().ok()?, top))
}

pub fn parse_gamma(value: Option<&str>) -> Option<f32> {
    let gamma = value.and_then(|v| v.parse::<f32>().ok()).filter(|g| g.is_finite() && *g > 0.0);
    if gamma.is_none() {
        eprintln!("--gamma expects a number above 0, not {}; using the gamma setting", value.unwrap_or("nothing"));
    }
    gamma
}

/// What `rr --help` prints: the ways to start, not every option
const USAGE: &str = "usage: rr [options]
  (no level)            open the original's menus
  --level NAME          play a level (rm05, cl11, ...)
  --mission NAME        play a mission file (BT02_THT, m00_...)
  --difficulty D        easy, medium or hard
  --terrorists N        how many terrorists in a hunt or lone wolf (1 to 30; 30 without it)
  --hunt-safe-distance M  a hunt's terrorists start at least M metres from the team (0: off)
  --hunt-uncapped       a hunt may take more terrorists than the original allows (up to 120)
  --hunt-teams          a hunt's terrorists start in fire teams
  --map PATH            load a map file directly
  --later-game DIR      the SoAF or Ghost Recon install for the free-fly viewer
  --later-map PATH      view a later RSE map with WASD, Space/Ctrl and mouse look; a pad: left stick moves,
                        right stick/trackpad/gyro look, bumpers up/down, L-stick click or L-trigger faster, Back quits
  --later-mission FILE  later-map viewer: also draw the .mis file's placed objects (and the level's foliage)
  --later-env on|off    later-map viewer: apply the level's .env fog, far plane and sky (default on)
  --darkmap-blend MODE  later-map baked lighting: 1x (default, as the game draws it), 2x, or off
  --view-fixed X,Y,Z,YAW,PITCH  fix the view in the map's coordinates
  --view-actor n<I>|p<I>[,top]   fix the view behind character I (or player I), or above it with ,top
  --host / --connect A  network play
  --party N --place N   with --connect: the players of one PC come as party N, each with his own place (0 to 3)
  --couch               a hunt for up to four on this screen: --hunt NAME, --plan FILE and
                        a --seat TEAM=PAD for each player (the launcher starts it);
                        --backup none|partner|full brings the plan's men along
  --hunt NAME           with --host: a terrorist hunt together on that mission (--terrorists N,
                        --difficulty D)
  --screenshot FILE     render hidden, save a picture, quit
  --no-hud              with it, leave the HUD out of the picture
  --loading-screenshot FILE  the mission's loading screen as a picture, quit
  --loading-at MS       with it, how far into the logo's turning the picture is
  --dump                print the level's state, quit
  --testrun [LIST]      the test-run cards (lint: check the lists; order: print the precheck's order)
  --list-levels         list the levels
  --cvar-table          print the settings as data (the launcher's OPTIONS read it), quit
  --make-menus          make data/menus.toml from the game folder's program file, say so, quit
  --exe FILE            the program file for --make-menus
  --config PATH         use this config file
  --game-dir DIR        the game's install folder
  --fullscreen          fill the primary monitor
  --exit-after          end the program when a game ends, instead of going back to the menus
  --results-stats       keep the extra stats for the results file this run (not saved)
  --resolution WxH      the window or screen mode size (older name: --window-size)";

/// "1920x1080" or "1920,1080" as a size; None for anything else
pub fn size_of(text: &str) -> Option<[u32; 2]> {
    let (w, h) = text.split_once(['x', 'X', ','])?;
    let (w, h): (u32, u32) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    (w > 0 && h > 0).then_some([w, h])
}

// A size, given as the value of `flag`
fn parse_resolution(flag: &str, value: Option<&str>) -> Option<[u32; 2]> {
    let size = value.and_then(size_of);
    if size.is_none() {
        eprintln!("{flag} expects WxH or W,H, such as 1920x1080, not {}", value.unwrap_or("nothing"));
    }
    size
}

pub fn parse_args() -> Args {
    parse(std::env::args().skip(1))
}

/// "1920,0" as a place on the screen; a monitor left of or above the first has negative ones
fn place_of(text: &str) -> Option<[i32; 2]> {
    let (x, y) = text.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

pub fn parse(words: impl Iterator<Item = String>) -> Args {
    let mut args = Args { first_person: true, textured: true, ..Args::default() };
    let mut it = Words { words, taken: 0, back: None };
    let mut window_size = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--map" => args.map = it.next().map(PathBuf::from),
            "--later-game" => args.later_game = Some(it.unless_option().unwrap_or_default().into()),
            "--later-map" => args.later_map = Some(it.unless_option().unwrap_or_default().into()),
            // Walk the later game's level as a game, where the map viewer only looks at it
            "--later-walk" => args.later_walk = true,
            "--later-hunt" => (args.later_walk, args.later_hunt) = (true, true),
            "--later-mission" => args.later_mission = Some(it.unless_option().unwrap_or_default().into()),
            "--later-env" => {
                args.later_env_off = match it.unless_option().as_deref() {
                    Some("on") => false,
                    Some("off") => true,
                    _ => {
                        eprintln!("--later-env expects on or off");
                        std::process::exit(2);
                    }
                };
            }
            "--darkmap-blend" => {
                args.darkmap_blend = match it.unless_option().as_deref() {
                    Some("1x") => DarkmapBlend::One,
                    Some("2x") => DarkmapBlend::Two,
                    Some("off") => DarkmapBlend::Off,
                    _ => {
                        eprintln!("--darkmap-blend expects 1x, 2x or off");
                        std::process::exit(2);
                    }
                };
            }
            "--level" => args.level = it.next(),
            "--mission" => args.mission = it.next(),
            "--plan" => args.plan = it.next().map(PathBuf::from),
            "--shell" => args.shell = true,
            "--from-shell" => args.from_shell = it.next(),
            "--course" => args.course = true,
            "--shell-return" => args.shell_return = it.next(),
            "--list-levels" => args.list_levels = true,
            "--cvar-table" => args.cvar_table = true,
            "--make-menus" => args.make_menus = true,
            "--exe" => args.exe = it.unless_option().map(PathBuf::from),
            "--connect" => args.connect = it.next(),
            "--side" => args.side = it.next().and_then(|s| rogue_reborn::sim::Side::named(&s)),
            "--name" => args.name = it.next(),
            "--party" => args.party = it.next().and_then(|v| v.parse().ok()),
            "--place" => args.place = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--host" => args.host = true,
            "--hunt" => args.hunt = it.next(),
            "--couch" => args.couch = true,
            "--backup" => args.backup = it.next().as_deref().and_then(rogue_reborn::net::seats::Backup::from_word).unwrap_or_default(),
            "--seat" => args.seats.extend(it.next().as_deref().and_then(crate::split::Seat::parse)),
            "--couch-pad" => args.couch_pad = it.next().map(rogue_reborn::pad::detect::PadId),
            "--window-at" => args.window_at = it.next().as_deref().and_then(place_of),
            "--port" => args.port = it.next().and_then(|v| v.parse().ok()),
            "--round-time" => args.round_time = it.next(),
            "--base-pair" => args.base_pair = it.next(),
            "--no-friendly-fire" => args.no_friendly_fire = true,
            "--max-players" => args.max_players = it.next(),
            "--sim-latency" => args.sim_latency = it.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0,
            "--sim-jitter" => args.sim_jitter = it.next().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0,
            "--sim-loss" => args.sim_loss = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100.0,
            "--record" => args.record = it.next().map(PathBuf::from),
            "--play" => args.play = it.next().map(PathBuf::from),
            "--demo" => {
                args.demo = true;
                // The player is always the first of the demo room's spawn points
                args.spawn = Some(1);
            }
            "--testrun" => {
                let source = it.unless_option().unwrap_or_default();
                if source == "regress" {
                    match (it.unless_option(), it.unless_option()) {
                        (Some(list), Some(test)) => args.testrun_regress = Some((list, test)),
                        _ => {
                            eprintln!("--testrun regress expects a list and a test");
                            std::process::exit(2);
                        }
                    }
                }
                args.testrun = Some(source);
            }
            "--testrun-at" => args.testrun_at = it.next(),
            "--testrun-setup" => match (it.next(), it.next()) {
                (Some(list), Some(test)) => args.testrun_setup = Some((list, test)),
                _ => {
                    eprintln!("--testrun-setup expects a list and a test");
                    std::process::exit(2);
                }
            },
            "--testrun-check" => match (it.next(), it.next()) {
                (Some(list), Some(test)) => {
                    args.testrun_setup = Some((list, test));
                    args.testrun_check = true;
                }
                _ => {
                    eprintln!("--testrun-check expects a list and a test");
                    std::process::exit(2);
                }
            },
            "--after" => match it.next().as_deref().and_then(|w| w.split_once(':')) {
                Some((list, test)) if !list.is_empty() && !test.is_empty() => args.testrun_after = Some((list.to_string(), test.to_string())),
                _ => {
                    eprintln!("--after expects LIST:TEST");
                    std::process::exit(2);
                }
            },
            "--testrun-replay" => match it.next() {
                Some(path) => args.testrun_replay = Some(PathBuf::from(path)),
                None => {
                    eprintln!("--testrun-replay expects a recording or a mark's folder");
                    std::process::exit(2);
                }
            },
            "--testrun-preview" => match it.next().filter(|p| ["showing", "armed", "fail", "keys", "note", "summary"].contains(&p.as_str()) || p == "picker" || p.starts_with("picker:")) {
                Some(phase) => args.testrun_preview = Some(phase),
                None => {
                    eprintln!("--testrun-preview expects showing, armed, fail, keys, note, summary or picker (picker:failed opens it on a filter, picker:all:text with a search)");
                    std::process::exit(2);
                }
            },
            "--pad-labels" => match it.next().as_deref().and_then(rogue_reborn::testrun_keys::PadLabels::parse) {
                Some(labels) => args.pad_labels = Some(labels),
                None => {
                    eprintln!("--pad-labels expects steam, xbox or playstation");
                    std::process::exit(2);
                }
            },
            "--json" => args.json = true,
            "--clip" => args.clip_dir = it.next().map(PathBuf::from),
            "--ref-frame" => args.ref_frame = it.next().map(PathBuf::from),
            "--clip-every" => args.clip_every = it.next().and_then(|v| v.parse().ok()).filter(|s: &f32| s.is_finite() && *s > 0.0),
            "--telemetry" => args.telemetry = true,
            "--no-telemetry" => args.no_telemetry = true,
            "--npcs" => args.npcs = it.next().and_then(|v| v.parse().ok()),
            "--team" => args.team = it.next().and_then(|v| v.parse().ok()),
            "--terrorists" => args.terrorists = it.next().and_then(|v| v.parse().ok()),
            "--hunt-safe-distance" => {
                let metres = it.next().and_then(|v| v.parse().ok()).filter(|&m: &u32| m <= MOST_SAFE_METRES);
                if metres.is_none() { eprintln!("--hunt-safe-distance expects whole metres, 0 to {MOST_SAFE_METRES}"); }
                args.hunt_safe_distance = metres;
            }
            "--hunt-uncapped" => args.hunt_uncapped = Some(true),
            "--hunt-teams" => args.hunt_teams = Some(true),
            "--screenshot" => args.screenshot = it.next().map(PathBuf::from),
            "--movie-at" => args.movie_at = it.next().and_then(|s| s.parse().ok()),
            "--loading-screenshot" => args.loading_screenshot = it.next().map(PathBuf::from),
            "--loading-at" => args.loading_at_ms = it.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "--loading-percent" => args.loading_percent = it.next().and_then(|s| s.parse().ok()),
            "--pos" => {
                let v: Vec<f32> = it.next().unwrap_or_default()
                    .split(',').filter_map(|n| n.parse().ok()).collect();
                if v.len() == 3 {
                    args.pos = Some([v[0], v[1], v[2]]);
                } else {
                    eprintln!("--pos expects x,y,z");
                }
            }
            "--yaw" => args.yaw = it.next().and_then(|v| v.parse().ok()),
            "--pitch" => args.pitch = it.next().and_then(|v| v.parse().ok()),
            "--textured" => args.textured = true,
            "--wireframe" => args.textured = false,
            "--no-sky" => args.no_sky = true,
            "--no-hud" => args.no_hud = true,
            "--portals" => args.portals = true,
            "--collisions" => args.collisions = true,
            "--sprite-mode" => args.sprite_mode = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--rooms" => args.rooms = true,
            "--dump" => args.dump = true,
            "--no-cull" => args.no_cull = true,
            "--portal-paths" => args.portal_paths = true,
            "--no-cull-backs" => args.no_cull_backs = true,
            "--doors-open" => args.doors_open = it.next().and_then(|v| v.parse().ok()),
            "--hide-rooms" => args.hide_rooms = it.next().map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default(),
            "--info" => args.info = true,
            "--spawn-zone" => args.spawn_zone = it.next(),
            "--model" => args.model = it.next().map(PathBuf::from),
            "--no-models" => args.no_models = true,
            "--no-sound" => args.no_sound = true,
            "--grenades" => args.grenades = it.next().and_then(|v| v.parse().ok()),
            "--volume" => args.volume = it.next().and_then(|v| v.parse().ok()),
            "--actor" => args.actor = it.next(),
            "--model-yaw" => args.model_yaw = it.next().and_then(|v| v.parse().ok()),
            "--no-blink" => args.no_blink = true,
            "--eyes-closed" => args.eyes_closed = true,
            "--anim" => args.anim = it.next(),
            "--game-dir" => args.game_dir = it.next().map(PathBuf::from),
            "--fullscreen" => args.fullscreen = true,
            "--exit-after" => args.exit_after = true,
            "--results-stats" => args.results_stats = true,
            "--resolution" => args.resolution = parse_resolution(&a, it.next().as_deref()),
            // The older name of --resolution: the same size, used when --resolution is not given
            "--window-size" => window_size = parse_resolution(&a, it.next().as_deref()),
            "--max-fps" => args.max_fps = it.next().and_then(|v| v.parse().ok()).filter(|f: &f32| *f > 0.0),
            "--anim-fps" => args.anim_fps = it.next().and_then(|v| v.parse().ok()),
            "--third-person" => args.third_person = true,
            "--observe" => args.observe = true,
            "--view-orbit" => args.view_orbit = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0),
            "--view-dist" => args.view_dist = it.next().and_then(|v| v.parse().ok()),
            "--view-actor" => {
                let v = it.next().unwrap_or_default();
                args.view_actor = parse_view_actor(&v);
                if args.view_actor.is_none() {
                    eprintln!("--view-actor expects n<number> or p<number>, then ,top if wanted (got {v:?})");
                }
            }
            "--view-fixed" => {
                let v: Vec<f32> = it.next().unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
                match <[f32; 5]>::try_from(v) {
                    Ok(v) => args.view_fixed = Some(v),
                    Err(_) => eprintln!("--view-fixed expects x,y,z,yaw,pitch"),
                }
            }
            "--frames" => {
                let (dir, every, from, to) = (it.next(), it.next(), it.next(), it.next());
                let num = |v: Option<String>| v.and_then(|v| v.parse::<f32>().ok());
                match (dir, num(every), num(from), num(to)) {
                    (Some(d), Some(e), Some(f), Some(t)) if e > 0.0 => args.frames = Some((PathBuf::from(d), e, f, t)),
                    _ => eprintln!("--frames expects DIR EVERY FROM TO (seconds of game time)"),
                }
            }
            #[cfg(feature = "viewmodel")]
            "--viewmodel" => args.viewmodel = true,
            "--lag-meter" => args.lag_meter = true,
            "--realistic-decals" => args.realistic_decals = true,
            "--decal-surface" => {
                args.decal_surface = match it.next().unwrap_or_default().to_ascii_lowercase().as_str() {
                    "wood" => Some(Surface::Wood),
                    "metal" => Some(Surface::Metal),
                    "concrete" => Some(Surface::Concrete),
                    "earth" => Some(Surface::Earth),
                    "soft" => Some(Surface::Soft),
                    other => {
                        eprintln!("--decal-surface expects wood, metal, concrete, earth or soft, not {other:?}");
                        None
                    }
                };
            }
            #[cfg(feature = "viewmodel")]
            "--viewmodel-offset" => {
                let v: Vec<f32> = it.next().unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
                if v.len() == 3 { args.viewmodel_offset = Some([v[0], v[1], v[2]]); } else { eprintln!("--viewmodel-offset expects right,up,forward (view units)"); }
            }
            "--weapon-offset" => {
                let v: Vec<f32> = it.next().unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
                if v.len() == 3 { args.weapon_offset = Some([v[0], v[1], v[2]]); } else { eprintln!("--weapon-offset expects x,y,z"); }
            }
            "--hold" => args.hold = it.next(),
            "--player-anim" => {
                let v = it.next().unwrap_or_default();
                match v.split_once('=') {
                    Some((k, m)) => args.player_anims.push((k.to_string(), m.to_string())),
                    None => eprintln!("--player-anim expects slot=motion"),
                }
            }
            "--anim-scale" => args.anim_scale = it.next().and_then(|v| v.parse().ok()),
            "--speed-scale" => args.speed_scale = it.next().and_then(|v| v.parse().ok()),
            "--spawn" => args.spawn = it.next().and_then(|v| v.parse().ok()),
            "--anim-frame" => args.anim_frame = it.next().and_then(|v| v.parse().ok()),
            "--seed" => args.seed = it.next().and_then(|v| v.parse().ok()),
            "--difficulty" => match it.next().and_then(|v| rogue_reborn::mission::Difficulty::parse(&v)) {
                Some(d) => args.difficulty = d,
                None => eprintln!("--difficulty expects easy, medium or hard"),
            },
            "--gamma" => args.gamma = parse_gamma(it.next().as_deref()),
            "--flat-light" => args.flat_light = true,
            "--first-person" => args.first_person = true,
            "--free-fly" => args.first_person = false,
            "--god" => args.god = true,
            "--cinematic" => args.cinematic = true,
            "--walk" => args.walk = it.next().and_then(|v| v.parse().ok()),
            "--keys" => {
                let at = it.taken - 1;
                args.keys = parse_keys(&it.next().unwrap_or_default());
                args.once.extend(at..it.taken);
            }
            "--exec" => {
                let at = it.taken - 1;
                args.exec.extend(it.next());
                args.once.extend(at..it.taken);
            }
            // Without its file, the player's own config would be used in its place
            "--config" => match it.next() {
                Some(path) => args.config = Some(PathBuf::from(path)),
                None => {
                    eprintln!("--config expects a file");
                    std::process::exit(2);
                }
            },
            "--type" => {
                let at = it.taken - 1;
                let word = it.next().unwrap_or_default();
                match word.split_once(':').and_then(|(frame, text)| Some((frame.parse().ok()?, text.to_string()))) {
                    Some(typed) => args.typed.push(typed),
                    None => eprintln!("--type expects FRAME:TEXT, not {word:?}"),
                }
                args.once.extend(at..it.taken);
            }
            // Without a level rr opens the menus in a window, so asking for help must not get there
            "--help" | "-h" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            other => eprintln!("ignoring unknown argument: {other}"),
        }
    }
    // A walk needs the player's body, even with --free-fly
    if args.walk.is_some() {
        args.first_person = true;
    }
    // --resolution wins over its older name, whichever comes first
    args.resolution = args.resolution.or(window_size);
    args
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_game_is_a_training_courses_by_the_way_it_was_started() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert!(!parse_words(&["--mission", "m00_x"]).course(), "a file's name says nothing");
        assert!(!parse_words(&["--mission", "m00_x", "--from-shell", "custom_mission:0:0:1:20"]).course());
        assert!(parse_words(&["--mission", "m00_x", "--from-shell", "training:0:1"]).course(), "the menus' TRAINING");
        assert!(parse_words(&["--mission", "m00_x", "--course"]).course(), "the launcher's");
    }

    #[test]
    fn the_saved_texture_settings_read_as_the_console_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.cfg");
        std::fs::write(&file, format!("mip_skip \"TRUE\"\ntexture_filtering \"{}\"\n", crate::state::TEXTURE_FILTERING_NAMES[1].to_uppercase())).unwrap();
        let args = parse(["--config".to_string(), file.display().to_string()].into_iter());
        assert_eq!(args.texture_options(), (1, true));
    }

    #[test]
    fn make_menus_takes_the_program_file_it_is_given() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        let a = parse_words(&["--make-menus", "--exe", "a b.exe"]);
        assert!(a.make_menus);
        assert_eq!(a.exe.as_deref(), Some(std::path::Path::new("a b.exe")));
        let a = parse_words(&["--make-menus"]);
        assert!(a.make_menus && a.exe.is_none() && !parse_words(&[]).make_menus);
    }

    #[test]
    fn the_extra_stats_are_on_for_the_run_only_when_asked() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert!(!parse_words(&["--mission", "x"]).results_stats);
        assert!(parse_words(&["--mission", "x", "--results-stats"]).results_stats);
    }
    use super::*;

    #[test]
    fn a_resolution_is_w_by_h() {
        assert_eq!(parse_resolution("--resolution", Some("1920x1080")), Some([1920, 1080]));
        assert_eq!(parse_resolution("--resolution", Some("800X600")), Some([800, 600]));
        assert_eq!(parse_resolution("--resolution", Some("2560,1440")), Some([2560, 1440]));
        for bad in [None, Some(""), Some("1920"), Some("0x600"), Some("ax600"), Some("800x600x2")] {
            assert_eq!(parse_resolution("--resolution", bad), None, "{bad:?}");
        }
    }

    #[test]
    fn exit_after_is_off_unless_given() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert!(!parse_words(&["--mission", "x"]).exit_after);
        assert!(parse_words(&["--mission", "x", "--exit-after"]).exit_after);
    }

    #[test]
    fn a_hunt_on_a_later_level_walks_it() {
        let args = parse(["--later-hunt".to_string()].into_iter());
        assert!(args.later_hunt && args.later_walk);
    }

    // --window-size is the older name of --resolution: one size, and --resolution wins in any order
    // --view-actor puts the dev camera at character n<i> or player p<i>, ",top" from above it
    #[test]
    fn the_view_actor_names_a_character_or_a_player() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert_eq!(parse_words(&["--view-actor", "n16"]).view_actor, Some((true, 16, false)));
        assert_eq!(parse_words(&["--view-actor", "p0,top"]).view_actor, Some((false, 0, true)));
        assert_eq!(parse_words(&["--view-actor", "x3"]).view_actor, None);
        assert_eq!(parse_words(&[]).view_actor, None);
    }

    #[test]
    fn the_saved_video_resolution_is_the_window_size_unless_the_command_line_names_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.cfg");
        let with = |text: &str, words: &[&str]| {
            std::fs::write(&file, text).unwrap();
            let config = ["--config".to_string(), file.display().to_string()];
            parse(config.into_iter().chain(words.iter().map(|w| w.to_string()))).window_resolution()
        };
        assert_eq!(with("", &[]), None, "nothing saved: the size the window has always had");
        assert_eq!(with("video_resolution \"1920x1080\"\n", &[]), Some([1920, 1080]));
        assert_eq!(with("video_resolution \"1920x1080\"\n", &["--resolution", "800x600"]), Some([800, 600]));
        assert_eq!(with("video_resolution \"\"\n", &[]), None);
        assert_eq!(with("video_resolution \"wide\"\n", &[]), None);
    }

    #[test]
    fn the_window_size_is_the_resolution_by_its_older_name() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert_eq!(parse_words(&["--window-size", "1920x1080"]).resolution, Some([1920, 1080]));
        assert_eq!(parse_words(&["--resolution", "800,600"]).resolution, Some([800, 600]));
        assert_eq!(parse_words(&["--resolution", "800x600", "--window-size", "1024x768"]).resolution, Some([800, 600]));
        assert_eq!(parse_words(&["--window-size", "1024x768", "--resolution", "800x600"]).resolution, Some([800, 600]));
        assert_eq!(parse_words(&["--window-size", "wide", "--fullscreen"]).resolution, None);
        assert!(parse_words(&["--window-size", "wide", "--fullscreen"]).fullscreen);
    }

    #[test]
    fn later_env_is_on_unless_turned_off() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert!(!parse_words(&[]).later_env_off);
        assert!(!parse_words(&["--later-env", "on"]).later_env_off);
        assert!(parse_words(&["--later-env", "off"]).later_env_off);
    }

    #[test]
    fn a_bad_gamma_is_left_to_the_setting() {
        for bad in [None, Some("0"), Some("-1"), Some("NaN"), Some("inf"), Some("abc")] {
            assert_eq!(parse_gamma(bad), None, "{bad:?}");
        }
        assert_eq!(parse_gamma(Some("1.6")), Some(1.6));
        assert_eq!(parse_gamma(Some("5")), Some(5.0));
    }

    #[test]
    fn the_levels_textures_are_made_with_the_saved_filtering_and_mip_skip() {
        let dir = std::env::temp_dir().join(format!("rr-texture-options-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.cfg");
        let with = |text: &str| {
            std::fs::write(&file, text).unwrap();
            Args { config: Some(file.clone()), ..Args::default() }.texture_options()
        };
        assert_eq!(with(""), (5, false), "nothing saved: the best, whole");
        assert_eq!(with("texture_filtering 5\nmip_skip 1\n"), (5, true));
        assert_eq!(with("texture_filtering 0\nmip_skip 0\n"), (0, false));
        assert_eq!(with("texture_filtering 77\n"), (5, false), "no such choice");
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn the_level_is_lit_with_no_gamma_when_use_action_gamma_is_saved_off() {
        let dir = std::env::temp_dir().join(format!("rr-gamma-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.cfg");
        let with = |text: &str, gamma: Option<f32>| {
            std::fs::write(&file, text).unwrap();
            Args { config: Some(file.clone()), gamma, ..Args::default() }.gamma_to_use()
        };
        assert_eq!(with("gamma 1.2\nuse_action_gamma 1\n", None), 1.2);
        assert_eq!(with("gamma 1.2\nuse_action_gamma 0\n", None), 1.0, "off: the table is the identity");
        assert_eq!(with("gamma 1.2\n", None), 1.2, "not saved: on, as the original's");
        assert_eq!(with("use_action_gamma 0\n", Some(1.6)), 1.6, "--gamma still decides");
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn keys_by_frame() {
        assert_eq!(parse_keys("W:0-60,mouse1:10-20,MWHEELUP:5"), [(Input::W, 0, Some(60)), (Input::Mouse1, 10, Some(20)), (Input::WheelUp, 5, None)]);
        assert_eq!(parse_keys("NOSUCH:1,W:x,W,W:60-10,W:3"), [(Input::W, 3, None)]);
        assert!(parse_keys("").is_empty());
    }

    #[test]
    fn a_screenshot_can_leave_the_hud_out() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert!(parse_words(&["--mission", "x", "--no-hud", "--screenshot", "a.png"]).no_hud);
        assert!(!parse_words(&["--screenshot", "a.png"]).no_hud);
    }

    #[test]
    fn the_test_run_options() {
        let parse_words = |words: &[&str]| parse(words.iter().map(|w| w.to_string()));
        assert_eq!(parse_words(&["--testrun"]).testrun.as_deref(), Some(""));
        assert_eq!(parse_words(&["--testrun", "--god"]).testrun.as_deref(), Some(""));
        assert!(parse_words(&["--testrun", "--god"]).god);
        assert_eq!(parse_words(&["--testrun", "lint"]).testrun.as_deref(), Some("lint"));
        assert_eq!(parse_words(&["--testrun", "test-runs/a.toml", "--god"]).testrun.as_deref(), Some("test-runs/a.toml"));
        let a = parse_words(&["--testrun-setup", "ai-teammates", "follow-corridor", "--screenshot", "x.png", "--telemetry"]);
        assert_eq!(a.testrun_setup, Some(("ai-teammates".to_string(), "follow-corridor".to_string())));
        assert!(a.telemetry && a.screenshot.is_some());
        assert_eq!(parse_words(&["--testrun-at", "a/b@1"]).testrun_at.as_deref(), Some("a/b@1"));
        let a = parse_words(&["--testrun", "x.toml", "--testrun-check", "regress", "a-b", "--json"]);
        assert_eq!((a.testrun.as_deref(), a.testrun_setup, a.testrun_check, a.json), (Some("x.toml"), Some(("regress".to_string(), "a-b".to_string())), true, true));
        let a = parse_words(&["--testrun-setup", "a", "b", "--testrun-check", "a", "b", "--clip", "out/clip", "--clip-every", "0.25"]);
        assert_eq!((a.clip_dir.as_deref(), a.clip_every), (Some(std::path::Path::new("out/clip")), Some(0.25)));
        assert_eq!(parse_words(&["--clip-every", "0"]).clip_every, None);
        let a = parse_words(&["--testrun", "regress", "ai-teammates", "hold-position", "--god"]);
        assert_eq!((a.testrun_regress, a.god), (Some(("ai-teammates".to_string(), "hold-position".to_string())), true));
        let a = parse_words(&["--testrun-setup", "testrun", "tags-in-one-step", "--testrun-preview", "fail", "--pad-labels", "playstation", "--screenshot", "x.png"]);
        assert_eq!((a.testrun_preview.as_deref(), a.pad_labels), (Some("fail"), Some(rogue_reborn::testrun_keys::PadLabels::PlayStation)));
        assert_eq!((parse_words(&["--testrun"]).testrun_preview, parse_words(&["--testrun"]).pad_labels), (None, None));
        let a = parse_words(&["--testrun-check", "testrun", "same-level-b", "--after", "testrun:same-level-a"]);
        assert_eq!((a.testrun_after, a.testrun_check), (Some(("testrun".to_string(), "same-level-a".to_string())), true));
        assert_eq!(parse_words(&["--testrun"]).testrun_after, None);
        let a = parse_words(&["--testrun-replay", "marks/0001-a-b", "--screenshot", "x.png"]);
        assert_eq!(a.testrun_replay, Some(PathBuf::from("marks/0001-a-b")));
        // `order` is a word like `lint`: the lists are the usual ones
        assert_eq!(parse_words(&["--testrun", "order"]).testrun.as_deref(), Some("order"));
        let a = parse_words(&["--testrun", "test-runs", "--testrun-check", "l", "t", "--ref-frame", "frames/l/t.png", "--json"]);
        assert_eq!((a.ref_frame, a.testrun_check, a.json), (Some(PathBuf::from("frames/l/t.png")), true, true));
        assert_eq!(parse_words(&["--testrun"]).ref_frame, None);
        // The word put back is counted where it is, for the words that act once
        let a = parse_words(&["--testrun", "--exec", "restart"]);
        assert_eq!((a.exec, a.once), (vec!["restart".to_string()], vec![1, 2]));
    }

    #[test]
    fn a_window_of_a_pc_with_several_players_says_its_party_and_place() {
        let args = parse(["--connect", "HOST", "--party", "7", "--place", "3"].iter().map(|w| w.to_string()));
        assert_eq!((args.party, args.place), (Some(7), 3));
        assert_eq!(parse(std::iter::empty()).party, None, "a player on his own says none");
    }

    #[test]
    fn the_words_that_act_once_are_found_where_they_are_options() {
        let words = ["--name", "--exec", "--host", "--exec", "restart", "--keys", "F3:0", "--textured", "--type", "9:bind K \"toggle r_sky\""];
        let args = parse(words.iter().map(|w| w.to_string()));
        assert_eq!(args.name.as_deref(), Some("--exec"));
        assert!(args.host);
        assert_eq!(args.exec, ["restart"]);
        assert_eq!(args.typed, [(9, "bind K \"toggle r_sky\"".to_string())]);
        assert_eq!(args.once, [3, 4, 5, 6, 8, 9]);
    }
}
