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
use rogue_reborn::shell::nav::Dir;
use rogue_reborn::shell::{Cvar, Effect, Shell};
use rogue_reborn::testrun::{self, Step, Test};
use rogue_reborn::testrun_expect::{has_args, Kind};

use crate::args::Args;
use crate::shell_gl::{Fit, ShellGl};
use crate::state::Toggles;

/// Whether rr starts in the shell: asked for, or given nothing to play
pub fn wanted(args: &Args) -> bool {
    args.shell
        || (args.level.is_none() && args.map.is_none() && args.mission.is_none() && !args.demo && args.connect.is_none() && !args.host
            && args.play.is_none() && args.testrun.is_none() && args.testrun_setup.is_none() && args.testrun_replay.is_none()
            && args.testrun_regress.is_none() && !args.list_levels && !args.info && args.walk.is_none())
}

/// The shell card a hidden test run asks for, if it asks for one
pub fn card(args: &Args) -> Option<(String, Test)> {
    let (list, test) = args.testrun_setup.as_ref()?;
    let source = args.testrun.as_deref().filter(|s| !s.is_empty() && *s != "lint" && *s != "regress");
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
pub fn route(shell: &mut Shell, input: Input, down: bool) {
    if !down {
        if input == Input::Mouse1 {
            shell.release();
        }
        return;
    }
    match input {
        Input::Mouse1 => shell.press(),
        Input::UpArrow | Input::PadDUp | Input::PadLUp => shell.nav(Dir::Up),
        Input::DownArrow | Input::PadDDown | Input::PadLDown => shell.nav(Dir::Down),
        Input::LeftArrow | Input::PadDLeft | Input::PadLLeft => shell.nav(Dir::Left),
        Input::RightArrow | Input::PadDRight | Input::PadLRight => shell.nav(Dir::Right),
        // Return is a prompt's YES whatever has the focus (its handler); elsewhere a confirm
        Input::Enter | Input::KpEnter => shell.enter(),
        Input::Space | Input::PadA => shell.confirm(),
        Input::Escape | Input::Backspace | Input::PadB => shell.back(),
        // The pad's Menu (Start) closes the quick menu as it opened it
        Input::PadMenu if shell.quick_menu_open() => shell.back(),
        Input::PadLb | Input::PadLbTap | Input::PageUp => shell.tab(-1),
        Input::PadRb | Input::PageDown => shell.tab(1),
        Input::WheelUp => shell.wheel(1.0),
        Input::WheelDown => shell.wheel(-1.0),
        _ => {}
    }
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

fn spawn(words: &[String]) {
    match std::env::current_exe() {
        Ok(exe) => {
            if let Err(e) = std::process::Command::new(exe).args(words).spawn() {
                eprintln!("could not start rr {}: {e}", words.join(" "));
            }
        }
        Err(e) => eprintln!("cannot find rr to start again: {e}"),
    }
}

/// The game started from the shell has ended: the shell again, where it was
pub fn return_to_shell(args: &Args) {
    if args.from_shell.is_none() || args.screenshot.is_some() || args.dump {
        return;
    }
    spawn(&shell_words(args, None));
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

/// The quick menu's MAIN MENU or ABORT MISSION: the shell again (`state`: the screen to show)
pub fn back_to_shell(args: &Args, state: Option<&str>) {
    if args.screenshot.is_some() || args.dump {
        return;
    }
    spawn(&shell_words(args, state));
}

struct Sounds {
    sound: Option<rogue_reborn::sound::Sound>,
    playing: Option<rodio::Player>,
    tracks: Vec<music::Track>,
    /// Where the interface sounds are found: a mod's over data/'s
    dp: rogue_reborn::datapath::DataPath,
}

impl Sounds {
    fn new(args: &Args, dp: &rogue_reborn::datapath::DataPath) -> Sounds {
        // soundvol.txt from the data path too; the sounds themselves are found one by one
        let dir = dp.find("sound/soundvol.txt").and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| dp.root.join("data/sound"));
        let mut sound = if args.no_sound { None } else { rogue_reborn::sound::Sound::open(dir) };
        if let Some(s) = sound.as_mut() {
            s.master = args.volume.unwrap_or(1.0).clamp(0.0, 1.0);
        }
        // The CD's tracks are beside data/, in the game folder
        let tracks = music::find_cd(&dp.root).map(|(_, t)| t).unwrap_or_default();
        Sounds { sound, playing: None, tracks, dp: dp.clone() }
    }

    fn effect(&mut self, e: &Effect, toggles: &Toggles) {
        let Some(snd) = self.sound.as_mut() else { return };
        match e {
            Effect::Sound(name) => match self.dp.find(&format!("sound/{name}")) {
                Some(path) => snd.play_path(&path, 1.0),
                None => snd.play(name, 1.0),
            },
            Effect::Music { track, looped } => {
                self.playing = None;
                if !toggles.music {
                    return;
                }
                match self.tracks.iter().find(|t| t.number == *track) {
                    Some(t) => self.playing = snd.play_music(&t.path, music::volume(toggles.music_volume, snd.master), *looped),
                    None => eprintln!("shell: no CD track {track} in the music folder"),
                }
            }
            _ => {}
        }
    }
}

/// Runs the shell until it quits or starts a game; a shell card's run, when `card` is given
pub fn run(args: &mut Args, card: Option<(String, Test)>) -> Ended {
    let mut shell = match Shell::open(rogue_reborn::gamedata::root().unwrap_or(Path::new("."))) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("no shell: {e}");
            if card.is_some() {
                eprintln!("the shell card could not be set up: {e}");
                std::process::exit(1);
            }
            return Ended::NoShell;
        }
    };
    if !shell.assets.dp.mods.is_empty() {
        println!("shell: active mods, newest first: {}", shell.assets.dp.mods.iter().rev().cloned().collect::<Vec<_>>().join(", "));
    }
    // A check plays without a window on screen
    if args.testrun_check && args.screenshot.is_none() && !args.dump {
        args.screenshot = Some(std::env::temp_dir().join(format!("rr-shell-check-{}.png", std::process::id())));
    }
    let hidden = args.screenshot.is_some() || args.dump;
    let (mut glfw, mut window, events) = crate::render::window::open(args);
    window.set_title("Rogue Reborn");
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
    // The original's own settings, for its options that set nothing of ours (read-only). A
    // hidden run reads them only when RR_WINE_PREFIX names a prefix, so that it shows the same
    // wherever it runs and never the player's own
    if !hidden || std::env::var_os("RR_WINE_PREFIX").is_some() {
        if let Some(prefix) = rogue_reborn::winreg::prefix_for(rogue_reborn::gamedata::root().unwrap_or(Path::new("."))) {
            shell.registry = rogue_reborn::winreg::game_settings(&prefix);
            println!("shell: {} of the original's settings read from the game's prefix", shell.registry.len());
        }
    }
    if let Some(state) = &args.shell_return {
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
    let mut pad = if hidden { crate::pad_input::PadInput::default() } else { crate::pad_input::PadInput::on_menus() };
    let mut gl = ShellGl::new(&shell);
    let mut last = Instant::now();
    let mut started: Vec<String> = Vec::new();
    let mut quit = false;
    // A card's steps, a frame each; a wait holds for its seconds at 60 frames a second
    let steps: Vec<Step> = card.as_ref().map(|(_, t)| t.steps.clone()).unwrap_or_default();
    let mut step_at = 0usize;
    let mut wait_frames = 0u32;
    let mut frame_no = 0u32;
    let mut done_at: Option<u32> = None;
    let clip = args.clip_dir.clone().filter(|_| card.is_some());
    if let Some(dir) = &clip {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut start: Option<Vec<String>> = None;
    while !window.should_close() {
        let dt = if hidden { 1.0 / 60.0 } else { last.elapsed().as_secs_f32().min(0.1) };
        last = Instant::now();
        glfw.poll_events();
        let (fw, fh) = window.get_framebuffer_size();
        let fit = Fit::of([fw, fh]);
        for (_, ev) in glfw::flush_messages(&events) {
            match ev {
                WindowEvent::Key(key, _, action, mods) => {
                    if let Some(i) = crate::keys::key_input_mods(key, mods) {
                        if action != Action::Release {
                            route(&mut shell, i, true);
                        }
                    }
                }
                WindowEvent::MouseButton(b, action, _) => route(&mut shell, crate::keys::button_input(b), action == Action::Press),
                WindowEvent::CursorPos(x, y) => {
                    let (ww, wh) = window.get_size();
                    shell.pointer_moved(fit.grid_point([x, y], [ww, wh], [fw, fh]));
                }
                WindowEvent::Scroll(_, y) => shell.wheel(y as f32),
                _ => {}
            }
        }
        for o in pad.poll(false) {
            if let PadOut::Key(i, down) = o {
                route(&mut shell, i, down);
            }
        }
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
                Step::Console(line) => {
                    let mut out = Vec::new();
                    console.run(&mut toggles, line, &mut out);
                    shell.set_cvars(cvars_of(&console, &mut toggles));
                }
                _ => {}
            }
        }
        shell.tick(dt);
        for e in shell.take_effects() {
            match &e {
                Effect::Cvar(line) => {
                    let mut out = Vec::new();
                    console.run(&mut toggles, line, &mut out);
                    out.iter().for_each(|l| println!("{l}"));
                    // The music follows its switch at once
                    if line.starts_with("music ") && !toggles.music {
                        sounds.playing = None;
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
                other => sounds.effect(other, &toggles),
            }
        }
        gl.draw(&shell, &shell.draw(), [fw, fh]);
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
        if hidden && done_at.is_some_and(|d| frame_no >= (d + 30).max(75)) {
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
    // A hidden run leaves the player's settings alone, as a game's does
    if !hidden && config.unsaved(&console, &mut toggles) {
        let mut out = Vec::new();
        config.save(&console, &mut toggles, &mut out);
        out.iter().for_each(|l| println!("{l}"));
    }
    if let Some((list, t)) = &card {
        finish_card(list, t, &shell, &started, args);
    }
    if let Some(words) = start {
        let mut all = kept_words();
        all.extend(["--from-shell".to_string(), shell.return_state()]);
        all.extend(words);
        drop(sounds);
        drop(window);
        spawn(&all);
    }
    Ended::Done
}

/// A shell card's verdict: each expect line, PASS or FAIL, as a game's check prints them
fn finish_card(list: &str, t: &Test, shell: &Shell, started: &[String], args: &Args) {
    let mut ok = true;
    let mut lines = Vec::new();
    for e in &t.expect {
        let pass = match &e.kind {
            Kind::Screen(s) => shell.active() == s,
            Kind::Focus(f) => shell.focus_name().is_some_and(|n| n.to_ascii_lowercase() == *f),
            Kind::Starts(words) => has_args(started, words),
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

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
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
