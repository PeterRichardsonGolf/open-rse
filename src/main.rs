mod args;
mod audio;
mod camera;
mod capture;
mod clipring;
mod console_draw;
mod debug;
mod events;
mod frame;
mod hud;
mod modern_draw;
mod input;
mod keys;
#[path = "rse/view.rs"]
mod later_view;
mod loading_gl;
mod map_window;
mod opengl;
mod overlay;
mod pad_input;
mod player;
mod quick_menu;
mod render;
mod scene;
mod session;
mod settinglog;
mod shell_gl;
mod shell_run;
mod strip_gl;
mod state;
mod testrun_card;
mod testrun_client;
mod textures;
mod ui_gl;
mod view;

use std::collections::HashMap;
use std::time::Instant;
use glfw::{Context, CursorMode};
use rogue_reborn::motion::MOTION_FPS;
use rogue_reborn::{sim, casings};
use rogue_reborn::hitch::Phase;
use rogue_reborn::binds::Action;
use rogue_reborn::fov::aim_step;
use rogue_reborn::config::ConfigFile;
use rogue_reborn::net::client::Status;
use rogue_reborn::sim::movement::{Movement, animation_pace, hip_turn, movement_from_keys};
use crate::args::parse_args;
use crate::render::characters::{CharacterPass, FrameOutput, draw_characters};
use crate::render::effects::{CasingPass, GlassPass, OutlinePass, draw_blast_lights, draw_casings, draw_flashes, draw_marks, draw_outlines, draw_panes};
#[cfg(feature = "viewmodel")]
use crate::render::view_model::{ViewModelPass, draw_view_model};
use crate::render::level::LevelDraw;
use crate::render::world::{WorldPass, draw_world};
use crate::render::window;
use crate::audio::Audio;
use crate::capture::{CapturePass, capture_frame};
use crate::console_draw::draw_console;
use crate::input::{Controls, InputPass, poll_window, script_keys, script_presses};
use crate::frame::{FrameTicks, TickPass, run_ticks};
use crate::events::{EventPass, handle_events};
use crate::overlay::{HudPass, Overlay};
use crate::scene::Scene;
use crate::session::{Game, Session};
use crate::view::{PlayerView, ViewPass, Watched};
use crate::state::{Pressed, Timing, Toggles};
use crate::testrun_card::draw_card_over;
use crate::testrun_client::{LiveInfo, TestRunClient};
use crate::render::draw::level_radius;

/// The ways to draw the level's soft sprites (H cycles them, `--sprite-mode` starts one), for
/// finding why a shadow flickers: whether it writes depth, and whether it is pulled toward the
/// camera so that it wins against the surface it lies on. A shadow a fraction of a unit off its
/// wall flickered with no offset, so the first mode, which has one, is the default.
pub const SPRITE_MODES: [&str; 3] = ["writes depth, offset toward the camera", "writes depth", "no depth writes"];

// A level that takes longer than this to load is worth a warning
const SLOW_LOAD: std::time::Duration = std::time::Duration::from_secs(3);

fn report_load_time(took: std::time::Duration) {
    let secs = took.as_secs_f64();
    if took > SLOW_LOAD {
        eprintln!("warning: the level took {secs:.2} s to load");
    } else {
        println!("loaded the level in {secs:.2} s");
    }
}

/// Whether this start shows the loading screen: a single-player game (not joining or hosting a
/// server, not playing a recording back, not the built-in room), not a listing or a count, and
/// not a hidden run
fn loading_wanted(args: &args::Args) -> bool {
    args.loading_screenshot.is_some()
        || (args.connect.is_none() && !args.host && args.play.is_none() && !args.demo && !args.list_levels && !args.info && args.screenshot.is_none() && !args.dump && !args.testrun_check)
}

/// The shell's window waits for the game's loading screen to be up in its own: the game says so by
/// writing the file the shell named in its environment
fn loading_handoff() {
    if let Some(path) = std::env::var_os(rogue_reborn::loading::HANDOFF_ENV) {
        let _ = std::fs::write(path, b"up");
    }
}

fn main() {
    // An in-game restart starts the game again in this process's place, once everything the game
    // held has been let go (its event log written out, its window and sound closed)
    if let Some((words, what)) = game() {
        rogue_reborn::relaunch::replace(&words, &what);
    }
}

// The game, to its end: the words and name of the game to start in its place when it restarted
fn game() -> Option<(Vec<std::ffi::OsString>, String)> {
    // A panic is written to crash.log in the data folder as well as to stderr
    rogue_reborn::crashlog::install();
    let mut args = parse_args();
    if args.later_game.is_some() || args.later_map.is_some() {
        if let Err(error) = later_view::run(&args) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return None;
    }
    // The game's data, which the config can name
    let saved = args.config_path().as_ref().ok().and_then(|p| rogue_reborn::config::saved_game_dir(p));
    let game_dir = args.game_dir.as_ref().map(|d| std::path::absolute(d).unwrap_or_else(|_| d.clone()));
    match rogue_reborn::gamedata::find_install(game_dir.as_deref(), saved.as_deref()) {
        Ok(Some(dir)) => {
            println!("reading the game from {}", dir.display());
            // The menus and the levels launched here read the menus' set; a game the shell started from a campaign
            // mission (or its practice) reads that campaign pack's set, the one its planning read
            let pack = shell_run::game_pack(args.from_shell.as_deref());
            let play = pack.as_deref().map_or(rogue_reborn::gamedata::Play::Menus, rogue_reborn::gamedata::Play::Campaign);
            rogue_reborn::gamedata::set_root(dir, play);
            let folders: Vec<String> = rogue_reborn::gamedata::search_path().iter().map(|p| p.display().to_string()).collect();
            println!("searching {}", folders.join(", "));
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
    // The settings as data, with the install's lists (reticle sets, languages) read
    if args.cvar_table {
        let mut toggles = Toggles::new(&args, 0);
        let console = state::console(&mut toggles);
        print!("{}", rogue_reborn::cvar::Table::of(console.cvars(), &mut toggles).text());
        return None;
    }
    // Nothing to play, or a shell card of a test list: the original's menus
    let card = shell_run::card(&args);
    if card.is_some() || shell_run::wanted(&args) {
        match shell_run::run(&mut args, card) {
            shell_run::Ended::Done => return None,
            // Without the menus (no data/menus.toml) rr plays its default level, as before
            shell_run::Ended::NoShell => {}
        }
    }
    // A plan file the game was given and cannot read stops it, said loudly: the squad it names must
    // not quietly become another
    if let Some(why) = session::plan_problem(&args) {
        eprintln!("{why}");
        rogue_reborn::crashlog::note(&why);
        std::process::exit(1);
    }
    // A test run says which level, mission and team to start with, so it is read first
    let mut testrun = TestRunClient::start(&mut args);
    let loading = Instant::now();
    // A single-player mission opens its window first and shows the loading screen in it, so the
    // display holds the screen for as long as the level takes to read
    let mut early = loading_wanted(&args).then(|| {
        let (mut glfw, mut window, events) = window::open(&args);
        loading_gl::show(&mut window, &mut glfw, args.mission.as_deref(), args.difficulty, args.loading_screenshot.as_deref(), std::time::Duration::from_millis(args.loading_at_ms));
        // The shell's window, waiting for this one, may go
        loading_handoff();
        (glfw, window, events)
    });
    if args.loading_screenshot.is_some() {
        return None;
    }
    session::set_team_size_early(&args);
    let Some((mut session, world)) = Session::start(&mut args) else {
        loading_gl::finish();
        return None;
    };
    let level = session.level.clone();
    let level_radius = level_radius(&level);

    let (mut glfw, mut window, events) = early.take().unwrap_or_else(|| window::open(&args));

    let Game { camera, mut assets, mut sim, mut me, mut npc_actor, eye_height, crouch_eye_height, mut squad } = session.start_game(&args, world);
    // The level is read: the loading screen's art goes
    loading_gl::finish();
    // The sim notes shots, hits and kills for the event log (see `eventlog`)
    sim.trace_on = !args.no_telemetry;
    // Alone, what each operative does counts for the mission's results
    if session.net.is_none() {
        sim.count_alone();
    }
    // The player's own slot and whether the fallen come back, as the game starts: a test run's
    // scene started over on the level (`Session::restage`) begins with them again
    let first_me = me;
    let start_respawn = sim.respawn;
    let mut scene = Scene::default();
    let mut pview = PlayerView::new(camera, eye_height, sim.players[me].player.pos);
    // The elite operatives' own night vision (par+): view only, never the sim's
    let mut elite_eyes = rogue_reborn::elite_night::EliteEyes::default();
    // The level's sky says whether it is night; under a day sky no place asks for night vision (see `dark_limit`)
    let level_sky = rogue_reborn::mission::sky(&session.map_path);
    window.set_cursor_mode(CursorMode::Disabled);
    // The lobby between rounds (see lobby.rs), drawn over everything with the original's art.
    // While it shows, the keys and mouse are its, and the pointer is free.
    let mut overlay = Overlay::new(session.joined.as_ref());
    // A hidden or scripted run leaves the pad alone
    if args.screenshot.is_none() && !args.dump && args.walk.is_none() && args.keys.is_empty() && session.playback.is_none() {
        overlay.pad = pad_input::PadInput::on();
    }
    let mut textures = HashMap::new();
    let mut toggles = Toggles::new(&args, level.planning_levels.levels.len());
    // A test run keeps what it needs to write a mark's recording and clip, or plays a recording back
    let build = option_env!("GIT_HASH").unwrap_or("unknown");
    session.scene_log = testrun.new_log(build);
    session.scene_replay = testrun.take_replay();
    toggles.ring = testrun.on().then(Default::default);
    toggles.recorder = args.clip_dir.clone().filter(|_| testrun.on()).map(|dir| crate::clipring::Recorder::new(dir, args.clip_every.unwrap_or(rogue_reborn::testrun::CLIP_EVERY)));
    // What a reader outside is told of the game, in live.json, once a second (see live.rs)
    testrun.info = LiveInfo {
        level: args.level.clone().unwrap_or_else(|| session.map_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
        mission: rogue_reborn::mission::find(&session.map_path, args.difficulty).and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())),
        difficulty: format!("{:?}", args.difficulty).to_ascii_lowercase(),
    };
    let mut live = rogue_reborn::testrun::data_dir().map(|d| rogue_reborn::live::Live::new(rogue_reborn::live::dir_for(&d)));
    let mut console = crate::state::console(&mut toggles);
    let mut prompt = rogue_reborn::prompt::Prompt::default();
    // The player's bindings and settings. A hidden run uses the defaults unless --config gives
    // it a file, so it cannot change the player's file. The --exec lines come after, and their
    // changes are saved like any other.
    let mut config = ConfigFile::new(args.config_path());
    let mut out = Vec::new();
    config.load(&mut console, &mut toggles, &mut out);
    // --game-dir is remembered for the next time
    if game_dir.is_some() {
        config.game_dir = game_dir;
    }
    for line in out {
        eprintln!("{line}");
        prompt.print(line);
    }
    // A test run and a hidden run (neither saves the settings) start their missions at once, without
    // the start prompt; a card that shows it turns it on itself (`console start_prompt 1`)
    if testrun.on() || args.screenshot.is_some() || args.dump || args.testrun_check {
        toggles.start_prompt = false;
    }
    // WATCH MODE (the EXECUTE page's box): the mission starts in the original's observer mode, every
    // team under the AI and no one controlled, before the game-start prompt shows
    if let (true, Some(squad)) = (args.observe, squad.as_mut()) {
        if squad.observe(&mut sim, me).is_some() {
            toggles.third_person = true;
        }
    }
    // The bullet holes a level keeps are read now, as the mission starts
    scene.hole_cap = rogue_reborn::impact::hole_ring_size(toggles.bullet_holes);
    // The tactical maps the settings ask for are built with the mission, not in its first tick
    if let (true, Some(squad)) = (toggles.wants_tactical_maps(), squad.as_mut()) {
        squad.tactical_on = true;
        squad.build_tactical(&sim, me);
        if let Some(t) = squad.tactical() {
            println!("tactical maps {} in {:.0} ms", if t.maps.cached { "loaded from the cache" } else { "built" }, t.maps.built_ms);
        }
    }
    testrun.settings = if testrun.on() { console.snapshot(&mut toggles) } else { Vec::new() };
    testrun.bindings = testrun.on().then(|| console.bindings_snapshot());
    let last_step = Instant::now();
    let level_draw = LevelDraw::new(&level, &sim, &session.map_num, &session.map_path, args.demo);
    let mut pressed = Pressed::default();
    let rain_loops = if toggles.show_weatherfx { crate::render::weather::rain_loops(&args, &session, &sim, &level) } else { Vec::new() };
    let mut audio = Audio::new(&args, &session.map_path, toggles.max_sounds, rain_loops);
    // A scripted run, or a replay, takes one tick a frame instead of keeping time
    let scripted = args.walk.is_some() || ((!args.keys.is_empty() || !args.typed.is_empty()) && session.net.is_none()) || args.testrun_setup.is_some();
    let mut timing = Timing::new(scripted || (session.playback.is_some() && args.screenshot.is_some()), last_step);
    for line in &args.exec {
        Controls { console: &mut console, prompt: &mut prompt, config: &mut config, toggles: &mut toggles, pview: &mut pview, pressed: &mut pressed, session: &mut session, window: &mut window, testrun: &mut testrun }.run(line);
    }
    // The extra counts for the results file are kept only in a game played alone with the extra stats on: the
    // setting, or the launcher's own option for this run (`--results-stats`, never saved) (par+: results_stats)
    sim.tally_on = session.net.is_none() && (toggles.results_stats || args.results_stats);
    // What the run plays with is kept in the events file, and each change of a setting after it.
    // A run with no events file watches nothing.
    if testrun.logs_settings(sim.trace_on) {
        settinglog::begin(&console, &mut toggles);
    }
    let team_game = session.joined.as_ref().is_some_and(|s| s.bases.iter().all(|b| !b.is_empty()));
    let player_ejector = assets.weapon_def.as_ref().and_then(casings::Ejector::of);
    let mut out = FrameOutput::new();
    out.drawn.on = testrun.on();
    let base_speed = 7.5;
    // The slots the player has been in, and how many of them are down: one more is a fall
    let mut bodies: Vec<usize> = Vec::new();
    let mut bodies_down = 0usize;
    // Where a test run goes on when the game starts again for its next scene
    let mut resume: Option<String> = None;
    // The original's quick menu (Esc), what it asked the game to leave for, and how long the game
    // has stood still under it (the game time last seen, and the wall seconds since it last moved)
    let mut quick = quick_menu::QuickMenu::default();
    quick.hidden = args.screenshot.is_some() || args.dump || args.testrun_check;
    // A scripted run's keys play the mission at once: no start prompt waits for them
    quick.begun = scripted;
    // The mission played, whose briefing gives the results its location and date
    quick.mission = args.mission.clone().or_else(|| rogue_reborn::mission::find(&session.map_path, args.difficulty).and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string())));
    let mut leaving: Option<rogue_reborn::shell::Effect> = None;
    let mut still = (f32::NAN, 0.0f32);
    report_load_time(loading.elapsed());

    let mut hitches = rogue_reborn::hitch::Monitor::new(toggles.hitch_ms);
    // The performance panel's half-second windows of frame timings
    let mut perf = rogue_reborn::perf_panel::Window::new();
    while !window.should_close() {
        hitches.begin();
        hitches.budget_ms = toggles.hitch_ms;
        let mut controls = Controls { console: &mut console, prompt: &mut prompt, config: &mut config, toggles: &mut toggles, pview: &mut pview, pressed: &mut pressed, session: &mut session, window: &mut window, testrun: &mut testrun };
        poll_window(InputPass { args: &args, base_speed }, &mut glfw, &events, &mut overlay, &mut scene, &mut controls);
        script_presses(&args, &timing, base_speed, &mut overlay, &mut controls);
        script_keys(&args, &sim, me, &timing, &overlay, &mut controls);
        crate::testrun_client::drive(&mut controls, &mut sim, me, &mut squad, &mut npc_actor, timing.frames_drawn, timing.start_time.elapsed().as_secs_f32());
        if let Some(word) = controls.testrun.restart.take() {
            resume = Some(word);
            controls.toggles.reload = true;
            controls.window.set_should_close(true);
        }
        // The next card's setup is the loaded level's: the scene starts over on it, from the card's
        // own seed as a new game of it would, and nothing of the last scene stays on screen
        if let Some(seed) = controls.testrun.restage.take() {
            args.seed = Some(seed);
            squad = controls.session.restage(&args, &mut sim, &mut assets, first_me);
            me = first_me;
            sim.respawn = start_respawn;
            npc_actor.truncate(sim.npcs.len());
            controls.pview.follow(&sim, me);
            bodies_down = 0;
            quick.restage();
            bodies.clear();
            scene.restart();
            overlay.feed.clear();
            // A new scene's map windows start as a new mission's: closed, at the saved scale
            controls.toggles.map = Default::default();
        }
        quick_menu::in_game(&mut quick, &mut leaving, &args, &mut overlay, &mut audio, &mut controls, &quick_menu::World { sim: &sim, squad: squad.as_ref(), me });
        // Alone, the game stands still under it (a server's game goes on)
        timing.paused = toggles.menu_open && session.net.is_none();

        // The `arm` command, alone only (a server's game gives everyone the one gun)
        if let (Some((kit, team)), None) = (pressed.arm.take(), session.net.as_ref()) {
            let guns = rogue_reborn::weapon::read_kit(std::path::Path::new("data/kit"), &kit.kit());
            assets.load_carried(guns.iter().map(|(w, _)| &**w));
            let to: Vec<usize> = match (team, squad.as_ref()) {
                (true, Some(squad)) => squad.members().iter().map(|m| m.slot).collect(),
                (true, None) => Vec::new(),
                (false, _) => vec![me],
            };
            for slot in to {
                sim.arm(slot, &guns);
            }
        }
        // The cheat words typed at the console: alone only (input.rs holds them back otherwise)
        if let (Some(line), None) = (pressed.cheats.take(), session.net.as_ref()) {
            for said in sim.apply_cheats(line, me) {
                println!("{said}");
                // The console that took the words says what they did too
                prompt.print(said.clone());
                sim.announce_to(me, &said);
            }
        }
        // The `gear` command: grenades by the kit files' names
        if let (Some((kit, team)), None) = (pressed.gear.take(), session.net.as_ref()) {
            let grenades = rogue_reborn::equipment::read_grenades(std::path::Path::new("data/kit"), &kit.kit());
            assets.load_gear(grenades.iter().map(|(d, _)| &**d));
            let to: Vec<usize> = match (team, squad.as_ref()) {
                (true, Some(squad)) => squad.members().iter().map(|m| m.slot).collect(),
                (true, None) => Vec::new(),
                (false, _) => vec![me],
            };
            for slot in to {
                sim.equip(slot, &grenades);
            }
        }
        // The `kit` command: gadgets by the kit files' names
        if let (Some((kit, team)), None) = (pressed.kit.take(), session.net.as_ref()) {
            let items = rogue_reborn::equipment::read_items(std::path::Path::new("data/kit"), &kit.kit());
            let to: Vec<usize> = match (team, squad.as_ref()) {
                (true, Some(squad)) => squad.members().iter().map(|m| m.slot).collect(),
                (true, None) => Vec::new(),
                (false, _) => vec![me],
            };
            for slot in to {
                sim.give_items(slot, &items);
            }
        }
        // A team on the Escort rule takes hostages along from further off
        sim.set_escorting(squad.as_ref().is_some_and(|s| s.mode() == rogue_reborn::plan::RoeMode::Escort));
        // Alone, a fall is said in a status line only with the setting on (the original says nothing)
        sim.fall_lines = toggles.says_falls(session.net.is_some());
        sim.fire_mode_announce = toggles.fire_mode_announce;
        timing.fast = testrun.fast;
        hitches.skip();
        let ticked = run_ticks(TickPass { me, base_speed }, &mut sim, &mut session, &mut squad, &mut toggles, &mut timing, &console, &mut pview, &mut pressed);
        hitches.lap(Phase::Ticks);
        let FrameTicks { me: controlled, raw_dt, step_dt, events, shown, ticks: sim_ticks } = ticked;
        // The player's operative fell this frame (the next one may have taken over by now)
        for slot in [me, controlled] {
            if !bodies.contains(&slot) {
                bodies.push(slot);
            }
        }
        let down_now = bodies.iter().filter(|&&s| sim.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_some())).count();
        let fell = down_now > bodies_down;
        bodies_down = down_now;
        me = controlled;
        sim.cheats.played = me;
        // The map windows show the strip's page and the teams as they are now, at the scale the
        // player saved; the full map closes when the debriefing shows, or where no strip is drawn
        {
            let active = map_window::map_drawn(toggles.hud_style, toggles.hud_map, session.net.is_some());
            if active {
                toggles.map.read_zoom(|| quick.map_zoom());
            }
            let teams = map_window::teams_of(&sim, me, squad.as_ref());
            let leaving = quick.debrief_outcome().is_some() || !active;
            let page = if map_window::strip_drawn(toggles.hud_style, session.net.is_some()) {
                rogue_reborn::strip::PageMode::from_setting(toggles.action_page)
            } else {
                rogue_reborn::strip::PageMode::Member
            };
            toggles.map.frame(page, &teams, leaving);
        }
        let frame_dt = if timing.fixed_step { sim::TICK } else { raw_dt.min(0.05) };
        quick_menu::note(&quick, &mut testrun, &mut still, timing.paused, sim.time, frame_dt);
        // The settings a scene's `setting` lines read, as the console prints them
        if testrun.on() {
            let asked = testrun.asked_settings();
            testrun.menu.settings = console.cvars().iter().filter(|c| asked.iter().any(|a| a == c.name)).map(|c| (c.name.to_string(), c.current(&mut toggles).to_string())).collect();
        }
        // What the team said to the orders just given: the leader of the team that obeys speaks
        if let Some(squad) = squad.as_mut() {
            for said in squad.take_said_at(sim.time) {
                let (sex, pitch) = (squad.sex_of(said.speaker), squad.pitch_of(said.speaker));
                if said.idle {
                    audio.say_when_idle(said.line, said.then, sex, pitch, said.roll);
                } else {
                    audio.say_then(said.line, said.then, sex, pitch, said.roll);
                }
            }
        }
        // What a rescuer says to a hostage he takes along or leaves, in his voice, as the team's orders are.
        // The man the player plays himself stays silent, the neutral state, until his lines have a rule
        // (an AI-driven man, the watched one included, speaks)
        let rescued = sim.take_rescue_lines();
        if let Some(squad) = squad.as_mut() {
            let played = (!squad.observing()).then_some(me);
            for (slot, kind) in rescued.into_iter().filter(|(slot, _)| Some(*slot) != played) {
                audio.say(rogue_reborn::voice::Line::Kind(kind), squad.sex_of(slot), squad.pitch_of(slot), sim.time as u32 + slot as u32);
            }
        }
        audio.radio_tick(sim.time);
        if let Some(squad) = squad.as_mut()
            && let Some(said) = squad.take_clear_when_idle(audio.radio_idle())
        {
            audio.say_then(said.line, said.then, squad.sex_of(said.speaker), squad.pitch_of(said.speaker), said.roll);
            audio.radio_tick(sim.time);
        }
        for file in audio.take_voiced() {
            if audio.sound.as_ref().is_some_and(|s| s.log) {
                println!("radio: {file}");
            }
            testrun.note_voice(file);
        }
        for file in audio.take_hit_sounds() {
            testrun.note_hit_sound(file);
        }
        testrun.frame(raw_dt * 1000.0);
        hitches.lap(Phase::Input);
        // The settings the run plays with, once at its start, and each change of a saved setting.
        // Whoever is played or watched, the record is the same: it reads the settings, not the view.
        hitches.skip();
        if testrun.logs_settings(sim.trace_on) {
            // What the keys and lines of this frame did is noted already, each as its own; this takes the rest
            settinglog::look(&console, &mut toggles, "console");
            let changes = toggles.setting_log.take();
            if testrun.needs_settings() {
                // The start line has the settings as they are, so the changes before it are in it
                let now = settinglog::settings(&console, &mut toggles);
                testrun.set_effective(settinglog::object_json(&now, false), settinglog::object_json(&frame::rules_in_force(&toggles, squad.as_ref(), &session, &sim), true));
            } else {
                for change in &changes {
                    testrun.setting_changed(sim.time, change);
                }
            }
        }
        testrun.record(&mut sim, squad.as_ref(), me);
        let feed_shown: Vec<String> = overlay.feed.iter().map(|(_, line, _)| line.clone()).collect();
        testrun.observe(&sim, squad.as_mut(), me, &events, raw_dt, &out.drawn, overlay.waypoint_shown(), &feed_shown);
        if let Some(l) = live.as_mut() {
            if l.due(timing.start_time.elapsed().as_secs_f32()) {
                let info = &testrun.info;
                let snap = rogue_reborn::live::Snapshot { level: &info.level, mission: info.mission.as_deref(), difficulty: &info.difficulty, sim: &sim, squad: squad.as_ref(), me,
                    fps: if raw_dt > 0.0 { 1.0 / raw_dt } else { 0.0 }, events: testrun.recent_events(rogue_reborn::live::EVENTS), test: testrun.test_info(), roster: testrun.roster_json(sim.time) };
                if let Err(e) = l.write(&snap.to_json(&rogue_reborn::testrun::now_stamp(), std::process::id(), true)) {
                    eprintln!("could not write live.json: {e}");
                }
                for command in l.take_control() {
                    match command {
                        rogue_reborn::live::Control::Mark if testrun.on() => testrun.request_mark(),
                        rogue_reborn::live::Control::Mark => toggles.mark = Some((format!("debug/mark-{}", crate::debug::stamp()), String::new())),
                        rogue_reborn::live::Control::Dump => toggles.dump_requested = true,
                        rogue_reborn::live::Control::Skip if testrun.on() => testrun.request_skip(),
                        rogue_reborn::live::Control::Skip => {}
                        rogue_reborn::live::Control::Redo if testrun.on() => testrun.request_redo(),
                        rogue_reborn::live::Control::Redo => {}
                        rogue_reborn::live::Control::Quit => window.set_should_close(true),
                    }
                }
            }
        }
        hitches.lap(Phase::Log);
        let game_time = sim.time;
        textures::set_animation_clock(game_time);
        // The observer key, on and off: the original adds its line to the message lines each time,
        // with "???" where a name would go, as its single player does
        if pview.observer_toggled.take().is_some() {
            let line = format!("{}???", rogue_reborn::levels::game_text("AW_OBSERVING").unwrap_or_default());
            events::said_line(&mut overlay, &line, game_time);
        }
        textures::tick_scroll_clock(f64::from(frame_dt), timing.paused);
        // On a server, what moves is shown a little in the past, between its snapshots, so that
        // it moves smoothly
        let frame = session.net.as_mut().map(|(client, _)| {
            let now = session.net_clock.elapsed().as_secs_f64();
            if let Some(rec) = session.net_recorder.as_mut() {
                rec.viewed(now);
            }
            client.view(now)
        })
        // Alone with teammates, they are drawn as the other players of a server are
        .or_else(|| squad.as_ref().map(|_| sim::squad::frame_of(&sim)));
        if let Some((client, _)) = &session.net {
            match &client.status {
                Status::Connected => {}
                Status::SentAway(why) => {
                    eprintln!("the server ended the game for us: {why}");
                    window.set_should_close(true);
                }
                _ => {
                    eprintln!("the connection to the server was lost: {:?}", client.status);
                    window.set_should_close(true);
                }
            }
            if !session.host_checked && client.snapshots > 0 {
                session.host_checked = true;
                if client.session.host != Some(me as u8) {
                    eprintln!("the server on that port is not the one we started: someone else is its host");
                    window.set_should_close(true);
                }
            }
        }

        let view_pass = ViewPass { sim: &sim, me, game_time, step_dt, eye_height, crouch_eye_height, team_game };
        let draw_feet = pview.eyes(&view_pass, &toggles, &timing);

        overlay.feed.retain(|(until, ..)| *until > game_time);
        // A new round leaves nothing of the last
        if let Some((client, _)) = &session.net {
            if client.round.number != session.round_seen {
                session.round_seen = client.round.number;
                scene.decals.clear();
                scene.pools.clear();
                scene.player_pools.clear();
                scene.wounds.clear();
                scene.corpses.clear();
                overlay.feed.clear();
            }
        }

        // Holding +walk aims, in the third-person view too: both views narrow and the gun comes to the middle, over aim_time
        let aiming = state::aim_wanted(console.down(Action::Walk), toggles.first_person, pview.watch.watching(), sim.players[me].respawn_at.is_some(), overlay.gate.showing() || prompt.is_open());
        // Under modern handling the shoulder, the view's narrowing and the look's slowing are one transition, pinned to the optic's move under
        // way (`fov::AimMotion`); the look follows the view as shown (`Toggles::look_sensitivity`)
        toggles.modern_view = sim.modern_handling;
        pview.aim = if sim.modern_handling {
            pview.aim_motion.blend = pview.aim;
            pview.aim_motion.step(step_dt, aiming, toggles.aim_time, sim.optic_seconds(me))
        } else {
            aim_step(pview.aim, aiming, step_dt, toggles.aim_time)
        };

        let watched = pview.dead_and_watching(&view_pass, &session, &toggles, &frame);
        let Watched { watch_pose, watched_body, camera_feet } = watched;
        // Fallen alone, the eye is the head of the body as it goes down (see death_view.rs)
        if session.net.is_none() && toggles.first_person && watch_pose.is_none() {
            if let Some(eye) = crate::render::characters::fallen_eye(&sim, &assets, me, game_time) {
                // Ours: a body that slides up a slope as it falls is drawn into the ground, and the
                // eye is kept out of it (the original keeps the body on the floor, how is not known).
                // The floor is looked for from as high as the head was standing.
                let top = sim.players[me].player.pos[1] + eye_height + FALLEN_EYE_SEARCH;
                let floor = sim.world.ground_at(eye[0], eye[2], top).map_or(f32::MIN, |f| f + FALLEN_EYE_CLEARANCE);
                pview.camera.position = [eye[0], eye[1].max(floor), -eye[2]];
            }
        }
        // While the player's operative is down in a game of their own, the mouse and the pad no
        // longer turn the view: it stays where they were looking until someone takes over
        if session.net.is_none() && sim.players[me].respawn_at.is_some() {
            let (yaw, pitch) = *pview.down_look.get_or_insert((pview.camera.yaw, pview.camera.pitch));
            (pview.camera.yaw, pview.camera.pitch) = (yaw, pitch);
        } else {
            pview.down_look = None;
        }

        pview.fade_blast(&mut audio, step_dt);

        // What happened in the ticks: sounds to play, effects to draw, lines for the log
        let team_now: Vec<usize> = squad.as_ref().map_or_else(Vec::new, |squad| squad.team_slots(me));
        let others_now: Vec<(u32, Vec<usize>)> = squad.as_ref().map_or_else(Vec::new, |squad| squad.other_team_slots(me));
        let sex_now = |slot: usize| squad.as_ref().map_or(rogue_reborn::actor::Sex::Male, |squad| squad.sex_of(slot));
        let pitch_now = |slot: usize| squad.as_ref().and_then(|squad| squad.pitch_of(slot));
        let pass = EventPass { args: &args, assets: &assets, me, team: &team_now, others: &others_now, sex_of: &sex_now, pitch_of: &pitch_now, game_time, watch_pose, player_ejector: player_ejector.as_ref(), blood: toggles.blood, fx_extras: toggles.fx_extras, blast_whiteout: toggles.blast_whiteout, near_miss_whiz: toggles.near_miss_whiz, corpse_wounds: toggles.corpse_wounds,
            says_falls: toggles.says_falls(session.net.is_some()), man_down_call: toggles.man_down_call, alone: session.net.is_none() };
        // The wounds stay on the bodies they were laid on, for as long as those are the same ones
        scene.wounds.track(sim.npcs.iter().map(|n| (n.health.is_dead(), n.health.hp)));
        scene.wounds.track_players(sim.players.iter().map(|p| (p.respawn_at.is_some(), p.hp)));
        // What a test scene's steps made happen (a member shot dead) is shown and said as the ticks' is
        let events: Vec<sim::Event> = testrun.take_told().into_iter().chain(events).collect();
        hitches.skip();
        handle_events(events, pass, &mut sim, &mut audio, &mut pview, &mut overlay, &mut scene);
        hitches.lap(Phase::Events);
        // Dead or watching, the view is not the player's own: nothing of a flash stays on it
        if sim.players[me].respawn_at.is_some() || watch_pose.is_some() {
            pview.clear_flash();
        }
        // The pool under each body that has finished falling: drawn only, from the bodies' own state
        if let Some(chars) = sim.characters.as_ref() {
            let anchor = |npc: &sim::characters::Npc, t: f32, names: &[&str]| {
                // The middle of the named bones of the posed body, in the world: a function of the
                // character's state (its motion and where it fell) and `t`, the same on every machine
                let skeleton = &chars.body(npc).1?.skeleton;
                let bones = chars.bones(npc, t, sim.fall_clock(), 0.0)?;
                let found: Vec<[f32; 3]> = names.iter()
                    .filter_map(|n| skeleton.bones.iter().position(|b| b.name == *n))
                    .filter_map(|i| bones.get(i).map(|b| b.pos))
                    .collect();
                (!found.is_empty()).then(|| {
                    let n = found.len() as f32;
                    let m = [found.iter().map(|p| p[0]).sum::<f32>() / n, found.iter().map(|p| p[1]).sum::<f32>() / n, found.iter().map(|p| p[2]).sum::<f32>() / n];
                    chars.placement(npc).to_world(m)
                })
            };
            scene.pools.update(&sim.npcs, game_time, toggles.blood_pools(), sim.fall_clock(), &|m| chars.frames_of(m), &anchor);
            // The same under each player's own body once it has fallen, by slot, with the body as it is drawn.
            // The fall speed is 1: `death_fall_speed` applies to terrorists only, operatives always fall at 1.
            // (A network client does not lay these for other players: their zone is not sent.)
            let fallen = scene.player_falls(sim.players.len(), |slot| crate::render::characters::fallen_body(&sim, &assets, slot), |slot| chars.worn.get(&slot).copied());
            scene.player_pools.update(&fallen, game_time, toggles.blood_pools(), 1.0, &|m| chars.frames_of(m), &anchor);
        }

        if toggles.first_person {
            // The animation follows what the player is trying to do, and plays at the pace
            // they actually move (a wall stops it)
            let dt = step_dt;
            let moved = sim.players[me].moved_speed;
            // Watching (the original's observer mode) the body is the AI's, not the player's keys':
            // its walk is told from how it is seen to move, as another player's is
            let observing = squad.as_ref().is_some_and(|s| s.observing());
            let watched_motion = observing.then(|| crate::view::watched_motion(&mut scene.remote_anim, &sim, me, dt, game_time, |m, crouched, limp| assets.player_motions.get(m, crouched, limp).map_or(1, |m| m.frames.max(1)) as f32, args.speed_scale.unwrap_or(1.0), args.anim_scale.unwrap_or(1.0)));
            if !observing {
                scene.remote_anim.forget(me);
            }
            let wanted = if observing { Movement::Idle } else { movement_from_keys(shown.forward, shown.back, shown.left, shown.right, shown.run) };
            // A wall stops the walking animation; standing still can fire or reload
            let walking = match watched_motion {
                Some((m, ..)) => crate::view::walks(m),
                None => wanted != Movement::Idle && moved >= 5.0,
            };
            let now = if let Some((m, ..)) = watched_motion {
                m
            } else if walking {
                wanted
            } else if sim.players[me].throw.is_some() {
                Movement::Throw
            } else if sim.players[me].reload_until.is_some() {
                Movement::Reload
            } else if sim.players[me].gun_trigger && sim.players[me].ammo > 0 {
                Movement::Fire
            } else {
                Movement::Idle
            };
            if now != pview.movement {
                pview.movement = now;
                pview.player_frame = 0.0;
            }
            pview.player_hip_turn = match watched_motion {
                Some((.., hip)) => hip,
                None => hip_turn(shown.forward, shown.back, shown.left, shown.right),
            };
            let crouched = sim.players[me].player.crouched;
            let limp = sim.players[me].leg_wounds > 0;
            let pace = animation_pace(pview.movement, crouched, limp);
            let rate = if matches!(pview.movement, Movement::Idle | Movement::Fire | Movement::Reload | Movement::Throw) { 1.0 } else { (moved / (pace * args.speed_scale.unwrap_or(1.0))).clamp(0.5, 3.0) * args.anim_scale.unwrap_or(1.0) };
            let frames = assets.player_motions.get(pview.movement, crouched, limp).map_or(1, |m| m.frames.max(1)) as f32;
            // A reload's frame follows its progress, and is picked where the body is drawn
            pview.player_frame = if let Some((_, frame, _)) = watched_motion {
                frame
            } else if let (Movement::Throw, Some(th)) = (pview.movement, sim.players[me].throw) {
                ((game_time - th.start) / sim::THROW_SECONDS).clamp(0.0, 1.0) * (frames - 1.0)
            } else {
                (pview.player_frame + rate * MOTION_FPS * dt) % frames
            };
            // A footstep at the start of each half of a walk or run cycle
            let phase = (pview.player_frame / (frames / 2.0).max(1.0)) as i32;
            if phase != audio.step_phase {
                audio.step_phase = phase;
                if walking && sim.players[me].player.on_ground {
                    // The step is the floor's, by the map's .stp; a crouch is a creep, quieter
                    let feet = sim.players[me].player.pos;
                    let floor = audio.footsteps.floor_at(&sim, &level, feet);
                    let pace = if crouched { rogue_reborn::stp::Pace::Creep } else if matches!(pview.movement, Movement::Run | Movement::RunBack) { rogue_reborn::stp::Pace::Run } else { rogue_reborn::stp::Pace::Walk };
                    let (name, gain) = rogue_reborn::footsteps::step_sound(floor, rogue_reborn::stp::Walker::Operative, pace, phase as u32);
                    if let Some(snd) = audio.sound.as_mut() {
                        snd.play_as(rogue_reborn::sound::Class::Footstep, &name, gain);
                    }
                }
            }
        }

        // Reload, firing and ambient sound
        // Under the lobby or the quick menu the game's own sounds stop
        hitches.skip();
        audio.apply_settings(toggles.sound_levels, toggles.sound_extras, toggles.room_reverb, rogue_reborn::reverb::echo_level_gain(toggles.room_echo_level), toggles.sound_hrtf, toggles.hrtf_low_angle);
        audio.play_frame(&sim, me, &level, &pview, overlay.gate.showing() || timing.paused, session.net.is_none(), game_time, step_dt);
        let music_team = if team_now.is_empty() { vec![me] } else { team_now.clone() };
        let (down, _) = crate::overlay::mission_music(&sim, &music_team, me, fell, session.net.is_some());
        // The debrief's track plays when the debriefing comes up, as the original's does
        let end = quick.debrief_end();
        audio.update_music(toggles.music, toggles.music_volume, toggles.menu_music, toggles.menu_music_volume, rogue_reborn::music::MissionMusic::from_index(toggles.music_mission), down, end, sim.time);
        for file in audio.take_music_started() {
            testrun.note_music(file);
        }

        hitches.lap(Phase::Audio);
        let current_rooms: Vec<&str> = sim.players[me].current_room.map(|i| level.rooms.rooms[i].section_name.as_str()).into_iter().collect();
        if toggles.room_debug && current_rooms != toggles.last_rooms {
            println!("in rooms: {current_rooms:?}");
            toggles.last_rooms = current_rooms.iter().map(|s| s.to_string()).collect();
        }

        // Compute dynamic aspect and clip planes
        let (w, h) = window.get_size();
        // The 3D view: the size level's rectangle above the panel, or the whole window (the modern HUD's)
        let (fw, fh) = window.get_framebuffer_size();
        quick.load_menus();
        let panel = quick.panel_fit([fw, fh]);
        // The strip's unit in the window's own coordinates, where the bar is placed: the framebuffer
        // may have more pixels than the window has points
        let unit = rogue_reborn::action_bar::window_unit(panel.scale, w, fw);
        let panel_h = ((fh as f32 - panel.offset[1]) * h as f32 / fh.max(1) as f32).round() as i32;
        let view = toggles.view_rect([w, h], panel_h);
        let (half_tan, aspect) = rogue_reborn::viewport::projection(view, toggles.world_fov(pview.aim));
        // A flashbang just seen goes where it was on the screen, as the view looks now
        pview.place_flash(half_tan, aspect);
        // The near plane stays well inside the player's 30 units from a wall, and inside the
        // distance at which a doorway counts as one the player stands in: past it, the wall
        // is cut open, or the doorway's opening is cut and the room beyond goes missing
        const MAX_Z_NEAR: f32 = 4.0;
        let z_near = (level_radius / 1000.0).clamp(0.05, MAX_Z_NEAR);
        let z_far = (level_radius * 10.0 + 100.0).max(z_near + 1.0);

        // Frame timing for FPS
        let fps = if raw_dt > 0.0 { 1.0 / raw_dt } else { 0.0 };

        // The sim sets a player's flash_until to 0.05 s after the shot.
        // It is 0 before the first shot.
        let shot_at = |until: f32| if until > 0.0 { until - 0.05 } else { f32::NEG_INFINITY };
        let player_flash: Vec<bool> = sim.players.iter().enumerate().map(|(slot, p)| scene.player_flashes.shows(slot, shot_at(p.flash_until), game_time) && !p.equipped_grenade).collect();
        let npc_flash: Vec<bool> = sim.npcs.iter().enumerate().map(|(i, n)| scene.npc_flashes.shows(i, n.last_shot, game_time)).collect();

        // The characters' lights change over a quarter second, a frame at a time
        if let Some(l) = session.lighting.as_ref() {
            l.begin_frame(step_dt, toggles.dynamic_lighting);
        }
        let render_time = Instant::now();
        hitches.skip();
        // Night vision fades in and out over a second, and the level is fullbright for as long as any of it shows
        // Each elite man in a dark place has his own on; the view shows the man it watches by it, through the
        // same fade as the player's own key (the man the player plays keeps his own key's)
        let men = squad.as_ref().map_or_else(Vec::new, |s| s.elite_men(&sim, me));
        elite_eyes.keep_only(&men);
        if let Some(l) = session.lighting.as_ref() {
            for &slot in &men {
                let level_here = rogue_reborn::elite_night::light_level(crate::render::characters::standing_light(l, &level, &sim.visibility, sim.players[slot].player.pos).tint);
                let dark = rogue_reborn::elite_night::dark_limit(level_sky.as_deref(), toggles.elite_night_dark);
                elite_eyes.step(slot, level_here, dark, toggles.elite_night_hold, step_dt);
            }
        }
        let shown = rogue_reborn::elite_night::view_night(sim.gadgets.night(me), squad.as_ref().is_some_and(|s| s.observing()), elite_eyes.on(me));
        let night_wanted = toggles.first_person && session.net.is_none() && watch_pose.is_none() && shown;
        pview.night_fade = rogue_reborn::gadget::night_fade_step(pview.night_fade, night_wanted, step_dt);
        toggles.night = pview.night_fade > 0.0;
        let world = WorldPass { args: &args, level: &level, sim: &sim, session: &session, level_draw: &level_draw, me, game_time, aspect, z_near, z_far, watch_pose, camera_feet, current_rooms: &current_rooms };
        crate::render::window::set_view(&window, view);
        let drawn = draw_world(world, &toggles, &mut pview, &mut textures);
        let characters = CharacterPass { args: &args, assets: &assets, level: &level, sim: &sim, session: &session, toggles: &toggles, timing: &timing, drawn: &drawn, frame: frame.as_ref(), me, game_time, step_dt, npc_actor: &npc_actor, player_flash: &player_flash, npc_flash: &npc_flash, watched_body, draw_feet, player_ejector: player_ejector.as_ref() };
        draw_characters(&characters, &pview, &mut scene, &mut out);
        crate::render::footprints::track(&mut scene.prints, &mut out.feet, &sim, &level, &mut audio.footsteps, step_dt);
        let textured = toggles.textured;
        // Additive light sprites are drawn unfogged
        crate::render::world::set_fog(&level_draw, &toggles, false);
        // The original's light patches always; our lights only with their setting
        draw_blast_lights(&mut scene.spotlights, &assets, textured, step_dt);
        if toggles.dynamic_blast_light {
            draw_blast_lights(&mut scene.blast_lights, &assets, textured, step_dt);
        } else {
            scene.blast_lights.clear();
        }
        crate::render::world::set_fog(&level_draw, &toggles, false);
        for d in scene.decals.iter_mut() {
            if let Some(i) = d.door() {
                if let (Some(door), Some(state)) = (sim.doors.get(i), sim.door_states.get(i)) {
                    d.follow(door, state.open);
                }
            }
        }
        // What stands in front of a door seen through is drawn after it, over it
        let paper_front = crate::render::world::paper_front(&sim, &level_draw, &drawn);
        let flash_in_front = |s: &crate::render::draw::FlashSpot| crate::render::world::flash_place(s, &drawn).is_some_and(|p| paper_front(p));
        draw_marks(&mut scene, &assets, textured, &pview.camera, step_dt, game_time, toggles.blood, &level_draw.see_through, &paper_front);
        let glass = GlassPass { sim: &sim, level: &level, session: &session, drawn: &drawn, textured, step_dt };
        draw_panes(glass, &mut scene.fractures, &mut textures);
        let casings = CasingPass { sim: &sim, assets: &assets, level: &level, session: &session, toggles: &toggles, drawn: &drawn, camera: &pview.camera, view_to_map: drawn.view_to_map, me, game_time, step_dt, gate_showing: overlay.gate.showing() };
        draw_casings(casings, &mut scene, &mut audio, &mut out);
        if textured && !scene.prints.is_empty() {
            let art = scene.footprint_art.get_or_insert_with(crate::render::footprints::FootprintArt::load);
            crate::render::footprints::draw(&scene.prints, art);
        }
        let weather = crate::render::weather::WeatherPass { args: &args, sim: &sim, level: &level, session: &session, toggles: &toggles, drawn: &drawn, camera: &pview.camera, view_to_map: drawn.view_to_map, step_dt };
        crate::render::weather::draw_weather(weather, &mut scene);
        crate::render::world::set_fog(&level_draw, &toggles, false);
        draw_flashes(&assets, textured, &mut out, &|s| !flash_in_front(s));
        let tactical = squad.as_ref().and_then(|s| s.tactical());
        let sightings = squad.as_ref().map_or_else(Vec::new, |s| s.team_sightings().map(|(_, store)| store).collect());
        draw_outlines(OutlinePass { level: &level, sim: &sim, frame: frame.as_ref(), me, draw_feet, tactical, sightings }, &toggles);
        // Ours: the charges and the mission's objects take the light a character standing there would;
        // how the original lights them is not known
        let lit = |at: [f32; 3]| session.lighting.as_ref().map_or([1.0; 3], |l| crate::render::characters::standing_light(l, &level, &sim.visibility, at).tint);
        let modern_hud = rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Modern;
        crate::render::gadgets::draw_world(&sim, me, &session.map_num, textured, modern_hud, &lit);
        // The doors seen through (BT02's paper doors) over everything behind them: the rooms, the
        // characters, the marks, panes, casings, flashes and objects; then the holes in them, and
        // the dust, sparks and flashes in front of them
        crate::render::world::set_fog(&level_draw, &toggles, false);
        crate::render::world::draw_see_through_leaves(&level, &sim, &session, &level_draw, &toggles, &drawn, &mut textures);
        crate::render::effects::draw_door_holes(&scene, &assets, textured, &level_draw.see_through, toggles.blood);
        crate::render::effects::draw_front_effects(&scene, &assets, &pview.camera, toggles.blood, &paper_front);
        crate::render::world::set_fog(&level_draw, &toggles, false);
        draw_flashes(&assets, textured, &mut out, &|_| true);
        #[cfg(feature = "viewmodel")]
        let view_model = ViewModelPass { args: &args, assets: &assets, level: &level, sim: &sim, session: &session, toggles: &toggles, me, game_time, aspect, player_flash: &player_flash, player_ejector: player_ejector.as_ref(), view_to_map: drawn.view_to_map, gate_showing: overlay.gate.showing(), aim: pview.aim };
        #[cfg(feature = "viewmodel")]
        draw_view_model(view_model, &mut scene, &mut out);

        // The gadgets' effects go under the HUD: night vision, the scope, the sensor, a timed action's bar
        if toggles.first_person && session.net.is_none() && watch_pose.is_none() {
            let mut gadgets = sim.gadget_view(me);
            gadgets.night_fade = pview.night_fade;
            gadgets.night = pview.night_fade > 0.0;
            let modern = rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Modern;
            let panel = rogue_reborn::hud_modern::sensor_panel_shown(toggles.sensor_panel, toggles.hud_style);
            let scope_sight = sim.players[me].arms.weapon().is_some_and(|w| rogue_reborn::reticle::is_scope(&w.reticle));
            crate::render::gadgets::draw_screen(view[2], view[3], &gadgets, game_time, modern, panel, scope_sight, !toggles.third_person);
        }
        // A wound reddens the view for a moment; once a fallen operative's body is down the view
        // darkens. The HUD is drawn over it as it is. (See death_view.rs.)
        if session.net.is_none() && toggles.first_person && watch_pose.is_none() {
            if let Some(filter) = view_filter(&sim, me, game_time) {
                crate::render::gadgets::draw_filter(view[2], view[3], filter);
            }
        }

        // The 2D passes that follow are the window's
        hitches.lap(Phase::World);
        crate::render::window::set_window(&window);

        // A reticle set chosen in the options shows from the next frame, and so does a language
        // in the lobby's and the console's fonts
        assets.refresh_reticles();
        overlay.refresh_fonts();

        // Debug text and the HUD
        let team: Vec<usize> = squad.as_ref().map_or_else(|| vec![me], |squad| squad.team_slots(me));
        let selected: Vec<(usize, String)> = squad.as_ref().map_or_else(Vec::new, |squad| squad.tags(&sim));
        let hud = HudPass { args: &args, assets: &assets, level: &level, sim: &sim, me, team: &team, squad: squad.as_ref(), style: rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style), selected: &selected, game_time, w, h, fps, perf: perf.sample(), render_time, watch_pose, current_rooms: &current_rooms, drawn_rooms: &drawn.drawn_rooms, view, unit, framebuffer: window.get_framebuffer_size().into(), mode: if rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Original { quick.video_mode() } else { [0, 0] } };
        // Under the quick menu the view goes dark and its haze covers it; the HUD stays clear on top
        {
            let (fw, fh) = window.get_framebuffer_size();
            quick.draw_backdrop([fw, fh]);
        }
        // A picture asked for without the HUD (the launcher's mission pictures) shows the view alone
        let render_ms = if args.no_hud { 0.0 } else { overlay.draw_hud_and_debug(hud, &toggles, &timing, &pview, &session) };
        // The panel's windows run while it is on screen: always in the classic HUD, with `hud_dev` in the modern
        perf.set_shown(!args.no_hud && (!modern_hud || toggles.hud_dev));
        perf.push(raw_dt, render_ms);
        // The view that is the whole window has the ammo counter's icon in its corner, with a weapon in hand
        if !args.no_hud && view[3] == h && rogue_reborn::viewport::level_of_setting(toggles.view_level) == rogue_reborn::viewport::MAX_LEVEL && !modern_hud && !toggles.map.is_open() && toggles.first_person && watch_pose.is_none() && sim.players[me].arms.weapon().is_some() {
            let (fw, fh) = window.get_framebuffer_size();
            quick.draw_ammo_icon([fw, fh]);
        }

        // The lobby, the results and the chat, over the game, and the console over all
        overlay.draw_lobby(&mut session, &sim, me, game_time, &window, prompt.is_open());
        {
            let (fw, fh) = window.get_framebuffer_size();
            quick.draw([fw, fh]);
        }
        if prompt.is_open() {
            let (fw, fh) = window.get_framebuffer_size();
            draw_console(&prompt, &overlay.ui, &overlay.ui_gl, [fw, fh]);
        }

        hitches.lap(Phase::Hud);
        // The pad in use names its buttons on the card (--pad-labels names them as if one were)
        let pad_labels = args.pad_labels.or_else(|| toggles.pad_active.then(|| overlay.pad.labels()));
        if let Some(run) = testrun.run.as_mut() {
            run.set_pad(pad_labels);
            // A hidden run shows the phase --testrun-preview asks for, once the card asks its question
            if let Some(phase) = args.testrun_preview.as_deref().filter(|_| args.testrun_setup.is_some() && run.phase == rogue_reborn::testrun::Phase::Showing) {
                run.preview(phase);
            }
        }

        // F2: a screenshot and a text log of where the player is and what they see, the
        // screenshot mode's capture, and the benchmark's timing
        // The card is not in a picture the game takes, a dump or a mark, but a hidden run that only
        // sets a scene up shows it, to see what it asks
        let card = testrun.card(&|command| rogue_reborn::testrun_keys::label(&console.inputs_for(command), pad_labels));
        // A check's picture of its scene's end (--ref-frame) is the scene alone
        let card_in_picture = args.testrun_setup.is_some() && args.ref_frame.is_none();
        // In the modern style the card stands inside its margins and clear of its blocks: the other
        // teams' stack, the readout when it is on, the mission lines and the weapon's picture
        let card_clear = (rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Modern).then(|| {
            let (fw, fh) = window.get_framebuffer_size();
            let modern = rogue_reborn::hud_modern::ModernLayout::new(fw as f32, fh as f32, toggles.hud_scale, toggles.hud_max_aspect);
            let others = squad.as_ref().map_or(0, |s| s.team_lines(&sim, me).iter().filter(|l| !l.player).count().min(3));
            let dev_lines = if toggles.hud_dev { rogue_reborn::perf_panel::BASE_ROWS + toggles.room_debug as usize + session.net.is_some() as usize + (session.recorder.is_some() || session.playback.is_some()) as usize } else { 0 };
            crate::testrun_card::Clear { clearance: modern.card_clearance(others, dev_lines, 4), modern_scale: modern.scale }
        });
        if let Some(card) = card.as_ref().filter(|_| card_in_picture) {
            draw_card_over(&window, toggles.hud_scale, crate::testrun_card::size(toggles.testrun_card_size), card, card_clear.as_ref());
        }
        let mut team_lines: Vec<String> = squad.as_ref().map_or_else(Vec::new, |s| s.team_lines(&sim, me).iter().map(|l| format!("{} (team {}{}): step {}, {}", rogue_reborn::sim::squad::team::colour(l.number), l.number, if l.player { ", yours" } else { "" }, l.step, l.report())).collect());
        // The roster and the round's kills go in a dump, which is rare: they are made only for one
        let dumping = toggles.dump_requested || toggles.mark.is_some();
        // A dump also has each team's file: who is ahead of the point man and each man's line of fire
        if dumping && let Some(s) = squad.as_ref() {
            team_lines.extend(rogue_reborn::telemetry::files(&sim, s, me).iter().map(|e| e.to_json()));
        }
        let roster_lines: Vec<String> = if dumping { rogue_reborn::roster::rows(&sim, squad.as_ref(), me).iter().map(|r| r.line()).collect() } else { Vec::new() };
        let settings_lines = if dumping || toggles.clip.is_some() { settinglog::dump_lines(&settinglog::settings(&console, &mut toggles), &frame::rules_in_force(&toggles, squad.as_ref(), &session, &sim)) } else { Vec::new() };
        let timing_lines = hitches.dump_text();
        let capture = CapturePass { settings: &settings_lines, frame_timing: &timing_lines, args: &args, level: &level, sim: &sim, me, fps, render_ms, raw_dt, current_rooms: &current_rooms, drawn_rooms: &drawn.drawn_rooms, teams: &team_lines, roster: &roster_lines, kills: testrun.kill_feed(), staging: testrun.staging(), clip_over: testrun.clip_over, clip_live: testrun.clip_live(), clip_time: sim.time + testrun.held };
        if capture_frame(capture, &mut toggles, &mut timing, &mut overlay, &scene, &pview, &session, &mut window) {
            break;
        }
        hitches.lap(Phase::Capture);
        // The tester left the test run from its last summary: the game closes, which ends the session
        if testrun.left_run() {
            println!("test run left: closing the game");
            break;
        }

        // The test run's card, after the pictures are taken so that no dump or mark has it
        if let Some(card) = card.as_ref().filter(|_| !card_in_picture) {
            draw_card_over(&window, toggles.hud_scale, crate::testrun_card::size(toggles.testrun_card_size), card, card_clear.as_ref());
        }

        hitches.skip();
        window.swap_buffers();
        hitches.lap(Phase::Swap);
        if let Some(max) = args.max_fps {
            // Sleep most of the remaining frame time, then spin for accuracy
            let target = std::time::Duration::from_secs_f32(1.0 / max);
            loop {
                let left = target.saturating_sub(timing.last_step.elapsed());
                if left.is_zero() {
                    break;
                }
                if left > std::time::Duration::from_millis(2) {
                    std::thread::sleep(left - std::time::Duration::from_millis(1));
                } else {
                    std::hint::spin_loop();
                }
            }
        }
        hitches.lap(Phase::Pace);
        // The frame's end: a hitch or a second's summary goes to the events file
        let counts = rogue_reborn::hitch::Counts { rooms: drawn.drawn_rooms.len(), npcs: sim.npcs.len(), players: sim.players.iter().filter(|p| p.active).count() };
        let lines = hitches.finish(sim.time, sim_ticks, counts);
        testrun.log_timing(sim.time, lines);
    }

    // A clean exit or a restart saves what changed. A hidden run does not save on exit.
    // A test run never writes the player's config: what its cards set (viewmodel_arms 1) is theirs alone
    if !(args.screenshot.is_some() || args.dump || testrun.on()) && config.unsaved(&console, &mut toggles) {
        let mut out = Vec::new();
        config.save(&console, &mut toggles, &mut out);
        out.iter().for_each(|line| println!("{line}"));
    }
    // Let go of the window and the sound device first when restarting, so the new one has them to itself
    let release = if toggles.reload { Some((window, audio.sound)) } else { None };
    let back_to_shell = release.is_none();
    if let Some(l) = &live {
        l.end();
    }
    let restart = session.finish(&args, &sim, release, resume.as_deref());
    testrun.flush_log();
    if restart.is_some() {
        return restart;
    }
    // A game the shell started goes back to it when it ends; MAIN MENU (the quick menu's, the
    // results') goes to the shell's main menu, the results' CONTINUE to the screen the game was
    // started from, EXIT ends the program
    // With --exit-after every end exits (RETRY PLAN excepted, which plans the mission again).
    // The shell starts in this process's place, as a restart does, so what waits on the game (the
    // launcher) waits on until the shell's own end
    let shell = if back_to_shell { shell_run::shell_after(&args, leaving.as_ref(), quick.next_state.as_deref()) } else { None };
    if let Some(words) = shell.map(|w| shell_run::os_words(&w)) {
        if testrun.exit_code == 0 {
            return Some((words, "the shell again".to_string()));
        }
        // A test run's failure keeps its exit code: the shell starts beside it
        rogue_reborn::relaunch::again(&words, "the shell again");
    }
    if testrun.exit_code != 0 {
        std::process::exit(testrun.exit_code);
    }
    None
}

// The colour the player's own 3D view is multiplied by now, if any: once the body of their fallen
// operative is down, its darkening; before that, a wound's red for a moment (see death_view.rs)
fn view_filter(sim: &sim::Sim, me: usize, now: f32) -> Option<[f32; 3]> {
    use rogue_reborn::death_view::{brightness, hit_tint};
    match crate::frame::fallen_at(sim, me).filter(|&fallen| now >= fallen) {
        Some(fallen) => Some([brightness(now, fallen); 3]),
        None => hit_tint(now, sim.players.get(me)?.hit.map(|h| h.start)),
    }
}

// Ours: how far above a fallen operative's standing eye the floor under its eye is looked for, and
// how far above that floor the eye is kept, so that a body drawn into a slope does not put the view
// inside it
const FALLEN_EYE_SEARCH: f32 = 20.0;
const FALLEN_EYE_CLEARANCE: f32 = 10.0;
