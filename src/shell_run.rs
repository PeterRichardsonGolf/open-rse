//! rr's front end: the original's menus (`rogue_reborn::shell`) in a window, with the mouse, the
//! keys and a pad, the interface sounds and the shell's CD tracks. Starting a mission starts rr
//! again with the mission's words and `--from-shell`, and when that game ends it starts the shell
//! again where it left off, as rr's own restart does (session.rs).
//!
//! A shell card of a test list (`shell = "main_menu"`) is staged here too: its steps press pad
//! buttons, keys and clicks a frame each, and its expect lines check the screen, the focus and
//! what the shell would start.

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use glfw::{Action, Context, CursorMode, WindowEvent};
use rogue_reborn::binds::Input;
use rogue_reborn::config::ConfigFile;
use rogue_reborn::cvar::{Kind as CvarKind, Value};
use rogue_reborn::music;
use rogue_reborn::pad::PadOut;
use rogue_reborn::pad::pointer::{Click, Ev};
use rogue_reborn::shell::nav::Dir;
use rogue_reborn::shell::{Cvar, Effect, Shell};
use rogue_reborn::testrun::{self, Step, Test};
use rogue_reborn::testrun_expect::{has_args, Kind};

use crate::args::Args;
use crate::movie_player::MoviePlayer;
use crate::shell_gl::{Fit, ShellGl};
use crate::state::Toggles;

/// Whether rr starts in the shell: asked for, or given nothing to play
pub fn wanted(args: &Args) -> bool {
    args.shell
        || (args.level.is_none() && args.map.is_none() && args.mission.is_none() && !args.demo && args.connect.is_none() && !args.host
            && args.play.is_none() && !args.later_walk && args.testrun.is_none() && args.testrun_setup.is_none() && args.testrun_replay.is_none()
            && args.testrun_regress.is_none() && !args.list_levels && !args.info && args.walk.is_none())
}

/// Whether this start makes a menus file when there is none: one that opens the menu screens, not a
/// demo, a hosted game, a picture or dump run, or a tool
pub fn makes_menus(args: &Args) -> bool {
    wanted(args) && !(args.demo || args.host || args.dump || args.screenshot.is_some() || args.loading_screenshot.is_some() || args.list_levels || args.info || args.testrun_check)
}

/// Before the menu screens open: the files the game reads from its program (its menus and its
/// small tables), made when the game in `root` has none that can be used. What is to be said comes
/// back. `cache` is where the tables go
pub fn game_files(args: &Args, root: &std::path::Path, cache: Option<&std::path::Path>) -> Vec<String> {
    use rogue_reborn::menus_make;
    if !makes_menus(args) {
        return Vec::new();
    }
    // both at once, each on a thread of its own
    let (menus, tables) = std::thread::scope(|s| {
        let tables = s.spawn(|| menus_make::ensure_tables(root, cache));
        let menus = menus_make::start_job(root).map(|rx| rx.recv());
        (menus, tables.join())
    });
    let mut said = Vec::new();
    match menus {
        Some(Ok(Ok(Some(made)))) => said.push(made.says()),
        Some(Ok(Ok(None))) | None => {}
        Some(Ok(Err(why))) => said.push(why.0),
        Some(Err(_)) => said.push("The game's menus could not be made: the work on them stopped without saying why.".to_string()),
    }
    said.extend(tables.unwrap_or_else(|_| Some("The game's tables could not be made: the work on them stopped without saying why.".to_string())));
    // what was read before the file was there is read again
    rogue_reborn::exe_tables::reload();
    said
}

/// The shell card a hidden test run asks for, if it asks for one
pub fn card(args: &Args) -> Option<(String, Test)> {
    let (list, test) = args.testrun_setup.as_ref()?;
    let source = args.testrun.as_deref().filter(|s| !s.is_empty() && !["lint", "regress", "order"].contains(s));
    let lists = testrun::load_lists(source).ok()?;
    let t = lists.iter().find(|l| l.id == *list)?.test(test)?.clone();
    t.shell.is_some().then(|| (list.clone(), t))
}

/// How the shell run ended
pub enum Ended {
    /// It could not run (no menus.toml): the game goes on as before
    NoShell,
    Done,
}

/// What the shell does with a key, a pad button or the mouse's buttons (the quick menu's too)
/// Whether a key's event is it going down (pressed, or held and repeating) or being let go
pub fn key_down(action: Action) -> bool {
    action != Action::Release
}

/// What a key's event is to the menus: down or up, or nothing. Under a movie a key that repeats is
/// no new press, or one held from before would skip it when let go
fn key_event(action: Action, under_movie: bool) -> Option<bool> {
    (!under_movie || action != Action::Repeat).then(|| key_down(action))
}

/// Whether this run plays movies: not a picture or dump run, but for a picture at a time in one
pub fn movies_play(args: &Args) -> bool {
    !args.dump && (args.screenshot.is_none() || args.movie_at.is_some())
}

pub fn route(shell: &mut Shell, input: Input, down: bool) {
    // A movie has every key and button
    if shell.movie_input(input, down) {
        return;
    }
    // The REMAP KEYS window takes the key a row waits for
    if shell.remap_key(input, down) {
        return;
    }
    // Our options pages: Y sets a row back, X held shows the HUD full size
    if shell.options_key(input, down) {
        return;
    }
    // The PLAN page's map keys come first, as the original's key map has them
    if shell.plan_map_key(input, down) {
        return;
    }
    if !down {
        shell.key_up(input);
        return;
    }
    match input {
        Input::Mouse1 => shell.press(),
        // The planning map's right click: pick a waypoint, or aim a SNIPE or COVER one; the pad's X
        // does it at the middle of the map's view
        Input::Mouse2 => {
            shell.right_click();
        }
        Input::PadX => {
            if !shell.plan_new_name() {
                shell.plan_map_aim(None);
            }
        }
        Input::Insert => {
            shell.plan_new_name();
        }
        Input::UpArrow | Input::PadDUp | Input::PadLUp => shell.nav(Dir::Up),
        Input::DownArrow | Input::PadDDown | Input::PadLDown => shell.nav(Dir::Down),
        Input::LeftArrow | Input::PadDLeft | Input::PadLLeft => shell.nav(Dir::Left),
        Input::RightArrow | Input::PadDRight | Input::PadLRight => shell.nav(Dir::Right),
        // Return is a prompt's YES whatever has the focus (its handler); elsewhere a confirm
        Input::Enter | Input::KpEnter => shell.enter(),
        // In a name box a space is a letter of the name
        Input::Space if shell.space_types() => {}
        Input::Space | Input::PadA => shell.confirm(),
        // In the plan files' window Backspace takes a letter off the name
        Input::Backspace if shell.typing() => shell.backspace(),
        Input::Escape | Input::Backspace | Input::PadB => shell.back(),
        // The pad's Back (View) opens the help where F1 does
        Input::F1 => {
            shell.function_key(1);
            shell.f1_help();
        }
        Input::PadView => shell.f1_help(),
        // CUSTOM MISSION's cheat keys (keyboard only)
        Input::F2 => shell.function_key(2),
        Input::F3 => shell.function_key(3),
        Input::F4 => shell.function_key(4),
        Input::F5 => shell.function_key(5),
        Input::F6 => shell.function_key(6),
        Input::F7 => shell.function_key(7),
        Input::F8 => shell.function_key(8),
        Input::F9 => shell.function_key(9),
        Input::F10 => shell.function_key(10),
        Input::F11 => shell.function_key(11),
        Input::F12 => shell.function_key(12),
        // The pad's Menu (Start) closes the quick menu as it opened it
        Input::PadMenu if shell.quick_menu_open() => shell.back(),
        Input::PadLb | Input::PadLbTap | Input::PageUp => shell.tab(-1),
        Input::PadRb | Input::PageDown => shell.tab(1),
        Input::WheelUp => shell.wheel(1.0),
        Input::WheelDown => shell.wheel(-1.0),
        _ => {}
    }
}

/// The pad pointer's events, done as the mouse's are
pub fn pointer_event(shell: &mut Shell, ev: Ev) {
    match ev {
        Ev::Move(at) => shell.pointer_moved(at),
        Ev::Button(Click::Left, down) => route(shell, Input::Mouse1, down),
        Ev::Button(Click::Right, down) => route(shell, Input::Mouse2, down),
        Ev::Scroll(k, seconds) => shell.pointer_scroll(k, seconds),
        Ev::Hide(_) => shell.pointer_hidden(),
    }
}

/// Each setting's Stock as the console takes it: the value its declaration names for Stock, or else its default
pub fn stock_of(console: &rogue_reborn::console::Console<Toggles>) -> HashMap<String, String> {
    console
        .cvars()
        .iter()
        .map(|c| {
            let stock = match c.origin() {
                rogue_reborn::cvar::Origin::Enhancement { original, .. } => original.to_string(),
                _ => c.default().to_string(),
            };
            (c.name.to_string(), stock)
        })
        .collect()
}

/// The console's settings as the options window shows them
pub fn cvars_of(console: &rogue_reborn::console::Console<Toggles>, toggles: &mut Toggles) -> HashMap<String, Cvar> {
    let mut out = HashMap::new();
    for c in console.cvars().iter() {
        let v = match (&c.kind, c.current(toggles)) {
            (CvarKind::Bool { .. }, Value::Bool(b)) => Cvar::Bool(b),
            (CvarKind::Float { min, max, default, .. }, Value::Float(f)) => Cvar::Float { value: f, min: *min, max: *max, default: *default },
            (CvarKind::Int { count, .. }, Value::Int(i)) => {
                let n = count(toggles);
                let choices = if c.choices.len() == n { c.choices.iter().map(|s| s.to_string()).collect() } else { (0..n).map(|k| k.to_string()).collect() };
                Cvar::Int { value: i, choices }
            }
            // A name is shown as a choice from the list (or as its own `choices` show it), and set
            // by its name
            (CvarKind::Name { names, .. }, Value::Name(n)) => {
                let list = names();
                let shown = if c.choices.len() == list.len() { c.choices } else { list };
                Cvar::Name { value: list.iter().position(|x| *x == n).unwrap_or(0), choices: shown.iter().map(|s| s.to_string()).collect(), names: list.iter().map(|s| s.to_string()).collect() }
            }
            // The display's sizes, once a window has asked for them
            (CvarKind::Text { .. }, Value::Text(saved)) if c.name == "video_resolution" => match crate::render::window::resolution_row(saved) {
                Some((sizes, value)) => Cvar::Name { value, choices: sizes.clone(), names: sizes },
                None => continue,
            },
            _ => continue,
        };
        out.insert(c.name.to_string(), v);
    }
    out
}

/// The words rr was started with before `--from-shell`: the options a return to the shell keeps
fn kept_words() -> Vec<String> {
    kept(std::env::args().skip(1).collect())
}

/// The words before `--from-shell` (the mission's come after it), without a `--shell-return` and
/// its state or a `--shell`
fn kept(words: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = words.into_iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            "--from-shell" => break,
            "--shell-return" | "--shell" => {
                if w == "--shell-return" {
                    it.next();
                }
            }
            _ => out.push(w),
        }
    }
    out
}

pub fn os_words(words: &[String]) -> Vec<std::ffi::OsString> {
    words.iter().map(Into::into).collect()
}

/// The game started from the shell has ended: the shell's words, to start it again where it was
pub fn return_to_shell(args: &Args) -> Option<Vec<String>> {
    if args.from_shell.is_none() || args.screenshot.is_some() || args.dump {
        return None;
    }
    Some(shell_words(args, None))
}

/// The words that start the shell again after a game: on `state` (a screen, `main_menu`) or,
/// without one, where the shell that started the game was. A game the shell did not start goes
/// to the shell's main menu (the quick menu's MAIN MENU and ABORT MISSION).
pub fn shell_words(args: &Args, state: Option<&str>) -> Vec<String> {
    let mut words = match &args.from_shell {
        Some(_) => kept_words(),
        None => vec!["--shell".to_string()],
    };
    if let Some(s) = state.or(args.from_shell.as_deref()) {
        words.extend(["--shell-return".to_string(), s.to_string()]);
    }
    words
}

/// Where RETRY PLAN goes back to: the mission's planning, entered as from the mission list (which
/// page it opens on and whether the plan just played is kept are not known yet); none for a game
/// not started with a mission and a plan
pub fn retry_plan_state(args: &Args) -> Option<String> {
    // A campaign mission's planning reloads the mission's save, so the roster is as it was at the mission's start
    if let Some(plan) = args.from_shell.as_deref().and_then(campaign_plan_state) {
        return Some(plan);
    }
    // The launcher's PLAN: its planning again, on the plan as the last one left it
    if let Some(state) = args.from_shell.as_deref().filter(|s| s.starts_with(rogue_reborn::shell::LAUNCHER_PLAN)) {
        return Some(state.to_string());
    }
    let (mission, _) = (args.mission.as_ref()?, args.plan.as_ref()?);
    // Open Training's course and the custom screen's picks, planned again as START planned them
    if let Some(state) = args.from_shell.as_deref().filter(|s| s.starts_with("training:") || s.starts_with("custom_mission:")) {
        return Some(format!("{state}:plan"));
    }
    let difficulty = format!("{:?}", args.difficulty).to_lowercase();
    Some(format!("planning_briefing:{mission}:{difficulty}"))
}

/// The planning of the campaign mission a game was started from (`campaign:at:PACK:FOLDER:MISSION`)
fn campaign_plan_state(from_shell: &str) -> Option<String> {
    let parts: Vec<&str> = from_shell.split(':').collect();
    match parts[..] {
        ["campaign", "at", pack, folder, mission] => Some(format!("campaign:plan:{pack}:{folder}:{mission}")),
        // A LONE WOLF or TERRORIST HUNT
        ["campaign", "one", pack, folder, file] => Some(format!("campaign:oneplan:{pack}:{folder}:{file}")),
        _ => None,
    }
}

/// Whether the program ends with the game instead of starting the shell again: always for EXIT, and
/// with `--exit-after` at every end but RETRY PLAN to a planning (`retry_state`) that there is
pub fn ends_program(exit_after: bool, leaving: Option<&rogue_reborn::shell::Effect>, retry_state: Option<&str>) -> bool {
    use rogue_reborn::shell::Effect;
    match leaving {
        Some(Effect::Quit) => true,
        Some(Effect::RetryPlan) => exit_after && retry_state.is_none(),
        _ => exit_after,
    }
}

/// The words of the shell to start in the ended game's place, if any: the game's way out (`leaving`)
/// and the results' CONTINUE screen (`next_state`) decide, as `ends_program` says
pub fn shell_after(args: &Args, leaving: Option<&rogue_reborn::shell::Effect>, next_state: Option<&str>) -> Option<Vec<String>> {
    use rogue_reborn::shell::Effect;
    let retry_state = retry_plan_state(args);
    if ends_program(args.exit_after, leaving, retry_state.as_deref()) {
        return None;
    }
    match leaving {
        Some(Effect::Quit) => None,
        Some(Effect::MainMenu) => back_to_shell(args, Some("main_menu")),
        Some(Effect::Continue) => back_to_shell(args, next_state),
        // RETRY PLAN: the mission's planning again
        Some(Effect::RetryPlan) => back_to_shell(args, retry_state.as_deref()),
        _ => return_to_shell(args),
    }
}

/// The quick menu's MAIN MENU or ABORT MISSION: the shell's words (`state`: the screen to show)
pub fn back_to_shell(args: &Args, state: Option<&str>) -> Option<Vec<String>> {
    if args.screenshot.is_some() || args.dump {
        return None;
    }
    Some(shell_words(args, state))
}

struct Sounds {
    sound: Option<rogue_reborn::sound::Sound>,
    playing: Option<rodio::Player>,
    /// The briefing's voice while it speaks
    voice: Option<rodio::Player>,
    tracks: Vec<music::Track>,
    /// Where the interface sounds are found: a mod's over data/'s
    dp: rogue_reborn::datapath::DataPath,
}

impl Sounds {
    fn new(args: &Args, dp: &rogue_reborn::datapath::DataPath) -> Sounds {
        // The volumes from the data path too; the sounds themselves are found one by one
        let mut sound = if args.no_sound { None } else { rogue_reborn::sound::Sound::open_on(dp) };
        if let Some(s) = sound.as_mut() {
            s.master = args.volume.unwrap_or(1.0).clamp(0.0, 1.0);
        }
        // The CD's tracks are beside data/, in the game folder
        let tracks = music::find_cd(&dp.root).map(|(_, t)| t).unwrap_or_default();
        Sounds { sound, playing: None, voice: None, tracks, dp: dp.clone() }
    }

    /// The track playing follows the menu music volume at once
    fn set_music_volume(&self, toggles: &Toggles) {
        if let (Some(p), Some(snd)) = (self.playing.as_ref(), self.sound.as_ref()) {
            p.set_volume(snd.master.clamp(0.0, 1.0) * toggles.menu_music_volume.clamp(0.0, 1.0));
        }
    }

    fn effect(&mut self, e: &Effect, toggles: &Toggles) {
        if let Effect::Voice(_) = e {
            self.voice = None;
        }
        let Some(snd) = self.sound.as_mut() else { return };
        snd.levels = toggles.sound_levels;
        match e {
            Effect::Sound(name) => match self.dp.find(&format!("sound/{name}")) {
                Some(path) => snd.play_path(&path, 1.0),
                None => snd.play_as(rogue_reborn::sound::Class::Interface, name, 1.0),
            },
            Effect::TestSound(left) => {
                if let Some((row, file)) = rogue_reborn::sound::test_sound(*left)
                    && let Some(path) = rogue_reborn::langpath::find_with(&format!("sound/{file}"), |r| self.dp.find(r))
                {
                    snd.play_test(row, &path, rogue_reborn::sound::test_level(&toggles.sound_levels, row));
                }
            }
            // The voice at MASTER times SHELL SOUND, set as it starts
            Effect::Voice(Some(name)) => {
                if let Some(level) = rogue_reborn::sound::briefing_voice_level(&toggles.sound_levels)
                    && let Some(path) = rogue_reborn::langpath::find_with(&format!("sound/{name}"), |r| self.dp.find(r))
                {
                    self.voice = snd.play_music(&path, snd.master.clamp(0.0, 1.0) * level, false);
                }
            }
            Effect::MusicStop => self.playing = None,
            Effect::Music { track, looped } => {
                self.playing = None;
                // The CD tracks are on or off, with no volume of the original's: ACTION MUSIC's box and
                // MENU MUSIC's gate them, MASTER does not scale them, and our menu music volume does
                if !(toggles.music && toggles.menu_music) {
                    return;
                }
                match self.tracks.iter().find(|t| t.number == *track) {
                    Some(t) => self.playing = snd.play_music(&t.path, snd.master.clamp(0.0, 1.0) * toggles.menu_music_volume.clamp(0.0, 1.0), *looped),
                    None => eprintln!("shell: no CD track {track} in the music folder"),
                }
            }
            _ => {}
        }
    }
}

/// What a run does with the player's own files
fn players_files(shell: &mut Shell, card: bool, hidden: bool) {
    // A headless run and a card's run read, write and delete nothing of the player's
    shell.hands_off = card || hidden;
    // CUSTOM MISSION's choices of last time
    if !shell.hands_off {
        shell.cm_store = rogue_reborn::testrun::data_dir().map(|d| d.join("custom-mission.txt"));
    }
    if !card {
        // Levels are locked as the campaign saves leave them; the launcher's option unlocks all
        shell.locks.on = true;
        shell.locks.options_file = rogue_reborn::launcher::options::path();
    }
}

/// Draws the loading screen and shows it at once, with art of its own (read again after the
/// game's files are)
fn load_screen(mut context: glfw::PRenderContext, size: std::rc::Rc<std::cell::Cell<(i32, i32)>>) -> rogue_reborn::shell::LoadScreen {
    let mut art: Option<(u32, ShellGl)> = None;
    Box::new(move |shell, draws| {
        // Nothing more to show: the art goes
        let Some(draws) = draws else {
            if let Some((_, mut old)) = art.take() {
                old.release();
            }
            return;
        };
        if art.as_ref().is_none_or(|(read, _)| *read != shell.reloaded) {
            if let Some((_, mut old)) = art.take() {
                old.release();
            }
            art = Some((shell.reloaded, ShellGl::new(shell)));
        }
        if let Some((_, gl)) = art.as_mut() {
            let (w, h) = size.get();
            gl.draw(shell, draws, [w, h]);
            context.swap_buffers();
        }
    })
}

/// Runs the shell until it quits or starts a game; a shell card's run, when `card` is given
pub fn run(args: &mut Args, card: Option<(String, Test)>) -> Ended {
    let mut shell = match Shell::open(&rogue_reborn::gamedata::root_or_here()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("no shell: {e}");
            if let Some((list, t)) = &card {
                eprintln!("the shell card could not be set up: {e}");
                // A check whose scene cannot be had is held (3), as a game card's is
                if args.testrun_check {
                    println!("check {list}/{}: HELD the shell could not be opened: {e}", t.id);
                    std::process::exit(3);
                }
                std::process::exit(1);
            }
            return Ended::NoShell;
        }
    };
    // The custom mission's wins, whose medals its level list shows
    if let Some(p) = rogue_reborn::shell::rewards::path() {
        shell.rewards = rogue_reborn::shell::rewards::Rewards::load(&p);
    }
    // VIEW RESULTS writes the original's results file too (none for a test run's card)
    shell.results_log = rogue_reborn::testrun::data_dir().filter(|_| card.is_none());
    players_files(&mut shell, card.is_some(), args.screenshot.is_some() || args.dump);
    if shell.assets.dp.roots.len() > 1 {
        let names: Vec<String> = shell.assets.dp.roots.iter().map(|r| r.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())).collect();
        println!("shell: searched, first first: {}", names.join(", "));
    }
    // A check plays without a window on screen
    if args.testrun_check && args.screenshot.is_none() && !args.dump {
        args.screenshot = Some(std::env::temp_dir().join(format!("rr-shell-check-{}.png", std::process::id())));
    }
    let hidden = args.screenshot.is_some() || args.dump;
    shell.proof_mode = hidden;
    let (mut glfw, mut window, events) = crate::render::window::open(args);
    window.set_title("Open-RSE");
    // The shell draws its own arrow over the menus, as the original does; the system's is hidden
    window.set_cursor_mode(CursorMode::Hidden);
    shell.cursor = true;
    let mut toggles = Toggles::new(args, 0);
    let mut console = crate::state::console(&mut toggles);
    let mut config = ConfigFile::new(args.config_path());
    let mut out = Vec::new();
    config.load(&mut console, &mut toggles, &mut out);
    out.iter().for_each(|l| eprintln!("{l}"));
    shell.set_cvars(cvars_of(&console, &mut toggles));
    shell.stock = stock_of(&console);
    shell.set_bindings(rogue_reborn::shell::remap::Keys::of_console(&console));
    // The original's own settings, for its options that set nothing of ours (read-only). A
    // hidden run reads them only when RR_WINE_PREFIX names a prefix, so that it shows the same
    // wherever it runs and never the player's own
    if !hidden || std::env::var_os("RR_WINE_PREFIX").is_some() {
        let root = rogue_reborn::gamedata::root_or_here();
        if let Some(prefix) = rogue_reborn::winreg::prefix_for(&root) {
            shell.registry = rogue_reborn::winreg::game_settings(&root, &prefix);
            println!("shell: {} of the original's settings read from the game's prefix", shell.registry.len());
        }
    }
    // The startup language and settings are in: what the shell read is current
    shell.mark_files_read();
    // The loading screen before planning goes on the display from inside the work it stands for
    let size = std::rc::Rc::new(std::cell::Cell::new(window.get_framebuffer_size()));
    shell.load_screen = Some(load_screen(window.render_context(), size.clone()));
    shell.movies_off = !movies_play(args);
    if let Some(state) = &args.shell_return {
        // The launcher's CREDITS with its return to the launcher: their end ends the program
        shell.credits_end_quits = args.exit_after && (state == "credits" || state == "credits:final");
        shell.restore(state);
    }
    if let Some((_, t)) = &card {
        match t.shell.as_deref() {
            Some("options") => shell.open_options(),
            Some(s) if s != "main_menu" => shell.goto(s),
            _ => {}
        }
    }
    let mut sounds = Sounds::new(args, &shell.assets.dp);
    let mut movies = MoviePlayer::default();
    // The movies of a start that goes to the main menu. A return to the shell, the launcher's
    // starts and a card show none
    if args.shell_return.is_none() && card.is_none() {
        shell.play_start_movies();
    }
    let mut pad = if hidden { crate::pad_input::PadInput::default() } else { crate::pad_input::PadInput::on_menus() };
    let mut gl = ShellGl::new(&shell);
    // The shell's files read again (a mod switched): the art and the sounds' places go with them
    let mut reloaded = shell.reloaded;
    let mut last = Instant::now();
    let mut started: Vec<String> = Vec::new();
    let mut quit = false;
    // A card's steps, a frame each; a wait holds for its seconds at 60 frames a second
    let steps: Vec<Step> = card.as_ref().map(|(_, t)| t.steps.clone()).unwrap_or_default();
    let mut step_at = 0usize;
    let mut wait_frames = 0u32;
    let mut frame_no = 0u32;
    let mut dump_wanted = false;
    let mut done_at: Option<u32> = None;
    let clip = args.clip_dir.clone().filter(|_| card.is_some());
    if let Some(dir) = &clip {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut start: Option<Vec<String>> = None;
    let mut tips: Vec<String> = Vec::new();
    while !window.should_close() {
        let dt = if hidden { 1.0 / 60.0 } else { last.elapsed().as_secs_f32().min(0.1) };
        last = Instant::now();
        glfw.poll_events();
        let (fw, fh) = window.get_framebuffer_size();
        size.set((fw, fh));
        let fit = Fit::of([fw, fh]);
        for (_, ev) in glfw::flush_messages(&events) {
            match ev {
                // Alt+Enter switches fullscreen and goes no further
                WindowEvent::Key(key, _, action, mods) if crate::render::window::is_fullscreen_toggle(key, mods) => {
                    if action == Action::Press {
                        crate::render::window::toggle_fullscreen(&mut glfw, &mut window);
                    }
                }
                WindowEvent::Key(key, _, action, _) => {
                    toggles.pad_active = false;
                    if let Some(i) = crate::keys::key_input(key) {
                        // The dump key (F2) works in the menus as in a game
                        if dump_pressed(console.bindings(), i, action == Action::Press) {
                            dump_wanted = true;
                        }
                        if let Some(down) = key_event(action, shell.movie().is_some()) {
                            route(&mut shell, i, down);
                        }
                    }
                }
                WindowEvent::MouseButton(b, action, _) => route(&mut shell, crate::keys::button_input(b), action == Action::Press),
                WindowEvent::CursorPos(x, y) => {
                    pad.mouse_moved();
                    let (ww, wh) = window.get_size();
                    shell.pointer_moved(fit.grid_point([x, y], [ww, wh], [fw, fh]));
                }
                WindowEvent::Scroll(_, y) => shell.wheel(y as f32),
                WindowEvent::Char(ch) => shell.typed(ch),
                _ => {}
            }
        }
        pad.set_menu(shell.pointer_menu());
        let outs = pad.poll(false);
        for ev in pad.take_pointer() {
            pointer_event(&mut shell, ev);
        }
        for o in outs {
            // The right stick's look scrolls a page's text in the menus
            if let PadOut::Look(_, dy) = o {
                shell.stick_scroll(dy);
            }
            if let PadOut::Key(i, down) = o {
                // Whatever pad button marks in a game marks in the menus too
                if dump_pressed(console.bindings(), i, down) {
                    dump_wanted = true;
                }
                toggles.pad_active = true;
                route(&mut shell, i, down);
            }
        }
        shell.framebuffer = [fw, fh];
        shell.strip_mode = crate::quick_menu::video_mode(crate::args::size_of(toggles.video_resolution), &shell.registry);
        shell.pad_labels = args.pad_labels.or_else(|| toggles.pad_active.then(|| pad.labels()));
        // The card's next step
        let mut stepped = false;
        if wait_frames > 0 {
            wait_frames -= 1;
        } else if let Some(s) = steps.get(step_at) {
            stepped = true;
            step_at += 1;
            match s {
                Step::Wait(secs) => wait_frames = (secs * 60.0).round() as u32,
                Step::Pad(i) => route(&mut shell, *i, true),
                Step::Key { input, down } => route(&mut shell, *input, *down),
                Step::Click(at) => {
                    shell.pointer_moved(*at);
                    shell.press();
                    shell.release();
                }
                Step::Point(at) => shell.pointer_moved(*at),
                Step::Console(line) => {
                    let mut out = Vec::new();
                    console.run(&mut toggles, line, &mut out);
                    shell.set_cvars(cvars_of(&console, &mut toggles));
                    shell.set_bindings(rogue_reborn::shell::remap::Keys::of_console(&console));
                }
                _ => {}
            }
        }
        shell.tick(dt);
        // The tips a card has seen, for its tooltip_shown lines
        if let Some((tip, _)) = shell.tooltip().filter(|_| card.is_some()) {
            let tip = tip.to_ascii_lowercase();
            if !tips.contains(&tip) {
                tips.push(tip);
            }
        }
        // A sound asked for twice in one frame plays once (two at once only sound louder)
        let mut sounded: Vec<String> = Vec::new();
        for e in shell.take_effects() {
            match &e {
                Effect::Sound(name) if sounded.contains(name) => {}
                Effect::Sound(name) => {
                    sounded.push(name.clone());
                    sounds.effect(&e, &toggles);
                }
                Effect::Voice(_) => sounds.effect(&e, &toggles),
                Effect::Chosen(names) => config.keep(names),
                Effect::Cvar(line) => {
                    let mut out = Vec::new();
                    console.run(&mut toggles, line, &mut out);
                    out.iter().for_each(|l| println!("{l}"));
                    // The music's volume
                    if line.starts_with("menu_music_volume ") {
                        sounds.set_music_volume(&toggles);
                    }
                }
                Effect::Start(words) => {
                    println!("shell: start rr {}", words.join(" "));
                    started = words.clone();
                    if card.is_none() && !hidden {
                        start = Some(words.clone());
                    }
                }
                Effect::Quit => {
                    println!("shell: quit");
                    quit = true;
                }
                other => {
                    sounds.effect(other, &toggles);
                    // A track that did not start is not one the player hears: the main menu asks again
                    if let Effect::Music { track, .. } = other
                        && sounds.playing.is_none()
                    {
                        shell.cd_refused(*track);
                    }
                }
            }
        }
        shell.follow_game_files();
        if shell.reloaded != reloaded {
            reloaded = shell.reloaded;
            gl.release();
            gl = ShellGl::new(&shell);
            sounds.dp = shell.assets.dp.clone();
        }
        movies.update(&mut shell, sounds.sound.as_mut(), hidden.then_some(1.0 / 60.0));
        match shell.movie() {
            Some(_) => gl.draw_movie(&shell, movies.shown(), [fw, fh]),
            None => gl.draw(&shell, &shell.draw(), [fw, fh]),
        }
        if std::mem::take(&mut dump_wanted) {
            let rgb = crate::opengl::read_framebuffer(fw, fh);
            let settings = crate::settinglog::setting_lines(&crate::settinglog::settings(&console, &mut toggles));
            match write_shell_dump(&shell, &settings, &rgb, fw as u32, fh as u32) {
                Ok(stem) => {
                    let line = crate::debug::dump_saved_line(&stem);
                    println!("{line}");
                    shell.show_debug_notice(line, crate::debug::DUMP_SAID);
                }
                Err(e) => eprintln!("could not write the dump: {e}"),
            }
        }
        if let Some(dir) = &clip {
            if stepped || frame_no == 0 {
                let rgb = crate::opengl::read_framebuffer(fw, fh);
                let _ = rogue_reborn::png::write_png(&dir.join(format!("{:04}.png", step_at)), fw as u32, fh as u32, &rgb);
            }
        }
        frame_no += 1;
        if step_at >= steps.len() && wait_frames == 0 && done_at.is_none() {
            done_at = Some(frame_no);
        }
        // A hidden run takes its picture once the steps are done and the screen has settled: half
        // a second on, and no sooner than the main menu's art has faded in (a second)
        // A picture of a movie waits for its time, or for the movies to be over
        let movie_due = args.movie_at.is_none_or(|at| shell.movie().is_none() || movies.time().is_some_and(|t| t >= at));
        if hidden && movie_due && done_at.is_some_and(|d| frame_no >= (d + 30).max(75)) {
            if let Some(path) = &args.screenshot {
                let rgb = crate::opengl::read_framebuffer(fw, fh);
                match rogue_reborn::png::write_png(path, fw as u32, fh as u32, &rgb) {
                    Ok(()) => println!("wrote {}", path.display()),
                    Err(e) => eprintln!("could not write {}: {e}", path.display()),
                }
            }
            println!("shell: {}", shell.status());
            break;
        }
        if start.is_some() || (quit && card.is_none()) {
            break;
        }
        window.swap_buffers();
    }
    // The window closed on the launcher's planning
    if start.is_none() {
        shell.keep_launcher_plan();
    }
    // The window closed on CUSTOM MISSION: its choices are kept
    if !hidden && shell.screen == "custom_mission" {
        shell.keep_custom_choices();
    }
    // The loading screen holds the window's context: it goes before the window does
    shell.load_screen = None;
    // A hidden run leaves the player's settings alone, as a game's does
    if !hidden && config.unsaved(&console, &mut toggles) {
        let mut out = Vec::new();
        config.save(&console, &mut toggles, &mut out);
        out.iter().for_each(|l| println!("{l}"));
    }
    if let Some((list, t)) = &card {
        finish_card(list, t, &shell, &started, &tips, args);
    }
    if let Some(words) = start {
        let mut all = kept_words();
        all.extend(["--from-shell".to_string(), shell.return_state()]);
        all.extend(words.clone());
        drop(sounds);
        let game = hand_off(&mut glfw, &mut window, &mut gl, &shell, &words, &all, args.exit_after);
        drop(window);
        // Started by the launcher, the program ends with the game, with its exit code
        if let Some(code) = game {
            std::process::exit(code);
        }
    }
    Ended::Done
}

/// The game starts: the shell's own window shows the loading screen and stays up while the game
/// starts, until the game's window has the screen up too (it writes the marker file named in its
/// environment), so the display never goes back to the desktop between the two. `words` is the
/// start line the shell gave, `all` the game's whole command line.
/// With `exit_after` the shell then waits for the game to end, its window hidden, and gives the game's exit code.
fn hand_off(glfw: &mut glfw::Glfw, window: &mut glfw::PWindow, gl: &mut ShellGl, shell: &Shell, words: &[String], all: &[String], exit_after: bool) -> Option<i32> {
    use rogue_reborn::loading;
    let (fw, fh) = window.get_framebuffer_size();
    let (mission, difficulty) = loading::mission_in(words);
    crate::loading_gl::draw(gl, crate::shell_gl::ArtSource::of(shell), mission.as_deref(), difficulty, shell.return_state().starts_with("training:"), [fw, fh]);
    window.swap_buffers();
    glfw.poll_events();
    let marker = loading::handoff_file(std::process::id());
    let _ = std::fs::remove_file(&marker);
    let child = rogue_reborn::relaunch::again_with(&os_words(all), "the game", &[(loading::HANDOFF_ENV, marker.clone().into_os_string())]);
    let Some(mut child) = child else {
        let _ = std::fs::remove_file(&marker);
        gl.release();
        return exit_after.then_some(-1);
    };
    let waited = Instant::now();
    while !loading::handoff_over(marker.exists(), child.try_wait().ok().flatten().is_some(), waited.elapsed()) {
        glfw.poll_events();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = std::fs::remove_file(&marker);
    gl.release();
    if exit_after {
        window.hide();
        glfw.poll_events();
    }
    wait_for_game(&mut child, exit_after)
}

/// With `exit_after` (a launcher started this program and waits for it), the game `child` is waited for: its exit code,
/// so the program ends only when the game does; otherwise None at once
fn wait_for_game(child: &mut std::process::Child, exit_after: bool) -> Option<i32> {
    if !exit_after {
        return None;
    }
    // A game killed by a signal, or one that could not be waited for, is a failed one
    Some(child.wait().ok().and_then(|s| s.code()).unwrap_or(-1))
}

/// The campaign pack a game started from the shell plays in (`from_shell`: the state it was started from)
pub fn game_pack(from_shell: Option<&str>) -> Option<String> {
    // `campaign:at:PACK:FOLDER[:MISSION]`: a campaign mission, or a practice of one
    let mut parts = from_shell?.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(rogue_reborn::shell::campaign_ui::SCREEN), Some("at" | "one"), Some(pack)) if !pack.is_empty() => Some(pack.to_string()),
        _ => None,
    }
}

/// A shell card's verdict: each expect line, PASS or FAIL, as a game's check prints them
fn finish_card(list: &str, t: &Test, shell: &Shell, started: &[String], tips: &[String], args: &Args) {
    let mut ok = true;
    let mut lines = Vec::new();
    for e in &t.expect {
        let pass = match &e.kind {
            Kind::Screen(s) => shell.active() == s,
            Kind::Focus(f) => shell.focus_name().is_some_and(|n| n.to_ascii_lowercase() == *f),
            Kind::Starts(words) => has_args(started, words),
            Kind::Tooltip(w) if w == "none" => shell.tooltip().is_none(),
            Kind::Tooltip(w) => shell.tooltip().is_some_and(|(t, _)| t.to_ascii_lowercase().contains(w.as_str())),
            Kind::TooltipShown(w) => tips.iter().any(|t| t.contains(w.as_str())),
            _ => false,
        };
        ok &= pass;
        lines.push(format!("  {:7} {}", if pass { "pass" } else { "fail" }, e.text));
    }
    if args.testrun_check {
        println!("check {list}/{}: {} ({})", t.id, if ok { "PASS" } else { "FAIL" }, shell.status());
        lines.iter().for_each(|l| println!("{l}"));
        std::process::exit(i32::from(!ok));
    }
    println!("staged shell card {list}/{}: {}", t.id, shell.status());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_uses_the_game_dump_binding_for_keyboard_and_pad() {
        use rogue_reborn::pad::{Btn, Mapper, MapperCfg, PadState};

        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut console = crate::state::console(&mut toggles);
        assert!(dump_pressed(console.bindings(), Input::F2, true));
        assert!(!dump_pressed(console.bindings(), Input::F2, false));
        console.run(&mut toggles, "unbind PAD_MISC", &mut Vec::new());
        assert!(!dump_pressed(console.bindings(), Input::PadMisc, true));
        console.run(&mut toggles, "bind PAD_MISC dump", &mut Vec::new());

        let mut mapper = Mapper::new(MapperCfg { timed: false, ..MapperCfg::default() });
        let pressed = PadState { buttons: Btn::Misc.bit(), ..PadState::default() };
        for (state, expected) in [(pressed, true), (PadState::default(), false)] {
            let dump = mapper.update(&state, 0.0, false).iter().any(|out| {
                matches!(*out, PadOut::Key(input, down) if dump_pressed(console.bindings(), input, down))
            });
            assert_eq!(dump, expected);
        }
    }

    // A headless run and a card's run keep off the player's own files
    #[test]
    fn a_headless_run_and_a_cards_run_keep_off_the_players_files() {
        use rogue_reborn::shell::layout::Menus;
        let dp = rogue_reborn::datapath::DataPath::plain(&std::env::temp_dir().join("rr-shell-run-no-data"));
        for (card, hidden) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut shell = Shell::new(Menus::parse("[screens.main_menu]\n").unwrap(), dp.clone());
            players_files(&mut shell, card, hidden);
            assert_eq!(shell.hands_off, card || hidden, "card {card}, hidden {hidden}");
            assert_eq!(shell.cm_store.is_some(), !card && !hidden && rogue_reborn::testrun::data_dir().is_some(), "card {card}, hidden {hidden}");
        }
    }

    // The pad's pointer does in the menus what the mouse does: RT presses, drags and lets go as the left button, LT is
    // the right button
    #[test]
    fn the_pointers_buttons_are_the_mouses() {
        use rogue_reborn::pad::pointer::{Click, Ev};
        use rogue_reborn::shell::layout::Menus;
        let toml = "[screens.main_menu]\nflow = { 0 = \"goto custom_mission\" }\n[[screens.main_menu.widgets]]\nkind = \"button\"\nid = 0\nx = 100\ny = 100\nw = 40\nh = 20\n[screens.custom_mission]\n";
        let dp = rogue_reborn::datapath::DataPath::plain(&std::env::temp_dir().join("rr-shell-run-no-data"));
        let shell = || {
            let mut s = Shell::new(Menus::parse(toml).unwrap(), dp.clone());
            s.message = None;
            s.goto("main_menu");
            s
        };
        let mut s = shell();
        for ev in [Ev::Move([110.0, 110.0]), Ev::Button(Click::Left, true)] {
            pointer_event(&mut s, ev);
        }
        assert_eq!(s.screen, "main_menu", "a press alone does nothing");
        pointer_event(&mut s, Ev::Button(Click::Left, false));
        assert_eq!(s.screen, "custom_mission");
        // Dragged off the button before it is let go: no click, as with the mouse
        let mut s = shell();
        for ev in [Ev::Move([110.0, 110.0]), Ev::Button(Click::Left, true), Ev::Move([300.0, 300.0]), Ev::Button(Click::Left, false)] {
            pointer_event(&mut s, ev);
        }
        assert_eq!(s.screen, "main_menu");
        // LT goes to the page as the right button, never as a click of the left
        let mut s = shell();
        for ev in [Ev::Move([110.0, 110.0]), Ev::Button(Click::Right, true), Ev::Button(Click::Right, false)] {
            pointer_event(&mut s, ev);
        }
        assert_eq!(s.screen, "main_menu");
        pointer_event(&mut s, Ev::Hide([110.0, 110.0]));
        assert!(s.steered);
    }

    // The pad's Back (View) does what F1 does: the planning page's help
    #[test]
    fn the_pads_back_button_opens_the_help_as_f1_does() {
        use rogue_reborn::shell::layout::Menus;
        let toml = "[screens.planning_briefing]\n[screens.help_window]\n[[screens.help_window.widgets]]\nkind = \"text_button\"\nid = 0\nx = 1\ny = 1\nw = 1\nh = 1\n";
        let dp = rogue_reborn::datapath::DataPath::plain(&std::env::temp_dir().join("rr-shell-run-no-data"));
        for input in [Input::F1, Input::PadView] {
            let mut shell = Shell::new(Menus::parse(toml).unwrap(), dp.clone());
            // (the note that these menus have no main menu)
            shell.message = None;
            shell.goto("planning_briefing");
            route(&mut shell, input, true);
            assert!(shell.prompt.is_some(), "{input:?}");
            route(&mut shell, Input::PadB, true);
            assert!(shell.prompt.is_none(), "{input:?}");
        }
    }

    #[test]
    fn the_function_keys_reach_the_custom_mission_pages_cheat_keys() {
        use rogue_reborn::shell::layout::Menus;
        let toml = "[screens.custom_mission]\n[screens.mission_rewards]\n";
        let dir = std::env::temp_dir().join("rr-shell-run-no-data");
        let mut shell = Shell::new(Menus::parse(toml).unwrap(), rogue_reborn::datapath::DataPath::plain(&dir));
        shell.camp_dir = Some(dir.clone());
        shell.message = None;
        shell.goto("custom_mission");
        for (mark, open) in [(Input::F1, Input::F11), (Input::F3, Input::F11), (Input::F5, Input::F11), (Input::F7, Input::F11)] {
            route(&mut shell, mark, true);
            route(&mut shell, open, true);
            assert_eq!(shell.screen, "mission_rewards", "{mark:?}");
            route(&mut shell, Input::PadB, true);
            assert_eq!(shell.screen, "custom_mission");
            route(&mut shell, Input::F9, true);
        }
    }

    // A launcher game's RETRY PLAN goes to the shell's planning in the game's place: the launcher's
    // wait on the game goes on while the shell runs, and ends with the last game's own end
    #[test]
    fn a_launcher_games_retry_plan_starts_the_shell_in_its_place() {
        use rogue_reborn::shell::Effect;
        let launcher = crate::args::parse(["--mission", "RM06_THT", "--difficulty", "medium", "--plan", "/p/squad.pln", "--exit-after"].iter().map(|w| w.to_string()));
        let words = shell_after(&launcher, Some(&Effect::RetryPlan), None).expect("RETRY PLAN plans the mission again");
        assert!(words.ends_with(&["--shell-return".to_string(), "planning_briefing:RM06_THT:medium".to_string()]), "{words:?}");
        // With --exit-after every other end ends the program, and EXIT always does
        assert_eq!(shell_after(&launcher, Some(&Effect::MainMenu), None), None);
        assert_eq!(shell_after(&launcher, None, None), None);
        let shell = crate::args::parse(["--from-shell", "custom_mission:2:1:0:20", "--mission", "BT02_THT"].iter().map(|w| w.to_string()));
        assert_eq!(shell_after(&shell, Some(&Effect::Quit), None), None);
        assert!(shell_after(&shell, Some(&Effect::MainMenu), None).is_some_and(|w| w.ends_with(&["--shell-return".to_string(), "main_menu".to_string()])));
        assert!(shell_after(&shell, None, None).is_some_and(|w| w.ends_with(&["--shell-return".to_string(), "custom_mission:2:1:0:20".to_string()])));
        // A picture or a dump starts no shell
        let picture = crate::args::parse(["--from-shell", "x", "--screenshot", "s.png"].iter().map(|w| w.to_string()));
        assert_eq!(shell_after(&picture, Some(&Effect::MainMenu), None), None);
    }

    /// The stage `shell_return_child` plays, the folder it marks
    const STAGE: &str = "RR_TEST_SHELL_RETURN_STAGE";
    const FOLDER: &str = "RR_TEST_SHELL_RETURN_FOLDER";

    // The wait the launcher has on its game: a RETRY PLAN to the shell ends it only when the process
    // that took the game's place ends, on Unix the same process
    #[test]
    fn a_shell_return_keeps_the_process_the_launcher_waits_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut game = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "shell_run::tests::shell_return_child", "--test-threads=1", "--nocapture"])
            .env(STAGE, "game")
            .env(FOLDER, dir.path())
            .spawn()
            .unwrap();
        let pid = game.id();
        let status = game.wait().unwrap();
        assert_eq!(status.code(), Some(5), "the wait ends with the shell's own end");
        let said = std::fs::read_to_string(dir.path().join("shell")).expect("the shell ran before the wait ended");
        let (its_pid, words) = said.split_once(' ').unwrap();
        assert!(words.ends_with("--shell-return planning_briefing:RM06_THT:medium"), "{words}");
        if cfg!(unix) {
            assert_eq!(its_pid, pid.to_string(), "the same process");
        }
    }

    // The game the test above starts: its RETRY PLAN takes it to the shell the way main does, by
    // `shell_after` and `relaunch::replace_with` (the shell's words carried to the second stage,
    // which stands for the shell). Run alone (no stage), it does nothing
    #[test]
    fn shell_return_child() {
        let Some(stage) = std::env::var_os(STAGE) else { return };
        let folder = std::path::PathBuf::from(std::env::var_os(FOLDER).unwrap());
        if stage == "game" {
            let launcher = crate::args::parse(["--mission", "RM06_THT", "--difficulty", "medium", "--plan", "/p/squad.pln", "--exit-after"].iter().map(|w| w.to_string()));
            let shell = shell_after(&launcher, Some(&rogue_reborn::shell::Effect::RetryPlan), None).unwrap();
            let words: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
            rogue_reborn::relaunch::replace_with(&words, "the shell again", &[(STAGE, "shell".into()), ("RR_TEST_SHELL_WORDS", shell.join(" ").into())]);
        }
        let words = std::env::var("RR_TEST_SHELL_WORDS").unwrap();
        std::fs::write(folder.join("shell"), format!("{} {words}", std::process::id())).unwrap();
        std::process::exit(5);
    }

    #[test]
    #[cfg(unix)]
    fn a_shell_started_for_the_launcher_ends_with_its_game() {
        let mut child = std::process::Command::new("sh").args(["-c", "sleep 0.3; exit 3"]).spawn().unwrap();
        let at = std::time::Instant::now();
        assert_eq!(wait_for_game(&mut child, true), Some(3), "the game's own exit code");
        assert!(at.elapsed() >= std::time::Duration::from_millis(250), "waited for the game to end");
        let mut child = std::process::Command::new("sh").args(["-c", "sleep 5"]).spawn().unwrap();
        let at = std::time::Instant::now();
        assert_eq!(wait_for_game(&mut child, false), None);
        assert!(at.elapsed() < std::time::Duration::from_secs(2), "without the launcher the shell does not wait");
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_game_from_a_campaign_state_plays_in_its_pack() {
        assert_eq!(game_pack(Some("campaign:at:Rainbow Six:camp0000:CL02.mis")).as_deref(), Some("Rainbow Six"));
        assert_eq!(game_pack(Some("campaign:at:Take Down:camp0001")).as_deref(), Some("Take Down"), "a practice too");
        assert_eq!(game_pack(Some("campaign")), None);
        assert_eq!(game_pack(Some("custom_mission:2:0:0:20")), None);
        assert_eq!(game_pack(None), None);
    }

    #[test]
    fn a_campaign_missions_retry_plan_goes_to_its_planning_and_a_practice_has_none() {
        let mut a = Args::default();
        a.from_shell = Some("campaign:at:Rainbow Six:camp0001:CL02.mis".to_string());
        a.mission = Some("CL02".to_string());
        assert_eq!(retry_plan_state(&a).as_deref(), Some("campaign:plan:Rainbow Six:camp0001:CL02.mis"));
        assert_eq!(campaign_plan_state("campaign:at:Rainbow Six:camp0001"), None);
    }

    #[test]
    fn retry_plan_after_a_one_shot_is_its_planning_again() {
        let mut a = Args::default();
        a.from_shell = Some("campaign:one:Rainbow Six:camp0001:rm01.lwf".to_string());
        assert_eq!(retry_plan_state(&a).as_deref(), Some("campaign:oneplan:Rainbow Six:camp0001:rm01.lwf"));
        assert_eq!(game_pack(a.from_shell.as_deref()).as_deref(), Some("Rainbow Six"));
    }

    #[test]
    fn retry_plan_keeps_the_training_course_and_the_custom_picks() {
        let mut a = Args::default();
        a.mission = Some("m00_ot_office".to_string());
        a.plan = Some("d/mileston.pln".into());
        a.from_shell = Some("training:0:2".to_string());
        assert_eq!(retry_plan_state(&a).as_deref(), Some("training:0:2:plan"));
        a.from_shell = Some("custom_mission:4:7:2:25".to_string());
        assert_eq!(retry_plan_state(&a).as_deref(), Some("custom_mission:4:7:2:25:plan"));
    }

    #[test]
    fn retry_plan_from_the_launchers_planning_goes_back_to_it() {
        let mut a = Args::default();
        a.from_shell = Some("launcher_plan:CL01_HRC:hard:-:0:d/squad.pln".to_string());
        a.mission = Some("CL01_HRC".to_string());
        assert_eq!(retry_plan_state(&a), a.from_shell);
    }

    #[test]
    fn a_key_held_into_a_movie_is_no_new_press() {
        assert_eq!(key_event(Action::Repeat, true), None);
        assert_eq!(key_event(Action::Press, true), Some(true));
        assert_eq!(key_event(Action::Release, true), Some(false));
        assert_eq!(key_event(Action::Repeat, false), Some(true));
    }

    #[test]
    fn only_a_picture_run_asked_for_a_time_in_a_movie_plays_them_unseen() {
        let args = |words: &[&str]| crate::args::parse(words.iter().map(|w| w.to_string()));
        assert!(movies_play(&args(&[])));
        assert!(!movies_play(&args(&["--screenshot", "s.png"])));
        assert!(!movies_play(&args(&["--dump"])));
        assert!(!movies_play(&args(&["--dump", "--movie-at", "20"])));
        assert!(!movies_play(&args(&["--dump", "--screenshot", "s.png", "--movie-at", "20"])));
        assert!(movies_play(&args(&["--screenshot", "s.png", "--movie-at", "20"])));
    }

    #[test]
    fn a_key_let_go_reaches_the_menus_as_up() {
        assert_eq!(key_down(Action::Press), true);
        assert_eq!(key_down(Action::Repeat), true);
        assert_eq!(key_down(Action::Release), false);
    }

    #[test]
    fn the_shell_comes_back_in_the_build_installed_while_the_game_ran() {
        // The quick menu's MAIN MENU from a game the shell did not start, after a new rr was put
        // in place of the running one
        let dir = tempfile::tempdir().unwrap();
        let rr = dir.path().join("rr");
        std::fs::write(&rr, b"new build").unwrap();
        let gone = std::path::PathBuf::from(format!("{} (deleted)", rr.display()));
        let args = crate::args::parse(["--level", "rm05"].iter().map(|w| w.to_string()));
        let words = shell_words(&args, Some("main_menu"));
        assert_eq!(words, ["--shell", "--shell-return", "main_menu"]);
        let list = rogue_reborn::relaunch::programs(Some(gone), &|p: &std::path::Path| p.is_file());
        let mut seen = Vec::new();
        let started = rogue_reborn::relaunch::start(&list, &os_words(&words), &mut |exe, w| {
            seen.push((exe.to_path_buf(), w.to_vec()));
            Ok(())
        });
        assert_eq!(started, Ok(rr.clone()));
        assert_eq!(seen, [(rr, os_words(&words))]);
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    /// What the options menu's HANDLING row shows after a start that read `config`
    fn menu_handling(config: &str) -> String {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut console = crate::state::console(&mut toggles);
        let mut out = Vec::new();
        console.load(&mut toggles, config, "config.cfg", &mut out);
        assert!(out.is_empty(), "{out:?}");
        match cvars_of(&console, &mut toggles).remove("handling") {
            Some(Cvar::Name { value, names, .. }) => names[value].clone(),
            other => panic!("handling is not a pick: {other:?}"),
        }
    }

    /// The config a player's settings all at one of the two presets (every enhancement at its
    /// original or its enhanced value) would save
    fn preset_config(enhanced: bool) -> String {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut console = crate::state::console(&mut toggles);
        let lines: Vec<String> = console.cvars().iter().filter_map(|c| match c.origin() {
            rogue_reborn::cvar::Origin::Enhancement { original, enhanced: e } => Some(format!("{} {}", c.name, rogue_reborn::command::quote(if enhanced { e } else { original }))),
            _ => None,
        }).collect();
        for line in lines {
            console.run(&mut toggles, &line, &mut Vec::new());
        }
        console.config(&mut toggles)
    }

    #[test]
    fn the_menus_dump_has_the_settings_block() {
        let shell = Shell::new(rogue_reborn::shell::layout::Menus::parse("[screens.main_menu]\nshell_mode = 2\n").unwrap(), rogue_reborn::datapath::DataPath::plain(&std::env::temp_dir().join("rr-shell-test-no-data")));
        let mut toggles = Toggles::new(&Args::default(), 0);
        let console = crate::state::console(&mut toggles);
        let lines = crate::settinglog::setting_lines(&crate::settinglog::settings(&console, &mut toggles));
        let text = shell_dump_text(&shell, &lines);
        assert!(text.contains("\nsettings:\n  "), "{text}");
        assert!(text.contains("  handling original\n"), "{text}");
    }

    #[test]
    fn the_menu_shows_the_handling_the_config_saved_with_each_preset_and_with_none() {
        // No config: the setting's default; saved modern or original: that
        assert_eq!(menu_handling(""), "original");
        assert_eq!(menu_handling("handling modern\n"), "modern");
        assert_eq!(menu_handling("fov 100\nhandling modern\nhud_scale 0.9\n"), "modern");
        assert_eq!(menu_handling("handling original\n"), "original");
        // The enhanced preset saves modern, the original one saves nothing for it
        assert_eq!(menu_handling(&preset_config(true)), "modern");
        assert_eq!(menu_handling(&preset_config(false)), "original");
    }

    #[test]
    fn a_return_to_the_shell_keeps_the_options_and_drops_the_mission() {
        // The shell started with options and a state; the game it started has the mission's words
        assert_eq!(kept(words("--config my.cfg --volume 0.5 --shell-return training:1:0 --from-shell training:1:0 --mission m00_rc_double_room_1")), words("--config my.cfg --volume 0.5"));
        assert_eq!(kept(words("--shell --window-size 1920x1080")), words("--window-size 1920x1080"));
    }

    #[test]
    fn a_game_the_shell_did_not_start_goes_to_its_main_menu() {
        let a = Args::default();
        assert_eq!(shell_words(&a, Some("main_menu")), words("--shell --shell-return main_menu"));
        assert_eq!(shell_words(&a, None), words("--shell"));
    }

    #[test]
    fn exit_after_ends_the_program_at_every_end_but_a_retry_with_a_plan_to_plan() {
        use rogue_reborn::shell::Effect;
        let all = [None, Some(Effect::Quit), Some(Effect::MainMenu), Some(Effect::Continue), Some(Effect::Abort), Some(Effect::Retry)];
        for leaving in &all {
            assert!(ends_program(true, leaving.as_ref(), None), "{leaving:?}");
            assert!(ends_program(true, leaving.as_ref(), Some("planning_briefing:x:easy")), "{leaving:?}");
            assert_eq!(ends_program(false, leaving.as_ref(), None), matches!(leaving, Some(Effect::Quit)), "{leaving:?}");
        }
        assert!(!ends_program(true, Some(&Effect::RetryPlan), Some("planning_briefing:x:easy")));
        assert!(ends_program(true, Some(&Effect::RetryPlan), None));
        assert!(!ends_program(false, Some(&Effect::RetryPlan), Some("planning_briefing:x:easy")));
    }

    #[test]
    fn a_starts_line_matches_whole_arguments() {
        let started = words("--mission BT02_THT --difficulty easy --terrorists 20");
        assert!(has_args(&started, "--terrorists 20"));
        assert!(has_args(&started, "--difficulty easy --terrorists 20"));
        assert!(!has_args(&started, "--terrorists 2"), "2 is not 20");
        assert!(!has_args(&started, "--mission BT02"), "a whole argument, not its start");
        assert!(!has_args(&started, "--terrorists easy"));
        assert!(!has_args(&started, ""));
    }

    #[test]
    fn rr_starts_in_the_shell_without_a_level() {
        let mut a = Args::default();
        assert!(wanted(&a));
        a.mission = Some("cl01_tht".to_string());
        assert!(!wanted(&a));
        a = Args { level: Some("rm05".to_string()), ..Args::default() };
        assert!(!wanted(&a));
        a.shell = true;
        assert!(wanted(&a));
        assert!(!wanted(&Args { testrun: Some(String::new()), ..Args::default() }));
    }
}

/// Whether this input going down (`down`) is the dump key: the menus take the game's binding, from
/// the keyboard or a pad alike
fn dump_pressed(bindings: &rogue_reborn::console::Bindings, input: Input, down: bool) -> bool {
    down && bindings.get(input) == Some(rogue_reborn::console::Target::Client(rogue_reborn::console::ClientCommand::Dump))
}

/// A dump of the menus (F2): the frame as `debug/dump-<time>.png`, and beside it what the menus
/// show: the screen, page and focus, the custom mission's picks, the build and the arguments
/// What the menus' dump says: the screen, the picks, the build, the arguments and the saved settings
fn shell_dump_text(shell: &Shell, settings: &[String]) -> String {
    use std::fmt::Write as _;
    let mut t = String::new();
    let _ = writeln!(t, "menus: {}", shell.status());
    let _ = writeln!(t, "screen: {}", shell.screen);
    let _ = writeln!(t, "custom mission: type {} level {} difficulty {}", shell.cm_type, shell.cm_level, shell.cm_difficulty);
    let _ = writeln!(t, "credits slide: {}", shell.slide);
    let _ = writeln!(t, "build: {}", option_env!("GIT_HASH").unwrap_or("unknown"));
    let _ = writeln!(t, "args: {}", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    t.push_str(&crate::settinglog::dump_block(settings));
    t
}

fn write_shell_dump(shell: &Shell, settings: &[String], rgb: &[u8], width: u32, height: u32) -> anyhow::Result<String> {
    std::fs::create_dir_all(rogue_reborn::portable::debug_dir())?;
    let stem = format!("{}/dump-{}", rogue_reborn::portable::debug_dir(), crate::debug::stamp());
    rogue_reborn::png::write_png(Path::new(&format!("{stem}.png")), width, height, rgb)?;
    let t = shell_dump_text(shell, settings);
    std::fs::write(format!("{stem}.txt"), t)?;
    Ok(stem)
}

#[cfg(test)]
mod menus_tests {
    #[test]
    fn a_start_that_opens_the_menus_makes_the_tables_too() {
        let parse = |words: &[&str]| crate::args::parse(words.iter().map(|w| w.to_string()));
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("R6BO.exe"), b"no program").unwrap();
        let said = super::game_files(&parse(&[]), root.path(), Some(cache.path()));
        assert!(said.iter().any(|s| s.starts_with("The tables of R6BO.exe")), "{said:?}");
        assert!(super::game_files(&parse(&["--mission", "M"]), root.path(), Some(cache.path())).is_empty());
    }

    #[test]
    fn only_a_start_that_opens_the_menus_makes_them() {
        let parse = |words: &[&str]| crate::args::parse(words.iter().map(|w| w.to_string()));
        assert!(super::makes_menus(&parse(&[])));
        assert!(super::makes_menus(&parse(&["--shell"])));
        for words in [&["--demo"][..], &["--host"], &["--screenshot", "a.png"], &["--dump"], &["--list-levels"], &["--mission", "M"], &["--demo", "--shell"], &["--shell", "--screenshot", "a.png"]] {
            assert!(!super::makes_menus(&parse(words)), "{words:?}");
        }
    }
}
