use std::path::Path;
use glfw::Window;
use rogue_reborn::sim;
use rogue_reborn::telemetry::{mark_line, mark_saved_line, unique_stem};
use crate::args::Args;
use crate::debug::{DUMP_SAID, DebugReport, dump_saved_line, write_debug_dump};
use crate::opengl::*;
use crate::overlay::Overlay;
use crate::scene::Scene;
use crate::session::Session;
use crate::state::{Timing, Toggles};
use crate::view::PlayerView;

// How long F4 records, in seconds
pub const CLIP_SECONDS: f32 = 2.0;

/// Frames to skip before timing, while textures load
const BENCH_WARMUP: u32 = 30;

// What the capture reads besides the loop's structs
pub struct CapturePass<'a> {
    pub args: &'a Args,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub sim: &'a sim::Sim,
    pub me: usize,
    pub fps: f32,
    pub render_ms: f32,
    pub raw_dt: f32,
    pub current_rooms: &'a [&'a str],
    pub drawn_rooms: &'a [String],
    /// What each team of the mission is doing, a line each (see `Squad::report`)
    pub teams: &'a [String],
    /// Every actor, a line each (see `roster`), and the round's kills so far
    pub roster: &'a [String],
    pub kills: &'a [String],
    /// A test scene is still being set up, so a hidden run waits to take its picture
    pub staging: bool,
    /// The scene a check played is over: its clip is finished, and the loop ends
    pub clip_over: bool,
    /// The scene is staged and under way: a clip records from here, so its first picture is the scene's
    pub clip_live: bool,
    /// The scene's clock: the game's time, and the time it stood still under the quick menu, so
    /// the clip goes on through a pause
    pub clip_time: f32,
    /// The rules in force and every saved setting, for the dump (empty when no dump is asked for)
    pub settings: &'a [String],
    /// The last second's frame line and the last hitches (see `hitch`)
    pub frame_timing: &'a [String],
    /// The sounds playing and lately started, for the dump
    pub sounds: &'a [String],
    /// The session's folder, as the dump names it
    pub session_name: Option<&'a str>,
}

// Runs after the frame is drawn and before the buffers swap, so the readback sees the frame.
// Returns true when the loop is to end.
pub fn capture_frame(pass: CapturePass, toggles: &mut Toggles, timing: &mut Timing, overlay: &mut Overlay,
                     scene: &Scene, pview: &PlayerView, session: &Session, window: &mut Window) -> bool {
    let CapturePass { args, level, sim, me, fps, render_ms, raw_dt, current_rooms, drawn_rooms, teams, roster, kills, staging, clip_over, clip_live, clip_time, settings, frame_timing, sounds, session_name } = pass;
    // A check's scene is over: its last frame, drawn without the card, is the picture asked for
    if clip_over {
        if let Some(path) = &args.ref_frame {
            let (fw, fh) = window.get_framebuffer_size();
            let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| e.to_string())
                .and_then(|()| rogue_reborn::png::write_png(path, fw as u32, fh as u32, &read_framebuffer(fw, fh)).map_err(|e| e.to_string()));
            match written {
                Ok(()) => println!("wrote {} ({fw}x{fh})", path.display()),
                Err(e) => eprintln!("could not write {}: {e}", path.display()),
            }
            if toggles.recorder.is_none() {
                return true;
            }
        }
    }
    // A check's scene, picture by picture, over the whole scene
    if let Some(rec) = toggles.recorder.as_mut() {
        if clip_live && !clip_over && rec.due(clip_time) {
            let (fw, fh) = window.get_framebuffer_size();
            if let Err(e) = rec.push(clip_time, fw as u32, fh as u32, &read_framebuffer(fw, fh)) {
                eprintln!("could not write the clip: {e}");
            }
        }
        if clip_over {
            match rec.finish() {
                Ok(n) => println!("clip: {n} pictures and sheet.png"),
                Err(e) => eprintln!("could not finish the clip: {e}"),
            }
            return true;
        }
    }
    // RR_FRAME_SEQ=DIR:SECONDS (read once at start, see docs/development.md) writes a picture every SECONDS
    // of game time, with a line of what is in the air in DIR/seq.log: motion cannot be judged from one still
    if let Some((dir, step)) = toggles.seq.clone() {
        if timing.frames_drawn >= 2 && sim.time >= toggles.seq_next {
            toggles.seq_next = sim.time + step;
            let (fw, fh) = window.get_framebuffer_size();
            let n = toggles.seq_count;
            toggles.seq_count += 1;
            let _ = std::fs::create_dir_all(&dir);
            let rgb = read_framebuffer(fw, fh);
            let _ = rogue_reborn::png::write_png(&Path::new(&dir).join(format!("{n:04}.png")), fw as u32, fh as u32, &rgb);
            let eye = sim.eye(me);
            let air: Vec<String> = sim.thrown.iter().map(|t| format!("({:.0},{:.0},{:.0} v{:.0} fuse {:.2}{})", t.grenade.pos[0], t.grenade.pos[1], t.grenade.pos[2], (t.grenade.vel[0].powi(2) + t.grenade.vel[1].powi(2) + t.grenade.vel[2].powi(2)).sqrt(), t.grenade.fuse, if t.grenade.at_rest { " rest" } else { "" })).collect();
            let line = format!("{n:04} t={:.2} eye=({:.0},{:.0},{:.0}) hp={:.0} smoke={} air=[{}]\n", sim.time, eye[0], eye[1], eye[2], sim.players[me].hp, sim.smoke.len(), air.join(" "));
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(Path::new(&dir).join("seq.log")) {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }
    // A test run keeps its last seconds as small pictures, a frame every half second of game time
    if let Some(ring) = toggles.ring.as_mut() {
        if ring.due(sim.time) {
            let (fw, fh) = window.get_framebuffer_size();
            ring.push(sim.time, fw as u32, fh as u32, &read_framebuffer(fw, fh));
        }
    }
    // --frames: a picture each time the span's next moment comes
    if let Some((dir, every, _, to)) = &args.frames {
        if sim.time >= toggles.frames_due.0 && sim.time <= *to {
            let (fw, fh) = window.get_framebuffer_size();
            let _ = std::fs::create_dir_all(dir);
            let name = dir.join(format!("{:04}_t{:07.2}.png", toggles.frames_due.1, sim.time));
            if let Err(e) = rogue_reborn::png::write_png(&name, fw as u32, fh as u32, &read_framebuffer(fw, fh)) {
                eprintln!("frame not written: {e}");
            }
            toggles.frames_due = (toggles.frames_due.0 + every, toggles.frames_due.1 + 1);
            // Late frames skip the moments they missed
            while toggles.frames_due.0 < sim.time - every {
                toggles.frames_due.0 += every;
            }
        }
    }
    // F2: a screenshot and a text log of where the player is and what they see. A test run's mark
    // is the same, in a folder of its own with the latest AI events beside it.
    let marking = toggles.mark.take();
    if (toggles.dump_requested && (!args.dump || (timing.frames_drawn >= 2 && !staging))) || toggles.clip.is_some() || marking.is_some() {
        let one_dump = std::mem::take(&mut toggles.dump_requested);
        let clip_stem = toggles.clip.as_mut().map(|(_, dir, n)| {
            *n += 1;
            format!("{dir}/{:04}", *n)
        });
        let clipping = clip_stem.is_some();
        // Two asked for in one second get names of their own
        let stem = clip_stem.unwrap_or_else(|| unique_stem(&marking.as_ref().map_or_else(|| format!("{}/dump-{}{}", rogue_reborn::portable::debug_dir(), crate::debug::stamp(), crate::split::mark_suffix()), |(stem, _)| stem.clone())));
        // A clip's pictures are no marks of their own
        let asked = one_dump || marking.is_some();
        if asked {
            toggles.mark_lines.push(mark_line(sim.time, &stem));
        }
        let mut failed = std::mem::take(&mut toggles.mark_failed);
        let (fw, fh) = window.get_framebuffer_size();
        let rgb = read_framebuffer(fw, fh);
        // The camera the picture was drawn from: a dev camera's (`--view-fixed`, `--view-actor`) when one is asked
        let shown = crate::render::world::fixed_camera(args, sim).map(|([x, y, z, yaw, pitch], _)| crate::camera::Camera { position: [x, y, -z], yaw, pitch });
        let camera = shown.as_ref().unwrap_or(&pview.camera);
        let eye = [camera.position[0], camera.position[1], -camera.position[2]];
        let f = camera.get_forward();
        let dir = [f[0], f[1], -f[2]];
        let hit = sim.world.raycast_hit(eye, dir, 20000.0).map(|hit| {
            let point = [eye[0] + dir[0] * hit.dist, eye[1] + dir[1] * hit.dist, eye[2] + dir[2] * hit.dist];
            let material = hit.material.and_then(|m| level.drawn().materials.materials.get(m)).map_or("?", |m| m.filename.as_str());
            (hit, point, material)
        });
        let feet = [eye[0], eye[1] - if toggles.first_person { pview.eye_now } else { 0.0 }, eye[2]];
        let nearby_doors: Vec<String> = sim.doors.iter().zip(&sim.door_states)
            .filter_map(|(d, s)| {
                let c = d.center(s.open);
                let dist = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
                (dist <= 500.0).then(|| format!("{} {:.0} units away, {:.0}% open{}", d.name, dist, s.open * 100.0,
                    d.portal.map_or(String::new(), |p| format!(", portal {}", level.portals()[p].name))))
            })
            .collect();
        let depth_bits = {
            let mut bits = 0;
            unsafe { glGetIntegerv(GL_DEPTH_BITS, &mut bits) };
            bits
        };
        let hud_lines = overlay.hud_lines.borrow().clone();
        let order_keys = toggles.order_presses.dump_lines();
        let report = DebugReport {
            map_path: &session.map_path, map_num: &session.map_num, level, eye, feet, yaw: camera.yaw, pitch: camera.pitch, dir,
            hit, first_person: toggles.first_person, third_person: toggles.third_person, textured: toggles.textured, room_debug: toggles.room_debug, show_portals: toggles.show_portals, show_collisions: toggles.show_collisions, sprite_mode: toggles.sprite_mode, depth_bits,
            fps, render_ms, culling: sim.culling, portal_paths: args.portal_paths, room: current_rooms.first().copied(), drawn: drawn_rooms, collision: &sim.players[me].collision_rooms, player_rooms: &sim.players[me].player_rooms, render_rooms: &sim.players[me].render_rooms, doors: &nearby_doors,
            terrorists: &sim.terrorist_report(me), vehicles: &sim.vehicle_report(), teams, roster, kills, hud: &hud_lines, log: &overlay.recent_log.lines(), order_keys: &order_keys, settings, frame_timing, sounds, session: session_name,
        };
        if let Err(e) = std::fs::create_dir_all(Path::new(&stem).parent().unwrap_or(Path::new(&rogue_reborn::portable::debug_dir()))) {
            eprintln!("debug dump failed: {e:#}");
        }
        let mut events_written = false;
        match write_debug_dump(&report, &rgb, fw as u32, fh as u32, Some(stem.clone())) {
            Ok(stem) if !clipping => {
                println!("wrote {stem}.png and {stem}.txt");
                // Said on screen too, in either HUD's message place, so the player knows F2 took
                // (a test run's mark says so on its card)
                if marking.is_none() {
                    let line = dump_saved_line(&stem);
                    overlay.status.get_mut().push_kind(&line, sim.time + DUMP_SAID, sim.time, rogue_reborn::hud_modern::StatusKind::Said);
                    overlay.feed.push((sim.time + DUMP_SAID, line, [0.95, 0.95, 0.95]));
                    if overlay.feed.len() > 5 {
                        overlay.feed.remove(0);
                    }
                }
                if let Some((_, events)) = &marking {
                    match std::fs::write(Path::new(&stem).with_file_name("events.jsonl"), events) {
                        Ok(()) => events_written = true,
                        Err(e) => {
                            eprintln!("could not write the mark's events: {e:#}");
                            failed.push(format!("events: {}", e.kind()));
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("debug dump failed: {e:#}");
                failed.push(e.downcast_ref::<std::io::Error>().map_or_else(|| "dump".to_string(), |e| format!("dump: {}", e.kind())));
            }
        }
        if asked {
            let mut ok: Vec<&str> = ["png", "txt"].into_iter().filter(|ext| Path::new(&format!("{stem}.{ext}")).exists()).collect();
            if events_written {
                ok.push("events");
            }
            toggles.mark_lines.push(mark_saved_line(sim.time, &stem, &ok, &failed));
        }
        if toggles.clip.as_ref().is_some_and(|(start, ..)| start.elapsed().as_secs_f32() >= CLIP_SECONDS) {
            if let Some((_, dir, n)) = toggles.clip.take() {
                println!("recorded {n} frames in {dir}");
            }
        }
        if args.dump && one_dump {
            return true;
        }
    }

    // Screenshot mode: capture after a couple of frames so textures are
    // uploaded and the context has settled, then exit.
    timing.frames_drawn += 1;
    // Timing for benchmarks (--walk N --hold X --max-fps 10000), after a warm-up
    if timing.frames_drawn > BENCH_WARMUP {
        timing.bench = (timing.bench.0 + 1, timing.bench.1 + render_ms as f64, timing.bench.2 + raw_dt as f64 * 1000.0);
    }
    // A replay ends when the recording does
    let replay_over = session.playback.as_ref().is_some_and(|p| p.finished());
    if replay_over && args.screenshot.is_none() {
        window.set_should_close(true);
    }
    if let Some(path) = &args.screenshot {
        let done = if session.playback.is_some() { replay_over } else { timing.frames_drawn >= args.walk.map_or(3, |n| n.max(3)) && !staging };
        if done {
            if timing.bench.0 > 0 {
                println!("timing over {} frames: render {:.3} ms, whole frame {:.3} ms", timing.bench.0, timing.bench.1 / timing.bench.0 as f64, timing.bench.2 / timing.bench.0 as f64);
            }
            match save_screenshot(window, path) {
                Ok(()) => {
                    // Live casings per owner, so the gate sees ejections that first person hides
                    let mut owners = std::collections::BTreeMap::<usize, usize>::new();
                    for c in scene.casings.iter() {
                        *owners.entry(c.owner).or_default() += 1;
                    }
                    let list: Vec<String> = owners.iter().map(|(o, n)| format!("{o}={n}")).collect();
                    println!("casings: {}", if list.is_empty() { "none".to_string() } else { list.join(" ") });
                }
                Err(e) => {
                    eprintln!("failed to write screenshot: {e}");
                    std::process::exit(1);
                }
            }
            return true;
        }
    }
    false
}

pub(crate) fn save_screenshot(window: &glfw::Window, path: &Path) -> std::io::Result<()> {
    let (fw, fh) = window.get_framebuffer_size();
    let rgb = read_framebuffer(fw, fh);
    rogue_reborn::png::write_png(path, fw as u32, fh as u32, &rgb)?;
    println!("wrote {} ({fw}x{fh})", path.display());
    Ok(())
}
