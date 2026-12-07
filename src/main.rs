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
mod opengl;
mod overlay;
mod pad_input;
mod player;
mod quick_menu;
mod render;
mod scene;
mod session;
mod shell_gl;
mod shell_run;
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
use rogue_reborn::binds::Action;
use rogue_reborn::fov::aim_step;
use rogue_reborn::config::ConfigFile;
#[cfg(feature = "viewmodel")]
use rogue_reborn::combat::NpcState;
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

fn main() {
    let mut args = parse_args();
    // The game's data, which the config can name
    let saved = args.config_path().as_ref().ok().and_then(|p| rogue_reborn::config::saved_game_dir(p));
    let game_dir = args.game_dir.as_ref().map(|d| std::path::absolute(d).unwrap_or_else(|_| d.clone()));
    match rogue_reborn::gamedata::find_install(game_dir.as_deref(), saved.as_deref()) {
        Ok(Some(dir)) => {
            println!("reading the game from {}", dir.display());
            rogue_reborn::gamedata::set_root(dir);
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
    // Nothing to play, or a shell card of a test list: the original's menus
    let card = shell_run::card(&args);
    if card.is_some() || shell_run::wanted(&args) {
        match shell_run::run(&mut args, card) {
            shell_run::Ended::Done => return,
            // Without the menus (no data/menus.toml) rr plays its default level, as before
            shell_run::Ended::NoShell => {}
        }
    }
    // A test run says which level, mission and team to start with, so it is read first
    let mut testrun = TestRunClient::start(&mut args);
    let loading = Instant::now();
    let Some((mut session, world)) = Session::start(&mut args) else { return };
    let level = session.level.clone();
    let level_radius = level_radius(&level);

    let (mut glfw, mut window, events) = window::open(&args);

    let Game { camera, mut assets, mut sim, mut me, mut npc_actor, eye_height, crouch_eye_height, mut squad } = session.start_game(&args, world);
    // The sim notes shots, hits and kills for the event log (see `eventlog`)
    sim.trace_on = !args.no_telemetry;
    // Alone, what each operative does counts for the mission's results
    if session.net.is_none() {
        sim.count_alone();
    }
    let mut scene = Scene::default();
    let mut pview = PlayerView::new(camera, eye_height, sim.players[me].player.pos);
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
    testrun.settings = if testrun.on() { console.snapshot(&mut toggles) } else { Vec::new() };
    let last_step = Instant::now();
    let level_draw = LevelDraw::new(&level, &sim, &session.map_num, &session.map_path, args.demo);
    let mut pressed = Pressed::default();
    let mut audio = Audio::new(&args, &session.map_path);
    // A scripted run, or a replay, takes one tick a frame instead of keeping time
    let scripted = args.walk.is_some() || ((!args.keys.is_empty() || !args.typed.is_empty()) && session.net.is_none()) || args.testrun_setup.is_some();
    let mut timing = Timing::new(scripted || (session.playback.is_some() && args.screenshot.is_some()), last_step);
    for line in &args.exec {
        Controls { console: &mut console, prompt: &mut prompt, config: &mut config, toggles: &mut toggles, pview: &mut pview, pressed: &mut pressed, session: &mut session, window: &mut window, testrun: &mut testrun }.run(line);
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
    let mut leaving: Option<rogue_reborn::shell::Effect> = None;
    let mut still = (f32::NAN, 0.0f32);
    report_load_time(loading.elapsed());

    while !window.should_close() {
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
        timing.fast = testrun.fast;
        let ticked = run_ticks(TickPass { me, base_speed }, &mut sim, &mut session, &mut squad, &mut toggles, &mut timing, &console, &mut pview, &mut pressed);
        let FrameTicks { me: controlled, raw_dt, step_dt, events, shown } = ticked;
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
        let frame_dt = if timing.fixed_step { sim::TICK } else { raw_dt.min(0.05) };
        quick_menu::note(&quick, &mut testrun, &mut still, timing.paused, sim.time, frame_dt);
        // What the team said to the orders just given: the leader of the team that obeys speaks
        if let Some(squad) = squad.as_mut() {
            for said in squad.take_said_at(sim.time) {
                audio.say_then(said.line, said.then, squad.sex_of(said.speaker), said.roll);
            }
        }
        audio.radio_tick(sim.time);
        for file in audio.take_voiced() {
            if audio.sound.as_ref().is_some_and(|s| s.log) {
                println!("radio: {file}");
            }
            testrun.note_voice(file);
        }
        testrun.frame(raw_dt * 1000.0);
        testrun.record(&mut sim, squad.as_ref(), me);
        testrun.observe(&sim, squad.as_mut(), me, &events, raw_dt, &out.drawn, overlay.waypoint_shown());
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
                        rogue_reborn::live::Control::Quit => window.set_should_close(true),
                    }
                }
            }
        }
        let game_time = sim.time;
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
                scene.corpses.clear();
                overlay.feed.clear();
            }
        }

        // Holding +walk aims: both views narrow and the gun comes to the middle, over aim_time
        let aiming = console.down(Action::Walk) && toggles.first_person && !toggles.third_person && !pview.watch.watching()
            && sim.players[me].respawn_at.is_none() && !overlay.gate.showing() && !prompt.is_open();
        pview.aim = aim_step(pview.aim, aiming, step_dt, toggles.aim_time);

        let watched = pview.dead_and_watching(&view_pass, &session, &toggles, &frame);
        let Watched { watch_pose, watched_body, camera_feet } = watched;

        pview.fade_blast(&mut audio, step_dt);

        // What happened in the ticks: sounds to play, effects to draw, lines for the log
        let team_now: Vec<usize> = squad.as_ref().map_or_else(Vec::new, |squad| squad.team_slots(me));
        let pass = EventPass { args: &args, assets: &assets, me, team: &team_now, game_time, watch_pose, player_ejector: player_ejector.as_ref() };
        handle_events(events, pass, &mut sim, &mut audio, &mut pview, &mut overlay, &mut scene);
        // Dead or watching, the view is not the player's own: nothing of a flash stays on it
        if sim.players[me].respawn_at.is_some() || watch_pose.is_some() {
            pview.clear_flash();
        }
        // The pool under each body that has finished falling: drawn only, from the bodies' own state
        if let Some(chars) = sim.characters.as_ref() {
            scene.pools.update(&sim.npcs, game_time, toggles.blood, &|m| chars.frames_of(m), &|npc, t| {
                // The middle of the posed body, in the world: a function of the character's
                // state (its motion and where it fell) and `t`, the same on every machine
                let pose = chars.pose(npc, t, 0.0);
                (!pose.is_empty()).then(|| {
                    let n = pose.len() as f32;
                    let m = [pose.iter().map(|p| p[0]).sum::<f32>() / n, pose.iter().map(|p| p[1]).sum::<f32>() / n, pose.iter().map(|p| p[2]).sum::<f32>() / n];
                    let w = chars.placement(npc).to_world(m);
                    [w[0], w[2]]
                })
            });
        }

        if toggles.first_person {
            // The animation follows what the player is trying to do, and plays at the pace
            // they actually move (a wall stops it)
            let dt = step_dt;
            let wanted = movement_from_keys(shown.forward, shown.back, shown.left, shown.right, shown.run);
            let moved = sim.players[me].moved_speed;
            // A wall stops the walking animation; standing still can fire or reload
            let walking = wanted != Movement::Idle && moved >= 5.0;
            let now = if walking {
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
            pview.player_hip_turn = hip_turn(shown.forward, shown.back, shown.left, shown.right);
            let crouched = sim.players[me].player.crouched;
            let limp = sim.players[me].leg_wounds > 0;
            let pace = animation_pace(pview.movement, crouched, limp);
            let rate = if matches!(pview.movement, Movement::Idle | Movement::Fire | Movement::Reload | Movement::Throw) { 1.0 } else { (moved / (pace * args.speed_scale.unwrap_or(1.0))).clamp(0.5, 3.0) * args.anim_scale.unwrap_or(1.0) };
            let frames = assets.player_motions.get(pview.movement, crouched, limp).map_or(1, |m| m.frames.max(1)) as f32;
            // A reload's frame follows its progress, and is picked where the body is drawn
            pview.player_frame = if let (Movement::Throw, Some(th)) = (pview.movement, sim.players[me].throw) {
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
                        snd.play(&name, gain);
                    }
                }
            }
        }

        // Reload, firing and ambient sound
        // Under the lobby or the quick menu the game's own sounds stop
        audio.play_frame(&sim, me, &level, &pview, overlay.gate.showing() || timing.paused, game_time, step_dt);
        let music_team = if team_now.is_empty() { vec![me] } else { team_now.clone() };
        let (down, _) = crate::overlay::mission_music(&sim, &music_team, me, fell, session.net.is_some());
        // The debrief's track plays when the debriefing comes up, as the original's does
        let end = quick.debrief_outcome().map(|o| if o == rogue_reborn::shell::debrief::Outcome::Success { rogue_reborn::music::End::Won } else { rogue_reborn::music::End::Lost });
        audio.update_music(toggles.music, toggles.music_volume, rogue_reborn::music::MissionMusic::from_index(toggles.music_mission), down, end, sim.time);
        for file in audio.take_music_started() {
            testrun.note_music(file);
        }

        let current_rooms: Vec<&str> = sim.players[me].current_room.map(|i| level.rooms.rooms[i].section_name.as_str()).into_iter().collect();
        if toggles.room_debug && current_rooms != toggles.last_rooms {
            println!("in rooms: {current_rooms:?}");
            toggles.last_rooms = current_rooms.iter().map(|s| s.to_string()).collect();
        }

        // Compute dynamic aspect and clip planes
        let (w, h) = window.get_size();
        let aspect = (w as f32 / h.max(1) as f32).max(0.1);
        // A flashbang just seen goes where it was on the screen, as the view looks now
        pview.place_flash(rogue_reborn::fov::half_view_tan(toggles.world_fov(pview.aim)), aspect);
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
        toggles.night = toggles.first_person && session.net.is_none() && watch_pose.is_none() && sim.gadgets.night(me);
        let world = WorldPass { args: &args, level: &level, sim: &sim, session: &session, level_draw: &level_draw, me, game_time, aspect, z_near, z_far, watch_pose, camera_feet, current_rooms: &current_rooms };
        let drawn = draw_world(world, &toggles, &mut pview, &mut textures);
        let characters = CharacterPass { args: &args, assets: &assets, level: &level, sim: &sim, session: &session, toggles: &toggles, timing: &timing, drawn: &drawn, frame: frame.as_ref(), me, game_time, step_dt, npc_actor: &npc_actor, player_flash: &player_flash, npc_flash: &npc_flash, watched_body, draw_feet, player_ejector: player_ejector.as_ref() };
        draw_characters(&characters, &pview, &mut scene, &mut out);
        let textured = toggles.textured;
        // Additive light sprites are drawn unfogged
        crate::render::world::set_fog(&level_draw, &toggles, false);
        if toggles.dynamic_blast_light {
            draw_blast_lights(&mut scene.blast_lights, &assets, textured, step_dt);
        } else {
            scene.blast_lights.clear();
        }
        crate::render::world::set_fog(&level_draw, &toggles, true);
        for d in scene.decals.iter_mut() {
            if let Some(i) = d.door() {
                if let (Some(door), Some(state)) = (sim.doors.get(i), sim.door_states.get(i)) {
                    d.follow(door, state.open);
                }
            }
        }
        draw_marks(&mut scene, &assets, textured, &pview.camera, step_dt, game_time, toggles.blood);
        let glass = GlassPass { sim: &sim, level: &level, session: &session, drawn: &drawn, textured, step_dt };
        draw_panes(glass, &mut scene.fractures, &mut textures);
        let casings = CasingPass { sim: &sim, assets: &assets, level: &level, toggles: &toggles, drawn: &drawn, camera: &pview.camera, view_to_map: drawn.view_to_map, me, game_time, step_dt, gate_showing: overlay.gate.showing() };
        draw_casings(casings, &mut scene, &mut audio, &mut out);
        crate::render::world::set_fog(&level_draw, &toggles, false);
        draw_flashes(&assets, textured, &mut out);
        draw_outlines(OutlinePass { level: &level, sim: &sim, frame: frame.as_ref(), me, draw_feet }, &toggles);
        crate::render::gadgets::draw_world(&sim, me);
        #[cfg(feature = "viewmodel")]
        let view_model = ViewModelPass { args: &args, assets: &assets, level: &level, sim: &sim, session: &session, toggles: &toggles, me, game_time, aspect, player_flash: &player_flash, player_ejector: player_ejector.as_ref(), view_to_map: drawn.view_to_map, gate_showing: overlay.gate.showing(), aim: pview.aim };
        #[cfg(feature = "viewmodel")]
        draw_view_model(view_model, &mut scene, &mut out);

        // The gadgets' effects go under the HUD: night vision, the scope, the sensor, a timed action's bar
        if toggles.first_person && session.net.is_none() && watch_pose.is_none() {
            crate::render::gadgets::draw_screen(w, h, &sim.gadget_view(me), game_time);
        }

        // Debug text and the HUD
        let team: Vec<usize> = squad.as_ref().map_or_else(|| vec![me], |squad| squad.team_slots(me));
        let selected: Vec<(usize, String)> = squad.as_ref().map_or_else(Vec::new, |squad| squad.tags(&sim));
        let hud = HudPass { args: &args, assets: &assets, level: &level, sim: &sim, me, team: &team, squad: squad.as_ref(), style: rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style), selected: &selected, game_time, w, h, fps, render_time, watch_pose, current_rooms: &current_rooms, drawn_rooms: &drawn.drawn_rooms };
        // Under the quick menu the view goes dark and its haze covers it; the HUD stays clear on top
        {
            let (fw, fh) = window.get_framebuffer_size();
            quick.draw_backdrop([fw, fh]);
        }
        let render_ms = overlay.draw_hud_and_debug(hud, &toggles, &timing, &pview, &session);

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

        // F2: a screenshot and a text log of where the player is and what they see, the
        // screenshot mode's capture, and the benchmark's timing
        // The card is not in a picture the game takes, a dump or a mark, but a hidden run that only
        // sets a scene up shows it, to see what it asks
        let pad_labels = toggles.pad_active.then(|| overlay.pad.playstation_labels());
        let card = testrun.card(&|command| rogue_reborn::testrun_keys::label(&console.inputs_for(command), pad_labels));
        let card_in_picture = args.testrun_setup.is_some();
        // In the modern style the card stands inside its margins and clear of its blocks: the other
        // teams' stack, the readout when it is on, the mission lines and the weapon's picture
        let card_clear = (rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style) == rogue_reborn::hud_modern::HudStyle::Modern).then(|| {
            let (fw, fh) = window.get_framebuffer_size();
            let modern = rogue_reborn::hud_modern::ModernLayout::new(fw as f32, fh as f32, toggles.hud_scale, toggles.hud_max_aspect);
            let others = squad.as_ref().map_or(0, |s| s.team_lines(&sim, me).iter().filter(|l| !l.player).count().min(3));
            let dev_lines = if toggles.hud_dev { 1 + toggles.room_debug as usize } else { 0 };
            crate::testrun_card::Clear { clearance: modern.card_clearance(others, dev_lines, 4), modern_scale: modern.scale }
        });
        if let Some(card) = card.as_ref().filter(|_| card_in_picture) {
            draw_card_over(&window, toggles.hud_scale, card, card_clear.as_ref());
        }
        let team_lines: Vec<String> = squad.as_ref().map_or_else(Vec::new, |s| s.team_lines(&sim, me).iter().map(|l| format!("{} (team {}{}): step {}, {}", rogue_reborn::sim::squad::team::colour(l.number), l.number, if l.player { ", yours" } else { "" }, l.step, l.report())).collect());
        // The roster and the round's kills go in a dump, which is rare: they are made only for one
        let dumping = toggles.dump_requested || toggles.mark.is_some();
        let roster_lines: Vec<String> = if dumping { rogue_reborn::roster::rows(&sim, squad.as_ref(), me).iter().map(|r| r.line()).collect() } else { Vec::new() };
        let capture = CapturePass { args: &args, level: &level, sim: &sim, me, fps, render_ms, raw_dt, current_rooms: &current_rooms, drawn_rooms: &drawn.drawn_rooms, teams: &team_lines, roster: &roster_lines, kills: testrun.kill_feed(), staging: testrun.staging(), clip_over: testrun.clip_over, clip_live: testrun.clip_live(), clip_time: sim.time + testrun.held };
        if capture_frame(capture, &mut toggles, &mut timing, &mut overlay, &scene, &pview, &session, &mut window) {
            break;
        }

        // The test run's card, after the pictures are taken so that no dump or mark has it
        if let Some(card) = card.as_ref().filter(|_| !card_in_picture) {
            draw_card_over(&window, toggles.hud_scale, card, card_clear.as_ref());
        }

        window.swap_buffers();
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
    session.finish(&args, &sim, release, resume.as_deref());
    testrun.flush_log();
    // A game the shell started goes back to it when it ends; MAIN MENU (the quick menu's, the
    // results') goes to the shell's main menu, the results' CONTINUE to the screen the game was
    // started from, EXIT ends the program
    if back_to_shell {
        match leaving {
            Some(rogue_reborn::shell::Effect::Quit) => {}
            Some(rogue_reborn::shell::Effect::MainMenu) => shell_run::back_to_shell(&args, Some("main_menu")),
            Some(rogue_reborn::shell::Effect::Continue) => shell_run::back_to_shell(&args, None),
            _ => shell_run::return_to_shell(&args),
        }
    }
    if testrun.exit_code != 0 {
        std::process::exit(testrun.exit_code);
    }
}
