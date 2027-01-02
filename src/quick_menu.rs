//! The original's in-game QUICK MENU (Esc in a mission): the shell's (`rogue_reborn::shell`)
//! window, its prompt and its options window, drawn over the game with the shell's renderer. The
//! menus are read the first time it opens. Alone, the game stands still under it (the original
//! pauses its game unless the game is a network one).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rogue_reborn::binds::Input;
use rogue_reborn::shell::debrief::{Debrief, Health, Objective, Operative, Outcome};
use rogue_reborn::shell::{Cvar, Effect, Shell};

use rogue_reborn::testrun_expect::MenuFacts;

use crate::args::Args;
use crate::audio::Audio;
use crate::input::{hand_off, Controls};
use crate::overlay::Overlay;
use crate::movie_player::MoviePlayer;
use crate::shell_gl::{Fit, ShellGl};

/// The game a frame's quick menu and results read: the sim, its teams, the player
pub struct World<'a> {
    pub sim: &'a rogue_reborn::sim::Sim,
    pub squad: Option<&'a rogue_reborn::sim::squad::Squad>,
    pub me: usize,
}

/// How long the game goes on after the mission is won, and after it is lost, before the
/// debriefing (the game's defaults: 3 and 6 seconds of game time)
pub const AFTER_WIN: f32 = 3.0;
pub const AFTER_LOSS: f32 = 6.0;

/// The frame's keys for the quick menu: Esc or the pad's Menu opens it, where the game has one
/// (alone, the mission going on); while open it has them all. A mission over goes on a little,
/// then the debriefing shows its results. Then what they ask for: a setting, a sound, the mission
/// going on, again, or leaving (`leaving`, which the end of the program acts on; a test run stays
/// in its scene, and its lines read the words it would have left with).
pub fn in_game(quick: &mut QuickMenu, leaving: &mut Option<Effect>, args: &Args, overlay: &mut Overlay, audio: &mut Audio, c: &mut Controls, world: &World) {
    quick.from_campaign = campaign_start(args.from_shell.as_deref());
    quick.from_shell = args.from_shell.clone();
    quick.course = args.course();
    // The man the player drives now, unless he is watching
    if !world.squad.is_some_and(|q| q.observing()) && !quick.played.contains(&world.me) {
        quick.played.push(world.me);
    }
    let alone = c.session.net.is_none() && c.session.playback.is_none();
    // In a split screen's window it opens too, and the server stands still for everyone
    let couch = crate::split::window().is_some() && c.session.net.as_ref().is_some_and(|(client, _)| client.round.phase == rogue_reborn::net::round::Phase::Open);
    // A new mission played alone waits behind the original's start prompt, the game standing still,
    // while the setting is on: the game's first frame (a restart's too), or in a test run the
    // scene's start. Not in a replay: whether the original shows it there is not known
    let starts = if c.testrun.on() { quick.scene_starts(c.testrun.under_way()) } else { !std::mem::replace(&mut quick.begun, true) };
    if starts && alone && c.toggles.start_prompt && !quick.is_open() && quick.open_start_prompt() {
        c.toggles.menu_open = true;
        hand_off(overlay, c);
    }
    // A hunt that ends under the open menu closes it, so that its results are answered by a press made for them
    if crate::split::window().is_some() && !couch && quick.is_open() {
        quick.close();
        c.toggles.menu_open = false;
        hand_off(overlay, c);
    }
    // The pad's pointer first: a button that hides it then acts on the ring
    for ev in overlay.pad.take_pointer() {
        quick.pointer(ev);
    }
    for (input, down) in std::mem::take(&mut c.pressed.menu_keys) {
        if quick.is_open() {
            quick.input(input, down);
            continue;
        }
        if !down || !matches!(input, Input::Escape | Input::PadMenu) {
            continue;
        }
        // In a server's game and in a replay Esc quits as before; the pad's Menu does nothing there
        if (alone || couch) && quick.open(crate::shell_run::cvars_of(c.console, c.toggles), crate::shell_run::stock_of(c.console)) {
            c.toggles.menu_open = true;
            hand_off(overlay, c);
        } else if input == Input::Escape {
            c.window.set_should_close(true);
        }
    }
    // The `status` command: STATUS DISPLAY over the game, which CONTINUE goes back to
    if std::mem::take(&mut c.pressed.status) && !quick.is_open() {
        open_results(quick, Outcome::Failure, true, overlay, c, world, args, false);
    }
    // God mode at any time in the mission is a cheat: its win wins no medal
    quick.cheated |= world.sim.god || world.sim.cheats.cheated;
    // The mission is over: the game goes on a moment, then the debriefing
    // A replay ends in its results too, once its file is played to the end (its last tick played and checked)
    let replaying = c.session.net.is_none() && c.session.playback.is_some();
    if (alone || replaying) && !quick.debriefed {
        let ran_out = replaying && c.session.playback.as_ref().is_some_and(|p| p.finished());
        let status = world.sim.mission_status().map(|s| s.outcome);
        let end = if replaying { replay_end(status, ran_out) } else { replay_debrief(status, false) };
        // The wait runs from the end itself, also where unlimited practice lets the mission go on past it
        if end.is_some() {
            quick.ended_at.get_or_insert(world.sim.time);
        }
        let end = practice_end(end, world.sim.play_on && !replaying, world.sim.men_standing() as u32);
        if let Some(o) = end {
            let since = *quick.ended_at.get_or_insert(world.sim.time);
            let wait = if ran_out { 0.0 } else if o == Outcome::Success { AFTER_WIN } else { AFTER_LOSS };
            if world.sim.time - since >= wait && !quick.is_open() {
                quick.debriefed = true;
                // A replay wins no medal
                let recorded = o == Outcome::Success && !replaying && !quick.cheated && !c.testrun.on() && record_custom_win(args);
                open_results(quick, o, false, overlay, c, world, args, recorded);
                quick.leave_due = true;
            }
        }
    }
    if quick.leave_due && !quick.movie_due() {
        quick.leave_due = false;
        leave_for_launcher(quick, leaving, args, c);
    }
    let ((ww, wh), (fw, fh)) = (c.window.get_size(), c.window.get_framebuffer_size());
    quick.sizes = [[ww, wh], [fw, fh]];
    quick.play_movie(audio.sound.as_mut());
    quick.scaled = c.toggles.menu_scale == 1;
    quick.set_pad(c.toggles.pad_active.then(|| overlay.pad.labels()));
    let mut preset = false;
    for e in quick.frame([ww, wh], [fw, fh], overlay.menu_pointer.take(), 1.0 / 60.0) {
        match e {
            // In a split screen leaving is for everyone, and so is another go; the results come at the hunt's end
            Effect::Abort | Effect::MainMenu | Effect::Quit | Effect::Retry | Effect::Status if crate::split::window().is_some() => {
                if let (Some((client, _)), true) = (c.session.net.as_mut(), e != Effect::Status) {
                    client.ask_once(if e == Effect::Retry { rogue_reborn::net::proto::LobbyCommand::Again } else { rogue_reborn::net::proto::LobbyCommand::EndHunt });
                }
            }
            // The options window's changes take at once, through the console
            Effect::Chosen(names) => c.config.keep(&names),
            Effect::Cvar(line) => {
                // DETAIL LEVEL writes its preset's rows right after it: they are the preset's
                preset |= line.starts_with("detail_level ");
                c.run_as(&line, if preset { "preset" } else { "menu" });
            }
            // The start prompt's OK: the mission goes on; its never-show box keeps it off from now
            // on (the setting is saved with the others)
            Effect::StartMission { prompt_again } => c.run_as(&format!("start_prompt {}", prompt_again as u8), "menu"),
            Effect::Sound(name) => {
                if let (Some(snd), Some(path)) = (audio.sound.as_mut(), quick.sound_path(&name)) {
                    snd.from("menu").play_path(&path, 1.0);
                }
            }
            Effect::TestSound(left) => {
                if let Some((row, file)) = rogue_reborn::sound::test_sound(left)
                    && let (Some(snd), Some(path)) = (audio.sound.as_mut(), rogue_reborn::langpath::find_with(file, |f| quick.sound_path(f)))
                {
                    snd.levels = c.toggles.sound_levels;
                    snd.play_test(row, &path, rogue_reborn::sound::test_level(&c.toggles.sound_levels, row));
                }
            }
            // STATUS DISPLAY: the results so far, over the game
            Effect::Status => open_results(quick, Outcome::Failure, true, overlay, c, world, args, false),
            // ABORT MISSION: the debriefing, the mission aborted
            Effect::Abort => {
                quick.debriefed = true;
                open_results(quick, Outcome::Aborted, false, overlay, c, world, args, false);
                leave_for_launcher(quick, leaving, args, c);
            }
            Effect::MainMenu | Effect::Quit | Effect::Continue | Effect::Retry | Effect::RetryPlan => {
                // A won campaign mission's CONTINUE saves the next mission's roster and goes to its planning
                if e == Effect::Continue && !c.testrun.on() {
                    quick.next_state = args.from_shell.as_deref().and_then(|f| quick.campaign_continue(f));
                    // The results file says so, so the launcher does not save it again
                    if continue_saved(quick.next_state.as_deref()) {
                        mark_continued(c);
                    }
                }
                let words = match e {
                    Effect::Quit => vec!["quit".to_string()],
                    Effect::Retry => vec!["restart".to_string()],
                    Effect::MainMenu => crate::shell_run::shell_words(args, Some("main_menu")),
                    Effect::RetryPlan => crate::shell_run::shell_words(args, crate::shell_run::retry_plan_state(args).as_deref()),
                    _ => crate::shell_run::shell_words(args, quick.next_state.as_deref()),
                };
                println!("results: {:?}, leaving for: {}", e, words.join(" "));
                c.testrun.menu.leaves = words;
                if !c.testrun.on() {
                    if e == Effect::Retry {
                        // RETRY ACTION: the mission again, as the restart command starts it
                        c.run("restart");
                    } else {
                        *leaving = Some(e);
                        c.window.set_should_close(true);
                    }
                }
            }
            _ => {}
        }
    }
    // Closed (RETURN TO MISSION, its prompt's answer, its options window closing): the game has
    // the keys again
    if c.toggles.menu_open && !quick.is_open() {
        c.toggles.menu_open = false;
        hand_off(overlay, c);
    }
    overlay.pad.set_menu(quick.pointer_menu());
    if let (Some(_), Some((client, _))) = (crate::split::window(), c.session.net.as_mut()) {
        overlay.told.tell(client, c.toggles.menu_open, overlay.pad.lost());
    }
}

/// Whether a mission's end goes straight back to the launcher, which shows the results file on its RESULTS page (every
/// team, the extra stats), in place of rr's debriefing window: the launcher started this game (`attempt`, its
/// start's word) and waits for it to end (`exit_after`, its Return to the launcher option). rr started alone, a game
/// that goes back to rr's menus and a test run's scenes keep rr's debriefing window
pub fn launcher_takes_results(exit_after: bool, attempt: Option<&str>, testrun: bool) -> bool {
    exit_after && attempt.is_some() && !testrun
}

/// At a mission's end, once its results file is written: when the launcher takes the results, the game ends at once,
/// or after the campaign's end movie
fn leave_for_launcher(quick: &mut QuickMenu, leaving: &mut Option<Effect>, args: &Args, c: &mut Controls) {
    let attempt = rogue_reborn::results_file::attempt_from_env();
    if launcher_takes_results(args.exit_after, attempt.as_deref(), c.testrun.on()) {
        println!("results: the launcher shows them, leaving");
        // The window may not have shown yet, and will not now
        quick.log_results();
        *leaving = Some(Effect::Quit);
        c.window.set_should_close(true);
    }
}

/// Whether the campaign's end movie may stand before these results: the mission's own, whoever
/// started the game, and not in a test run's scene or a picture or dump run
fn end_movie_may_play(args: &Args, in_game: bool, testrun: bool) -> bool {
    !in_game && !testrun && !args.dump && args.screenshot.is_none()
}

/// The name a mission won from the custom mission screen goes by in the wins file (its file's
/// name, in capitals): from the screen's state the game was started with (`custom_mission:` its
/// type, level, difficulty, terrorists) and the mission's name; none for a mission started
/// otherwise (a campaign's, training, a test run's)
pub fn custom_win_key(from_shell: Option<&str>, mission: Option<&str>, types: &[rogue_reborn::exe_tables::MissionType]) -> Option<String> {
    let mut parts = from_shell?.split(':');
    if parts.next()? != "custom_mission" {
        return None;
    }
    let kind: usize = parts.next()?.parse().ok()?;
    let ext = types.get(kind)?.ext.clone();
    Some(rogue_reborn::shell::rewards::key(mission.filter(|m| !m.is_empty())?, &ext))
}

/// The name this game's win goes by in the wins file: a custom mission's, started from the menus' screen
/// (`custom_win_key`) or by the launcher (`attempt`, the word it gives each start), whose words name the mission alone:
/// its type is then the one whose files have the ending of the mission's definition (`file`, the mission's difficulty
/// file or its definition). None for every other game: the launcher's campaign missions start in the menus, a training
/// course's file is of no custom type, and a replay or a server's game names no mission of its own
pub fn win_key(args: &Args, attempt: Option<&str>, file: Option<&Path>, types: &[rogue_reborn::exe_tables::MissionType]) -> Option<String> {
    // The launcher's PLAN goes through the menus' planning, but is the launcher's start
    let planned = args.from_shell.as_deref().is_some_and(|s| s.starts_with(rogue_reborn::shell::LAUNCHER_PLAN));
    if args.from_shell.is_some() && !planned {
        return custom_win_key(args.from_shell.as_deref(), args.mission.as_deref(), types);
    }
    if attempt.is_none() || args.shell_return.is_some() || args.play.is_some() || args.connect.is_some() || args.host {
        return None;
    }
    let mission = args.mission.as_deref().filter(|m| !m.is_empty())?;
    Some(rogue_reborn::shell::rewards::key(mission, &type_of(file?, types)?.ext))
}

/// The custom mission type a mission's file (its difficulty file or its definition) is of
pub fn type_of<'a>(file: &Path, types: &'a [rogue_reborn::exe_tables::MissionType]) -> Option<&'a rogue_reborn::exe_tables::MissionType> {
    let definition = rogue_reborn::mission::definition(file)?;
    let ext = definition.extension()?;
    types.iter().find(|t| ext.eq_ignore_ascii_case(t.ext.as_str()))
}

/// Whether the state a game was started with is a campaign mission's (`Some(true)`) or a practice of one
/// (`Some(false)`): `campaign:at:PACK:FOLDER:MISSION` or without the mission
pub fn campaign_start(from_shell: Option<&str>) -> Option<bool> {
    let parts: Vec<&str> = from_shell?.split(':').collect();
    match parts[..] {
        ["campaign", "at", _, _, _] => Some(true),
        ["campaign", "at", _, _] => Some(false),
        _ => None,
    }
}

/// A custom mission won: one more win at its difficulty in the wins file, whose medals the
/// custom mission's level list shows. Whether the win was written.
fn record_custom_win(args: &Args) -> bool {
    let file = args.mission.as_deref().and_then(|n| rogue_reborn::mission::named(n, args.difficulty));
    let attempt = rogue_reborn::results_file::attempt_from_env();
    let Some(key) = win_key(args, attempt.as_deref(), file.as_deref(), &rogue_reborn::shell::content::mission_types()) else { return false };
    let Some(path) = rogue_reborn::shell::rewards::path() else { return false };
    match rogue_reborn::shell::rewards::record_win(&path, &key, args.difficulty) {
        Ok(()) => {
            println!("results: {key} won at {:?}", args.difficulty);
            true
        }
        Err(e) => {
            eprintln!("could not write {}: {e}", path.display());
            false
        }
    }
}

/// The results, filled from the game: the debriefing's (after the mission) or STATUS DISPLAY's.
/// At the mission's end they also go to the results file for the launcher (`recorded`: this
/// mission's win was just added to the wins file).
#[allow(clippy::too_many_arguments)]
fn open_results(quick: &mut QuickMenu, outcome: Outcome, in_game: bool, overlay: &mut Overlay, c: &mut Controls, world: &World, args: &Args, recorded: bool) {
    let level = c.session.map_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    // The mission's name, location and date are its briefing's, read when the results open
    let mut d = results_of(world, outcome, in_game, "", "");
    d.seed = c.session.seed;
    let made = d.clone();
    quick.campaign_last = end_movie_may_play(args, in_game, c.testrun.on())
        && args.from_shell.as_deref().is_some_and(|f| quick.ends_campaign(f));
    // The original's own results file, for a solo game, whoever started it (none in a test run's scene)
    let logs = (c.session.net.is_none() && !c.testrun.on()).then(rogue_reborn::testrun::data_dir).flatten();
    quick.results_to(logs, args.difficulty);
    let opened = quick.open_results(d, &level, crate::shell_run::cvars_of(c.console, c.toggles));
    // Before anything can leave the game (RETRY, CONTINUE, MAIN MENU hand the process on): the file,
    // from the results as the window shows them. A test run's scenes write none.
    if !in_game && !c.testrun.on() {
        let shown = quick.shown_results().filter(|_| opened).cloned().unwrap_or(made);
        write_results(quick, &shown, c, world, args, &level, recorded);
    }
    if opened && !c.toggles.menu_open {
        c.toggles.menu_open = true;
        hand_off(overlay, c);
    }
}

/// rr's own CONTINUE saved the next mission: the results file written for the mission says so. When it cannot, its
/// pointer goes, so the launcher shows no results it could save from a second time
fn mark_continued(c: &Controls) {
    use rogue_reborn::results_file as rf;
    let (Some(dir), Some(data)) = (c.testrun.session_dir.clone(), rogue_reborn::testrun::data_dir()) else { return };
    let attempt = rf::attempt_from_env();
    if let Err(e) = rf::mark_continued(&dir, &data, attempt.as_deref()) {
        eprintln!("could not mark the results in {} continued: {e}", dir.display());
        rf::forget(&data, attempt.as_deref());
    }
}

/// Writes the mission's results file into the run's session folder, and the pointer to it into
/// rr's data folder
fn write_results(quick: &QuickMenu, d: &Debrief, c: &Controls, world: &World, args: &Args, level: &str, recorded: bool) {
    let (Some(dir), Some(data)) = (c.testrun.session_dir.clone(), rogue_reborn::testrun::data_dir()) else { return };
    let r = results_record(quick, d, c, world, args, level, recorded);
    // Under the launcher's start's attempt, when it gave one
    match rogue_reborn::results_file::write_for(&dir, &data, &r, rogue_reborn::results_file::attempt_from_env().as_deref()) {
        Ok(()) => println!("results: written to {}", dir.join(rogue_reborn::results_file::FILE).display()),
        Err(e) => eprintln!("could not write the results file in {}: {e}", dir.display()),
    }
}

/// The results file's record of the mission: the results `d` as shown, with what the launcher
/// needs besides (the files played, the goals by id, the medal count, each man's slot and tally)
pub fn results_record(quick: &QuickMenu, d: &Debrief, c: &Controls, world: &World, args: &Args, level: &str, recorded: bool) -> rogue_reborn::results_file::Results {
    use rogue_reborn::results_file as rf;
    let sim = world.sim;
    let status = sim.mission_status();
    let mission_file = args.mission.as_deref().and_then(|n| rogue_reborn::mission::named(n, args.difficulty))
        .or_else(|| rogue_reborn::mission::find(&c.session.map_path, args.difficulty));
    let types = rogue_reborn::shell::content::mission_types();
    // The type whose mission files have the ending of the played mission's definition, else the custom mission screen's type
    let kind = mission_file.as_deref().and_then(|p| type_of(p, &types))
        .or_else(|| {
            let mut parts = args.from_shell.as_deref()?.split(':');
            (parts.next()? == "custom_mission").then_some(())?;
            types.get(parts.next()?.parse::<usize>().ok()?)
        })
        .map(|t| t.key.clone());
    let difficulty = format!("{:?}", args.difficulty).to_ascii_lowercase();
    let medal = win_key(args, rf::attempt_from_env().as_deref(), mission_file.as_deref(), &types).and_then(|key| {
        let at = [rogue_reborn::mission::Difficulty::Easy, rogue_reborn::mission::Difficulty::Medium, rogue_reborn::mission::Difficulty::Hard].iter().position(|x| *x == args.difficulty)?;
        let after = rogue_reborn::shell::rewards::Rewards::load(&rogue_reborn::shell::rewards::path()?).wins(&key)[at];
        Some(rf::Medal { difficulty: difficulty.clone(), wins_before: after - u32::from(recorded && after > 0), wins_after: after })
    });
    // The campaign the mission is of: `campaign:at:PACK:FOLDER:MISSION`, or without the mission for a practice
    let campaign = args.from_shell.as_deref().and_then(|f| {
        let parts: Vec<&str> = f.split(':').collect();
        let (pack, folder, mission) = match parts[..] {
            ["campaign", "at", pack, folder, mission] => (pack, folder, Some(mission)),
            ["campaign", "at", pack, folder] => (pack, folder, None),
            _ => return None,
        };
        // The next mission; a list that could not be read is no campaign's end
        let next = mission.filter(|_| d.outcome == Outcome::Success).map(|m| quick.campaign_next_checked(pack, m));
        let (next_mission, last) = match next {
            Some(Some(Some(m))) => (Some(m), false),
            Some(Some(None)) => (None, true),
            _ => (None, false),
        };
        Some(rf::Campaign { pack: pack.to_string(), folder: folder.to_string(), next_mission, last, mission: mission.map(str::to_string), continued: false })
    });
    let goals = results_goals(&sim.listed_goals(), d.in_game);
    let watching = world.squad.is_some_and(|q| q.observing());
    let slots = result_slots(world);
    let mut men: Vec<rf::Man> = Vec::new();
    for (&(slot, _), o) in slots.iter().zip(&d.team) {
        let place = men.iter().filter(|m| m.team == o.team).count() as u32 + 1;
        men.push(rf::Man {
            actor: o.actor.clone(),
            name: o.name.clone(),
            team: o.team,
            place,
            health: o.health,
            fatigued: o.fatigued,
            face: o.face.clone(),
            ..rf::Man::of_sim(sim, slot, world.me, watching, &quick.played)
        });
    }
    // The extra stats go row for row with the men, with the setting `results_stats` (par+: results_stats)
    let rows: Vec<usize> = men.iter().map(|m| m.slot).collect();
    let extra = (c.toggles.results_stats || args.results_stats).then(|| rf::Extra::of_sim(sim, &rows, &goals));
    rf::Results {
        mission: mission_file.as_deref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).or_else(|| quick.mission.clone()).unwrap_or_default(),
        level: level.to_string(),
        kind,
        difficulty,
        plan: args.plan.as_ref().map(|p| p.display().to_string()),
        // A plan given on rr's own command line, not one the shell's planning wrote
        squad_plan: args.plan.as_ref().filter(|_| args.from_shell.is_none()).map(|p| p.display().to_string()),
        outcome: match d.outcome {
            Outcome::Success => rf::Outcome::Complete,
            Outcome::Failure => rf::Outcome::Failed,
            Outcome::Aborted => rf::Outcome::Aborted,
        },
        failure: status.as_ref().and_then(|s| s.failure.clone()),
        seconds: status.as_ref().map_or(sim.time.max(0.0) as u32, |s| s.secs),
        terrorists: status.as_ref().map_or_else(Default::default, |s| rf::Terrorists { total: s.terrorists_total as u32, down: (s.terrorists_total - s.terrorists_left) as u32, surrendered: sim.terrorists_surrendered() as u32 }),
        hostages: status.as_ref().map_or_else(Default::default, |s| rf::Hostages { total: s.hostages_total, out: s.hostages_out, dead: s.hostages_dead }),
        goals,
        medal,
        men,
        recording: args.record.as_ref().filter(|_| c.session.recorder.is_some()).map(|p| p.display().to_string()),
        watch: args.observe,
        campaign,
        // The extra stats and the timeline, with the setting `results_stats` (par+: results_stats)
        extra,
    }
}

/// How a replay ends, as a game does: at the mission's end won or lost as it stands; when the file runs out first,
/// aborted (the record's aborted mark is set when the mission stands at no end). None while it plays on
pub fn replay_debrief(status: Option<rogue_reborn::objectives::Outcome>, ran_out: bool) -> Option<Outcome> {
    match status {
        Some(rogue_reborn::objectives::Outcome::Complete) => Some(Outcome::Success),
        Some(rogue_reborn::objectives::Outcome::Failed(_)) => Some(Outcome::Failure),
        _ if ran_out => Some(Outcome::Aborted),
        _ => None,
    }
}

/// Whether the mission's `end` ends the game: with UNLIMITED PRACTICE it goes on, won or lost,
/// while any of the team stands, and with none left it is lost
pub fn practice_end(end: Option<Outcome>, practice: bool, standing: u32) -> Option<Outcome> {
    if !practice {
        return end;
    }
    end.filter(|_| standing == 0).map(|_| Outcome::Failure)
}

/// How a replay ends: only once its file is played to the end, so every checksum it holds is checked; won or lost as
/// the mission then stands, else aborted. None while it plays on, whatever the mission's end on the way
pub fn replay_end(status: Option<rogue_reborn::objectives::Outcome>, ran_out: bool) -> Option<Outcome> {
    ran_out.then(|| replay_debrief(status, true)).flatten()
}

/// Whether rr's own CONTINUE saved the next mission: it goes on to that mission's planning (the credits save nothing)
pub fn continue_saved(next_state: Option<&str>) -> bool {
    next_state.is_some_and(|s| s.split(':').nth(1) == Some("plan"))
}

/// A listed goal: its string id, whether it is primary, how it stands, its failure's words
type Listed = (String, bool, rogue_reborn::objectives::State, Option<String>);

/// The goals rr's own results list: the listed ones, as the launcher's results file has them
pub fn debrief_objectives(listed: &[Listed], in_game: bool, text: &dyn Fn(&str) -> String) -> Vec<Objective> {
    listed.iter().map(|(id, primary, st, failure)| {
        let failed = matches!(st, rogue_reborn::objectives::State::Failed);
        Objective { failed, reason: failure.as_deref().filter(|_| failed).map(text), additional: !primary, ..Objective::new(text(id), objective_state(st, in_game)) }
    }).collect()
}

/// The goals the results file lists: the listed ones, a failed one with its failure's words as its reason
pub fn results_goals(listed: &[Listed], in_game: bool) -> Vec<rogue_reborn::results_file::Goal> {
    use rogue_reborn::results_file as rf;
    listed.iter().map(|(key, primary, state, failure)| rf::Goal {
        key: key.clone(),
        kind: if *primary { rf::GoalKind::Primary } else { rf::GoalKind::Additional },
        reason: failure.clone().filter(|_| *state == rogue_reborn::objectives::State::Failed),
        by_end: *state != rogue_reborn::objectives::State::Failed && objective_state(state, in_game) == Some(false),
        state: match objective_state(state, in_game) {
            Some(true) => rf::GoalState::Met,
            Some(false) => rf::GoalState::Failed,
            None => rf::GoalState::Open,
        },
    }).collect()
}

/// The briefing's name, location and date on the results, or blank fields without a briefing
pub fn apply_briefing(d: &mut Debrief, briefing: Option<(String, String, String)>) {
    (d.mission, d.location, d.date) = briefing.unwrap_or_default();
}

/// The time the mission took as the results show it: hours, minutes and seconds, the hours
/// unpadded ("0:02:19")
pub fn elapsed_text(secs: u32) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// How an objective reads in the results: met, failed, or not known yet. Once the mission is over
/// (won, lost or aborted alike), one not met reads as failed, as the original's results do
pub fn objective_state(state: &rogue_reborn::objectives::State, in_game: bool) -> Option<bool> {
    match state {
        rogue_reborn::objectives::State::Met => Some(true),
        rogue_reborn::objectives::State::Failed => Some(false),
        _ if !in_game => Some(false),
        _ => None,
    }
}

/// The men the results list, by slot, each with his team's plan number: the player's own team
/// first, then the others, every man in the game whoever drives him
pub fn result_slots(world: &World) -> Vec<(usize, u32)> {
    // Watching, the man watched is a member of his own team, and the player's squad stands in with
    // no team's number: his team is the one he is a member of
    let own = world.squad.and_then(|q| q.teams().find(|t| t.members().iter().any(|m| m.slot == world.me)));
    let mut slots: Vec<(usize, u32)> = vec![(world.me, own.or(world.squad).map_or(0, |q| q.team.number))];
    if let Some(q) = world.squad {
        for t in own.into_iter().chain(q.teams()) {
            for m in t.members() {
                if !slots.iter().any(|(s, _)| *s == m.slot) {
                    slots.push((m.slot, t.team.number));
                }
            }
        }
    }
    slots.retain(|(s, _)| world.sim.players.get(*s).is_some_and(|p| p.active));
    slots
}

/// What the results show of the mission now
pub fn results_of(world: &World, outcome: Outcome, in_game: bool, mission: &str, location: &str) -> Debrief {
    let sim = world.sim;
    let status = sim.mission_status();
    let text = |id: &str| rogue_reborn::levels::game_text(id).unwrap_or_else(|| id.to_string());
    // The listed goals, as the results file lists them
    let objectives = debrief_objectives(&sim.listed_goals(), in_game, &text);
    let secs = status.as_ref().map_or(sim.time.max(0.0) as u32, |s| s.secs);
    let team = result_slots(world).into_iter().map(|(slot, number)| {
        let p = &sim.players[slot];
        let st = sim.stats_of(slot);
        let (wounds, leg_wounds) = sim.wound_tally_of(slot);
        let mut health = Health::of(p.respawn_at.is_some(), p.incapacitated, p.hp);
        // An exposed man is dead once the mission ends; his wounds are counted after that
        if !in_game && p.contaminated {
            health = match wounds {
                w if w >= rogue_reborn::gfcm::MOST_WOUNDS => Health::Dead,
                w if w >= sim.player_wound_limit(slot) => Health::Incapacitated,
                _ => Health::Dead,
            };
        }
        Operative {
            name: world.squad.map_or_else(|| sim.name_of(sim.occupant(slot)), |q| q.name_of(slot)),
            health,
            team: number,
            kills: st.kills,
            wounds,
            leg_wounds,
            hit_percent: st.hit_percent(),
            hit_ratio: rogue_reborn::results_file::hit_ratio(st.hits, st.fired),
            fired: st.fired,
            taken: st.taken,
            ..Operative::default()
        }
    }).collect();
    Debrief {
        outcome,
        picture: None,
        objectives,
        mission: mission.to_string(),
        location: location.to_string(),
        // From the mission's briefing, when the results open
        date: String::new(),
        elapsed: elapsed_text(secs),
        team,
        in_game,
        shown: false,
        seed: 0,
    }
}

/// What a test run reads of the quick menu this frame: what it shows, what it has shown, and the
/// longest the game has stood still under it (`still`: the game time last seen, and the seconds
/// it has not moved). `dt` is the frame's time as the game would have taken it; while the game is
/// paused it goes to the scene's clock instead (`held`), so a scene's waits go on.
pub fn note(quick: &QuickMenu, testrun: &mut crate::testrun_client::TestRunClient, still: &mut (f32, f32), paused: bool, game_time: f32, dt: f32) {
    let menu: &mut MenuFacts = &mut testrun.menu;
    let showing = quick.showing();
    if showing != "none" && !menu.shown.contains(&showing) {
        menu.shown.push(showing.clone());
    }
    menu.now = showing;
    still.1 = if paused && game_time == still.0 { still.1 + dt } else { 0.0 };
    still.0 = game_time;
    menu.paused = menu.paused.max(still.1);
    if paused {
        testrun.held += dt;
    }
}

#[derive(Default)]
pub struct QuickMenu {
    /// The window's size in its own units and its framebuffer's in pixels, asked for once a frame (`in_game`): each question
    /// is a trip to the display server and back
    pub sizes: [[i32; 2]; 2],
    shell: Option<Shell>,
    tried: bool,
    gl: Option<ShellGl>,
    /// Drawn as large as the shell is (`menu_scale 1`) rather than one pixel a unit as the original
    pub scaled: bool,
    /// The game time the mission ended at, and whether the debriefing has come
    pub ended_at: Option<f32>,
    pub debriefed: bool,
    /// A hidden run: the original's settings are read only when RR_WINE_PREFIX names them
    pub hidden: bool,
    /// The original's video mode, which sizes its windows over a game
    pub mode: [u32; 2],
    /// The mission file played (its name without the extension), for its briefing
    pub mission: Option<String>,
    /// The mission has begun: the start prompt has had its one chance to show
    pub begun: bool,
    /// God mode has been on in this mission: a win then counts for no medal
    pub cheated: bool,
    /// In a test run, whether the scene was under way the frame before
    under_way: bool,
    /// The RESOLUTION set in our options, when one is: the mode before the original's settings'
    pub chosen_mode: Option<[u32; 2]>,
    /// The game came from a campaign mission's planning (`Some(true)`) or a practice of one (`Some(false)`)
    pub from_campaign: Option<bool>,
    /// The state of the menus the mission was started from
    from_shell: Option<String>,
    /// The mission was entered as a training course
    pub course: bool,
    /// Where CONTINUE sends the shell after a won campaign mission: the next mission's planning, or the credits
    pub next_state: Option<String>,
    /// This mission is the campaign's last: its won results have the end movie before them
    pub campaign_last: bool,
    /// The mission has ended: the game leaves for the launcher once no movie is up
    leave_due: bool,
    movies: MoviePlayer,
    /// The slots of the men the player has driven in this mission, for the results file (`was_player`)
    pub played: Vec<usize>,
}

/// The original's own video mode until its settings say another (its first-run default)
pub const DEFAULT_MODE: [u32; 2] = rogue_reborn::strip::layout::FIRST_MODE;

/// The shell's screens' mode, whatever the game's
pub const SHELL_MODE: [u32; 2] = [640, 480];

/// The video mode a unit of the original's windows over a game comes from: the RESOLUTION the
/// player set in our options (`chosen`), else the one the original's settings keep (its VIDEO
/// RESOLUTION, as "1280x720"), else the original's first-run one
pub fn video_mode(chosen: Option<[u32; 2]>, registry: &HashMap<String, rogue_reborn::winreg::RegValue>) -> [u32; 2] {
    chosen.or_else(|| registry.get("VideoResolution").and_then(|v| v.as_str()).and_then(|t| {
        let (w, h) = t.trim().split_once(['x', 'X'])?;
        Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
    })).filter(|[w, h]: &[u32; 2]| *w > 0 && *h > 0).unwrap_or(DEFAULT_MODE)
}

impl QuickMenu {
    /// A scene started over in the same game (a test run's next card): the mission has not ended,
    /// and the results or menu left up from the last scene close
    pub fn restage(&mut self) {
        (self.ended_at, self.debriefed, self.cheated) = (None, false, false);
        self.played.clear();
        if let Some(s) = self.shell.as_mut() {
            s.close_for_new_scene();
        }
    }

    /// The menu goes, unanswered
    fn close(&mut self) {
        if let Some(s) = self.shell.as_mut() {
            s.close_for_new_scene();
        }
    }

    /// The menu, its prompt or the options window it opened is up
    pub fn is_open(&self) -> bool {
        self.shell.as_ref().is_some_and(Shell::quick_menu_open)
    }

    /// The results: the debriefing's (over the level's picture, won or failed) or STATUS DISPLAY's;
    /// false without them in the menus
    pub fn open_results(&mut self, mut d: Debrief, _level: &str, cvars: HashMap<String, Cvar>) -> bool {
        self.load();
        let Some(s) = self.shell.as_mut() else { return false };
        s.set_cvars(cvars);
        // The mission's name, location and date: its own briefing's, blank without one
        let stem = self.mission.clone().unwrap_or_default();
        apply_briefing(&mut d, Some(stem.as_str()).filter(|n| !n.is_empty()).and_then(|n| s.briefing(n, self.course)));
        if !d.in_game {
            // The mission file's splash list: line 3 for a win (loaded only then), none for a loss
            let won = d.outcome == Outcome::Success;
            let list = rogue_reborn::splash::for_debrief(&s.assets.dp, &stem);
            d.picture = list.debrief_picture(won, &rogue_reborn::splash::defaults_of(&s.assets.dp)).filter(|n| s.assets.bitmap_path(n).is_some());
        }
        s.results_campaign = self.from_campaign;
        s.results_tired = self.from_shell.as_deref().map_or_else(Vec::new, |f| s.came_tired(f));
        s.results_wounded = self.from_shell.as_deref().map_or_else(Vec::new, |f| s.came_wounded(f));
        s.campaign_ends = std::mem::take(&mut self.campaign_last);
        s.results_plan_course = self.course && s.plan_course(&stem);
        let opened = s.open_debrief(d);
        if !opened {
            eprintln!("data/menus.toml has no results window: make it again with rr --make-menus");
        }
        opened
    }

    /// Where the next results file of a single mission goes (none for no file), and the mission's difficulty
    pub fn results_to(&mut self, dir: Option<PathBuf>, difficulty: rogue_reborn::mission::Difficulty) {
        self.load();
        if let Some(s) = self.shell.as_mut() {
            s.results_log = dir;
            s.results_difficulty = difficulty as usize;
        }
    }

    /// The results file now, if the window has not written it
    pub fn log_results(&mut self) {
        if let Some(s) = self.shell.as_mut() {
            s.log_results();
        }
    }

    /// The results the window shows, as it filled them in (each man's files and fatigue)
    pub fn shown_results(&self) -> Option<&Debrief> {
        self.shell.as_ref().and_then(|s| s.debrief.as_ref())
    }

    /// The mission after `mission` in `pack`'s campaign, as CONTINUE finds it, telling the campaign's last mission (Some(None)) from a list that could not be read (None)
    pub fn campaign_next_checked(&self, pack: &str, mission: &str) -> Option<Option<String>> {
        self.shell.as_ref()?.campaign_next(pack, mission).ok()
    }

    /// CONTINUE after a won campaign mission: the state the shell goes back to (see `Shell::campaign_continue`)
    pub fn campaign_continue(&self, from_shell: &str) -> Option<String> {
        let Some(shell) = self.shell.as_ref() else {
            println!("campaign continue: the menus did not load, nothing saved");
            return None;
        };
        match shell.campaign_continue_why(from_shell) {
            Ok(state) => Some(state),
            Err(why) => {
                // A campaign mission's state that saves nothing says why; any other state has nothing to say
                if from_shell.starts_with("campaign:") {
                    println!("campaign continue: nothing saved: {why}");
                    eprintln!("campaign continue: nothing saved: {why}");
                }
                None
            }
        }
    }

    /// The debrief's music: lost, won with nobody incapacitated or dead (every member's state under 2 or over 3),
    /// or won otherwise
    pub fn debrief_end(&self) -> Option<rogue_reborn::music::End> {
        use rogue_reborn::music::End;
        let d = self.shell.as_ref().and_then(|s| s.debrief.as_ref()).filter(|d| !d.in_game)?;
        Some(match d.outcome {
            Outcome::Success if d.team.iter().all(|m| matches!(m.health, Health::Whole | Health::Wounded)) => End::WonClean,
            Outcome::Success => End::Won,
            _ => End::Lost,
        })
    }

    /// How the mission ended, once its debriefing shows
    pub fn debrief_outcome(&self) -> Option<Outcome> {
        self.shell.as_ref().and_then(|s| s.debrief.as_ref()).filter(|d| !d.in_game).map(|d| d.outcome)
    }

    fn load(&mut self) {
        if self.shell.is_none() && !self.tried {
            self.tried = true;
            match Shell::open(&rogue_reborn::gamedata::root_or_here()) {
                Ok(mut s) => {
                    // Its own arrow for the pointer, and its haze under the HUD
                    s.cursor = true;
                    s.backdrop_apart = true;
                    // The original's own settings: its video mode sizes these windows. A hidden run
                    // reads them only when RR_WINE_PREFIX names a prefix, as the shell's does
                    if !self.hidden || std::env::var_os("RR_WINE_PREFIX").is_some() {
                        if let Some(prefix) = rogue_reborn::winreg::prefix_for(Path::new(".")) {
                            s.registry = rogue_reborn::winreg::game_settings(Path::new("."), &prefix);
                        }
                    }
                    self.mode = video_mode(self.chosen_mode, &s.registry);
                    self.shell = Some(s);
                }
                Err(e) => eprintln!("no quick menu: {e}"),
            }
        }
    }

    /// Opens it with the game's settings for its options window; false without the menus (no
    /// data/menus.toml, or one made before the extractor read the quick menu)
    pub fn open(&mut self, cvars: HashMap<String, Cvar>, stock: HashMap<String, String>) -> bool {
        self.load();
        let Some(s) = self.shell.as_mut() else { return false };
        s.set_cvars(cvars);
        s.stock = stock;
        s.in_mission = true;
        let opened = s.open_quick_menu();
        if !opened {
            eprintln!("data/menus.toml has no quick menu: make it again with rr --make-menus");
        }
        opened
    }

    /// The original's start prompt over the mission; false without the menus or their prompt window
    pub fn open_start_prompt(&mut self) -> bool {
        self.load();
        self.shell.as_mut().is_some_and(Shell::open_start_prompt)
    }

    /// In a test run each scene is a mission starting: true the frame its steps begin to run the game
    pub fn scene_starts(&mut self, under_way: bool) -> bool {
        !std::mem::replace(&mut self.under_way, under_way) && under_way
    }

    /// A key, a pad button or a mouse button, as the shell takes them
    pub fn input(&mut self, input: Input, down: bool) {
        if let Some(s) = self.shell.as_mut() {
            crate::shell_run::route(s, input, down);
        }
    }

    /// The pad's pointer over it
    pub fn pointer(&mut self, ev: rogue_reborn::pad::pointer::Ev) {
        if let Some(s) = self.shell.as_mut().filter(|s| s.quick_menu_open()) {
            crate::shell_run::pointer_event(s, ev);
        }
    }

    /// What the pad's pointer goes over, while it is open
    pub fn pointer_menu(&self) -> Option<rogue_reborn::shell::pointer::PointerMenu> {
        self.shell.as_ref().filter(|s| s.quick_menu_open()).and_then(Shell::pointer_menu)
    }

    /// The frame: what of the grid the display shows, the pointer (in the window's units) if it
    /// moved, the time; what the menu asks of the game
    pub fn frame(&mut self, window: [i32; 2], framebuffer: [i32; 2], pointer: Option<(f64, f64)>, dt: f32) -> Vec<Effect> {
        let fit = self.fit(framebuffer);
        let mode = self.mode_now();
        let Some(s) = self.shell.as_mut() else { return Vec::new() };
        s.framebuffer = framebuffer;
        s.strip_mode = mode;
        s.view = [-fit.offset[0] / fit.scale, -fit.offset[1] / fit.scale, framebuffer[0] as f32 / fit.scale, framebuffer[1] as f32 / fit.scale];
        if let Some((x, y)) = pointer.filter(|_| s.quick_menu_open()) {
            s.pointer_moved(fit.grid_point([x, y], window, framebuffer));
        }
        s.tick(dt);
        s.take_effects()
    }

    /// The video mode a unit of the original's windows over a game comes from (see `video_mode`)
    pub fn video_mode(&mut self) -> [u32; 2] {
        self.load();
        self.mode_now()
    }

    /// The same without reading the menus: without them the player's RESOLUTION still counts
    fn mode_now(&self) -> [u32; 2] {
        match self.mode {
            [_, 0] => video_mode(self.chosen_mode, &HashMap::new()),
            mode => mode,
        }
    }

    /// Where its grid goes: in the middle of the display, as large as the original's window comes
    /// out on it in the original's video mode; or as large as the shell draws (a setting)
    fn fit(&self, framebuffer: [i32; 2]) -> Fit {
        // The debriefing is a screen of the shell's: the shell's own 640x480 mode on the whole display
        if self.scaled {
            Fit::of(framebuffer)
        } else if self.debrief_outcome().is_some() {
            Fit::for_mode(framebuffer, SHELL_MODE)
        } else {
            Fit::for_mode(framebuffer, self.mode_now())
        }
    }

    /// Reads the menus (and with them the video mode) if that has not been tried, so the first
    /// frame's view is the one every frame has
    pub fn load_menus(&mut self) {
        self.load();
    }

    /// The panel along the bottom of a mission, at the unit of the original's video mode: its fit,
    /// and so the pixels a unit is and the panel's height are
    pub fn panel_fit(&self, framebuffer: [i32; 2]) -> Fit {
        Fit::panel(framebuffer, self.mode_now())
    }

    /// Whether the mission `from_shell` started is the last of its campaign
    pub fn ends_campaign(&mut self, from_shell: &str) -> bool {
        self.load();
        let parts: Vec<&str> = from_shell.split(':').collect();
        match parts[..] {
            ["campaign", "at", pack, _, mission] => self.campaign_next_checked(pack, mission) == Some(None),
            _ => false,
        }
    }

    /// Whether a movie is up or waits to be shown
    fn movie_due(&self) -> bool {
        self.shell.as_ref().is_some_and(|s| s.movie().is_some())
    }

    /// The end movie's frame: moved on and heard, when the results ask for it
    pub fn play_movie(&mut self, sound: Option<&mut rogue_reborn::sound::Sound>) {
        if let Some(s) = self.shell.as_mut() {
            self.movies.update(s, sound, None);
        }
    }

    /// Over the view and the HUD, while it is open: its haze
    pub fn draw_backdrop(&mut self, framebuffer: [i32; 2]) {
        let fit = self.fit(framebuffer);
        let Some(s) = self.shell.as_ref().filter(|s| s.quick_menu_open()) else { return };
        let gl = self.gl.get_or_insert_with(|| ShellGl::new(s));
        gl.draw_over(s, &s.draw_backdrop(), framebuffer, fit);
    }

    /// The pad in use, whose names the options' notes give its buttons
    pub fn set_pad(&mut self, labels: Option<rogue_reborn::testrun_keys::PadLabels>) {
        if let Some(s) = self.shell.as_mut() {
            s.pad_labels = labels;
        }
    }

    /// Whether the options show the game's frame in their box
    pub fn preview_wanted(&self) -> bool {
        self.shell.as_ref().is_some_and(|s| s.quick_menu_open() && s.preview_wanted())
    }

    /// Copies the frame drawn so far, HUD and all, for that box
    pub fn copy_game(&mut self, framebuffer: [i32; 2]) {
        if let Some(s) = self.shell.as_ref() {
            self.gl.get_or_insert_with(|| ShellGl::new(s)).copy_game(framebuffer);
        }
    }

    /// Over the game's frame, while it is open
    pub fn draw(&mut self, framebuffer: [i32; 2]) {
        let fit = self.fit(framebuffer);
        let Some(s) = self.shell.as_ref().filter(|s| s.quick_menu_open()) else { return };
        let gl = self.gl.get_or_insert_with(|| ShellGl::new(s));
        match s.movie() {
            Some(_) => gl.draw_movie(s, self.movies.shown(), framebuffer),
            None => gl.draw_over(s, &s.draw(), framebuffer, fit),
        }
    }

    /// What it shows, for a test run's lines: `quick_menu`, `prompt`, `options`, or `none`
    pub fn showing(&self) -> String {
        match self.shell.as_ref().filter(|s| s.quick_menu_open()) {
            Some(s) => s.active().to_string(),
            None => "none".to_string(),
        }
    }

    /// An interface sound, from the data path (a mod's over data/'s)
    pub fn sound_path(&self, name: &str) -> Option<PathBuf> {
        self.shell.as_ref()?.assets.dp.find(&format!("sound/{name}"))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_game_the_launcher_waits_for_ends_in_the_launchers_results_not_the_games() {
        assert!(launcher_takes_results(true, Some("a1"), false));
        // Started by the launcher, but back to rr's menus: rr's debriefing window
        assert!(!launcher_takes_results(false, Some("a1"), false));
        // rr started alone, and a test run's scenes: rr's debriefing window
        assert!(!launcher_takes_results(true, None, false));
        assert!(!launcher_takes_results(true, Some("a1"), true));
    }
    use super::*;
    use rogue_reborn::winreg::RegValue;

    // The won campaign's end movie: also with the launcher waiting for the game, not in a game, a test run's scene
    // or a picture or dump run
    #[test]
    fn the_end_movie_is_due_whoever_started_the_game() {
        let args = |words: &[&str]| crate::args::parse(words.iter().map(|w| w.to_string()));
        assert!(end_movie_may_play(&args(&[]), false, false));
        assert!(end_movie_may_play(&args(&["--exit-after"]), false, false));
        assert!(!end_movie_may_play(&args(&[]), true, false));
        assert!(!end_movie_may_play(&args(&[]), false, true));
        assert!(!end_movie_may_play(&args(&["--screenshot", "s.png"]), false, false));
        assert!(!end_movie_may_play(&args(&["--dump"]), false, false));
    }

    // A mission won from the custom mission screen goes by its file's name in capitals, its
    // extension the type's; one started any other way wins no medal
    #[test]
    fn a_custom_missions_win_goes_by_its_files_name() {
        let exe = rogue_reborn::exe_tables::ExeTables::none_for(true);
        let types = exe.mission_types();
        assert_eq!(custom_win_key(Some("custom_mission:2:1:0:20"), Some("cl01_tht"), types).as_deref(), Some("CL01_THT.THT"));
        assert_eq!(custom_win_key(Some("custom_mission:0:3:2:8"), Some("BT02_asl"), types).as_deref(), Some("BT02_ASL.ASL"));
        assert_eq!(custom_win_key(Some("training:0:1"), Some("m00_fm_shooting_range_1"), types), None);
        assert_eq!(custom_win_key(None, Some("cl01_tht"), types), None);
        assert_eq!(custom_win_key(Some("custom_mission:9:0:0:0"), Some("cl01_tht"), types), None);
        assert_eq!(custom_win_key(Some("custom_mission:2:1:0:20"), None, types), None);
    }

    // A custom mission started by the launcher's own words counts by its file's type, as one started from the custom
    // mission screen does; what else the launcher or a player starts wins no medal
    #[test]
    fn a_custom_mission_won_from_the_launcher_goes_by_its_files_name() {
        use rogue_reborn::launcher::run::{command_line, LaunchSpec};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("mission");
        std::fs::create_dir_all(&folder).unwrap();
        for f in ["CL01_THT.tht", "CL01_THTMed.mdf", "BT08_THT.tht", "BT08_THT.mdf", "cl01.mis", "cl01Med.mdf", "m00_range.mis"] {
            std::fs::write(folder.join(f), "x").unwrap();
        }
        let exe = rogue_reborn::exe_tables::ExeTables::none_for(true);
        let words = |spec: &LaunchSpec| command_line(spec).into_iter().map(|w| w.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let key = |words: Vec<String>, attempt: Option<&str>, file: Option<&str>| {
            let file = file.map(|f| folder.join(f));
            win_key(&crate::args::parse(words.into_iter()), attempt, file.as_deref(), exe.mission_types())
        };
        let custom = |m: &str| LaunchSpec { mission: m.into(), plan: Some("squad.pln".into()), exit_after: true, ..Default::default() };
        assert_eq!(key(words(&custom("cl01_tht")), Some("a-1"), Some("CL01_THTMed.mdf")).as_deref(), Some("CL01_THT.THT"));
        assert_eq!(key(words(&custom("BT08_THT")), Some("a-1"), Some("BT08_THT.mdf")).as_deref(), Some("BT08_THT.THT"), "a file that names no difficulty");
        let stays = LaunchSpec { exit_after: false, ..custom("cl01_tht") };
        assert_eq!(key(words(&stays), Some("a-1"), Some("CL01_THTMed.mdf")).as_deref(), Some("CL01_THT.THT"), "whether or not the launcher shows again");
        // Not the launcher's start, or no custom mission
        assert_eq!(key(words(&custom("cl01_tht")), None, Some("CL01_THTMed.mdf")), None, "a start by hand");
        assert_eq!(key(words(&custom("cl01")), Some("a-1"), Some("cl01Med.mdf")), None, "a campaign mission's file");
        assert_eq!(key(words(&custom("m00_range")), Some("a-1"), Some("m00_range.mis")), None, "a training course");
        assert_eq!(key(words(&custom("gone")), Some("a-1"), None), None, "a mission with no file");
        for spec in [
            LaunchSpec { play: Some("a.rrd".into()), ..custom("cl01_tht") },
            LaunchSpec { host: true, level: Some("Arena/arena".into()), ..custom("cl01_tht") },
            LaunchSpec { connect: Some("server:4000".into()), ..custom("cl01_tht") },
            LaunchSpec { shell_return: Some("campaign:play:Alpha:camp0000:CL02.mis".into()), ..custom("cl01_tht") },
        ] {
            assert_eq!(key(words(&spec), Some("a-1"), Some("CL01_THTMed.mdf")), None, "{spec:?}");
        }
        let with = |more: &[&str]| words(&custom("cl01_tht")).into_iter().chain(more.iter().map(|w| w.to_string())).collect::<Vec<_>>();
        assert_eq!(key(with(&["--connect", "server:4000"]), Some("a-1"), Some("CL01_THTMed.mdf")), None, "a server's game");
        assert_eq!(key(with(&["--from-shell", "campaign:at:Alpha:camp0000:CL01.mis"]), Some("a-1"), Some("CL01_THTMed.mdf")), None, "the menus' campaign");
        assert_eq!(key(with(&["--from-shell", "custom_mission:2:1:0:20"]), None, None).as_deref(), Some("CL01_THT.THT"), "the custom mission screen's, as before");
        // The launcher's PLAN: the menus' planning, the launcher's start
        assert_eq!(key(with(&["--from-shell", "launcher_plan:CL01_THT:medium:-:0:p.pln"]), Some("a-1"), Some("CL01_THTMed.mdf")).as_deref(), Some("CL01_THT.THT"));
    }

    // A won mission goes on 3 seconds of game time before the debriefing, a lost one 6, whatever the
    // mission file says about the extraction zone being required (the original never reads it)
    #[test]
    fn a_campaign_games_state_tells_a_mission_from_a_practice() {
        assert_eq!(campaign_start(Some("campaign:at:Rainbow Six:camp0000:CL01.mis")), Some(true));
        assert_eq!(campaign_start(Some("campaign:at:Rainbow Six:camp0000")), Some(false));
        assert_eq!(campaign_start(Some("custom_mission:0:1:1:20")), None);
        assert_eq!(campaign_start(None), None);
    }

    #[test]
    fn the_debriefing_comes_three_seconds_after_a_win_and_six_after_a_loss() {
        assert_eq!((AFTER_WIN, AFTER_LOSS), (3.0, 6.0));
    }

    #[test]
    fn the_video_mode_is_the_players_resolution_else_the_originals_setting_else_its_first_run_one() {
        let mut reg = HashMap::new();
        // Nothing set anywhere: the original's first-run mode
        assert_eq!(video_mode(None, &reg), DEFAULT_MODE);
        // The original's own setting
        reg.insert("VideoResolution".to_string(), RegValue::Str("1280x720".to_string()));
        assert_eq!(video_mode(None, &reg), [1280, 720]);
        // The RESOLUTION set in our options goes before it
        assert_eq!(video_mode(Some([3840, 2160]), &reg), [3840, 2160]);
        assert_eq!(video_mode(Some([3840, 2160]), &HashMap::new()), [3840, 2160]);
        reg.insert("VideoResolution".to_string(), RegValue::Str("nonsense".to_string()));
        assert_eq!(video_mode(None, &reg), DEFAULT_MODE);
    }

    #[test]
    fn a_chosen_resolution_sizes_the_strip_and_the_quick_menu_without_the_menus() {
        let mut quick = QuickMenu { chosen_mode: Some([1920, 1080]), tried: true, ..QuickMenu::default() };
        assert_eq!(quick.video_mode(), [1920, 1080]);
        assert_eq!(quick.panel_fit([1920, 1080]).scale, 1.0);
        assert_eq!(quick.fit([3840, 2160]).scale, 2.0);
    }

    #[test]
    fn an_install_beside_its_prefix_finds_the_video_mode_on_its_own() {
        if std::env::var_os("RR_WINE_PREFIX").is_some() {
            return;
        }
        // The installed layout: our folder beside the game's Wine prefix; the original keeps its
        // settings under its own key, and an older copy under the store key
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join("rogue-reborn");
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::create_dir_all(dir.path().join("pfx")).unwrap();
        std::fs::write(dir.path().join("pfx/system.reg"), "WINE REGISTRY Version 2\n\n[Software\\\\Classes\\\\VirtualStore\\\\MACHINE\\\\SOFTWARE\\\\Red Storm Entertainment\\\\Black Ops] 1\n\"VideoResolution\"=\"1280x720\"\n\n[Software\\\\Wow6432Node\\\\Red Storm Entertainment\\\\Black Ops] 2\n\"VideoResolution\"=\"1920x1080\"\n").unwrap();
        let prefix = rogue_reborn::winreg::prefix_for(&ours).expect("the prefix beside our folder");
        let mode = video_mode(None, &rogue_reborn::winreg::game_settings(&ours, &prefix));
        assert_eq!(mode, [1920, 1080]);
        // On a 3360x1890 panel the 239x179 quick menu comes out 1.75 times as large, as the
        // original's 1920x1080 picture does on it
        assert_eq!(Fit::for_mode([3360, 1890], mode).scale, 1.75);
    }

    #[test]
    fn the_results_show_the_briefing_or_blank_fields() {
        let mut d = Debrief { outcome: Outcome::Success, picture: None, objectives: Vec::new(), mission: "x".into(), location: "x".into(), date: "x".into(), elapsed: String::new(), team: Vec::new(), in_game: false, shown: false, seed: 0 };
        apply_briefing(&mut d, Some(("Steel Wind".into(), "London, UK".into(), "02.07.00 1700".into())));
        assert_eq!((d.mission.as_str(), d.location.as_str(), d.date.as_str()), ("Steel Wind", "London, UK", "02.07.00 1700"));
        apply_briefing(&mut d, None);
        assert_eq!((d.mission.as_str(), d.location.as_str(), d.date.as_str()), ("", "", ""));
    }

    #[test]
    fn in_a_test_run_each_scene_start_is_a_mission_start() {
        let mut q = QuickMenu::default();
        // Staging: not yet; the frame the steps begin: once; then not again until the next scene
        assert!(!q.scene_starts(false));
        assert!(q.scene_starts(true));
        assert!(!q.scene_starts(true));
        assert!(!q.scene_starts(false));
        assert!(q.scene_starts(true));
    }

    #[test]
    fn the_elapsed_time_reads_hours_minutes_and_seconds() {
        assert_eq!(elapsed_text(0), "0:00:00");
        assert_eq!(elapsed_text(139), "0:02:19");
        assert_eq!(elapsed_text(3725), "1:02:05");
    }

    #[test]
    fn objectives_read_as_the_original_results_do() {
        use rogue_reborn::objectives::State;
        // In a game (STATUS DISPLAY): what is not met yet is not known
        assert_eq!(objective_state(&State::Pending, true), None);
        assert_eq!(objective_state(&State::Met, true), Some(true));
        assert_eq!(objective_state(&State::Failed, true), Some(false));
        // After the mission, whatever its outcome (a won mission with an optional objective left,
        // a lost one, an aborted one): met is met, anything else has failed
        for (st, want) in [(State::Met, Some(true)), (State::Pending, Some(false)), (State::Failed, Some(false))] {
            assert_eq!(objective_state(&st, false), want, "{st:?}");
        }
    }

    #[test]
    fn the_results_carry_each_mans_wounds_and_leg_wounds_an_ai_mans_too() {
        use rogue_reborn::collision::{CollisionWorld, Params};
        use rogue_reborn::gfcm::Effect;
        use rogue_reborn::combat::BodyPart;
        use rogue_reborn::sim::{Config, Sim};
        use std::rc::Rc;
        let level = Rc::new(rogue_reborn::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        for k in 0..2 {
            sim.add_player([k as f32 * 50.0, 0.0, -350.0]).unwrap();
        }
        sim.count_alone();
        sim.tally_wound(1, Some(Effect::Wounded), BodyPart::LeftLeg);
        sim.tally_wound(1, Some(Effect::Wounded), BodyPart::Torso);
        // The results list the man viewed; one a teammate's slot is the same count, as for the player's own
        let of = |me: usize| results_of(&World { sim: &sim, squad: None, me }, Outcome::Success, false, "", "").team.iter().map(|o| (o.wounds, o.leg_wounds)).collect::<Vec<_>>();
        assert_eq!((of(0), of(1)), (vec![(0, 0)], vec![(2, 1)]));
    }

    #[test]
    fn a_failed_goals_reason_is_shown_in_words_and_an_open_one_is_not_a_failed_one() {
        use rogue_reborn::objectives::State;
        let goal = |key: &str, state, failure: Option<&str>| (key.to_string(), true, state, failure.map(str::to_string));
        let listed = vec![goal("VC_A", State::Failed, Some("VC_WHY")), goal("VC_B", State::Pending, None)];
        let words = |id: &str| format!("words of {id}");
        let shown = debrief_objectives(&listed, false, &words);
        assert_eq!(shown.iter().map(|o| (o.failed, o.reason.as_deref())).collect::<Vec<_>>(), [(true, Some("words of VC_WHY")), (false, None)]);
        // The launcher's results file shows both as failed, and keeps which of them was only still open
        let goals = results_goals(&listed, false);
        assert_eq!(goals.iter().map(|g| g.by_end).collect::<Vec<_>>(), [false, true]);
    }

    #[test]
    fn a_marked_man_is_dead_once_the_mission_ends_and_a_man_down_alive_is_incapacitated() {
        use rogue_reborn::collision::{CollisionWorld, Params};
        use rogue_reborn::gfcm::Effect;
        use rogue_reborn::combat::BodyPart;
        use rogue_reborn::sim::{Config, Sim};
        use std::rc::Rc;
        let level = Rc::new(rogue_reborn::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        sim.count_alone();
        let of = |sim: &Sim, outcome, in_game| results_of(&World { sim, squad: None, me: 0 }, outcome, in_game, "", "").team[0].health;
        sim.players[0].contaminated = true;
        for end in [Outcome::Success, Outcome::Failure, Outcome::Aborted] {
            assert_eq!(of(&sim, end, false), Health::Dead, "{end:?}");
        }
        assert_eq!(of(&sim, Outcome::Aborted, true), Health::Whole, "STATUS DISPLAY shows how he is");
        // The wound test comes after: his limit of wounds, then ten
        for _ in 0..8 {
            sim.tally_wound(0, Some(Effect::Wounded), BodyPart::Torso);
        }
        assert_eq!(of(&sim, Outcome::Success, false), Health::Incapacitated);
        for _ in 0..2 {
            sim.tally_wound(0, Some(Effect::Wounded), BodyPart::Torso);
        }
        assert_eq!(of(&sim, Outcome::Success, false), Health::Dead);
        sim.players[0].contaminated = false;
        sim.players[0].respawn_at = Some(1.0);
        sim.players[0].incapacitated = true;
        for in_game in [false, true] {
            assert_eq!(of(&sim, Outcome::Failure, in_game), Health::Incapacitated);
        }
    }

    // Watching, the man watched is listed with his own team's number and his team follows him, as
    // when the player plays him
    #[test]
    fn watching_the_results_list_the_man_watched_with_his_own_team() {
        use rogue_reborn::collision::{CollisionWorld, Params};
        use rogue_reborn::sim::squad::Squad;
        use rogue_reborn::sim::{Config, Sim};
        use std::rc::Rc;
        let level = Rc::new(rogue_reborn::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]).unwrap();
        let mut squad = Squad::new(None);
        let mates = squad.enlist(&mut sim, 0, &[[200.0, 0.0, -350.0]], 1);
        assert_eq!(mates.len(), 1);
        let playing = result_slots(&World { sim: &sim, squad: Some(&squad), me: 0 });
        assert_eq!(squad.observe(&mut sim, 0), Some(0));
        let watching = result_slots(&World { sim: &sim, squad: Some(&squad), me: 0 });
        assert_eq!(watching, playing);
    }

    // A replay that plays to its end, or reaches the mission's end, ends in its results as a game does: won or lost
    // as the mission stands, and with no end reached, aborted
    #[test]
    fn a_replay_ends_in_its_results() {
        use rogue_reborn::objectives::Outcome as End;
        assert_eq!(replay_debrief(None, true), Some(Outcome::Aborted), "the file ran out with no end");
        assert_eq!(replay_debrief(Some(End::Complete), false), Some(Outcome::Success));
        assert_eq!(replay_debrief(Some(End::Failed(None)), true), Some(Outcome::Failure));
        assert_eq!(replay_debrief(None, false), None, "still playing");
        assert_eq!(replay_debrief(Some(End::Going), false), None);
    }

    #[test]
    fn unlimited_practice_goes_on_while_a_man_stands() {
        let (won, lost) = (Some(Outcome::Success), Some(Outcome::Failure));
        assert_eq!(practice_end(won, false, 8), won, "off: a win ends it");
        assert_eq!(practice_end(won, true, 1), None);
        assert_eq!(practice_end(lost, true, 3), None);
        assert_eq!(practice_end(lost, true, 0), lost, "the whole team down ends it");
        assert_eq!(practice_end(won, true, 0), lost, "won before, but no one is left");
        assert_eq!(practice_end(None, true, 0), None);
    }

    // rr's own results and the launcher's list the same goals, the listed ones (an additional goal too), and a goal
    // that failed carries its failure's words as its reason
    #[test]
    fn both_debriefs_list_the_same_goals_with_a_failed_ones_reason() {
        use rogue_reborn::objectives::State;
        let listed = vec![
            ("VC_A".to_string(), true, State::Met, None),
            ("VC_B".to_string(), false, State::Failed, Some("VC_B_FAILED".to_string())),
            ("VC_C".to_string(), false, State::Pending, Some("VC_C_FAILED".to_string())),
        ];
        let shown: Vec<String> = debrief_objectives(&listed, false, &|k: &str| k.to_string()).into_iter().map(|o| o.text).collect();
        let filed = results_goals(&listed, false);
        assert_eq!(shown, filed.iter().map(|g| g.key.clone()).collect::<Vec<_>>(), "the same goals, the additional ones too");
        assert_eq!(filed[1].kind, rogue_reborn::results_file::GoalKind::Additional);
        assert_eq!(filed[1].reason.as_deref(), Some("VC_B_FAILED"), "a failed goal's reason");
        assert_eq!(filed[2].reason, None, "one not met is no failure of its own");
    }

    // A replay shows its results only once its file is played to the end (its last checksum checked), whatever the
    // mission's end on the way
    #[test]
    fn a_replay_shows_its_results_only_at_the_end_of_its_file() {
        use rogue_reborn::objectives::Outcome as End;
        assert_eq!(replay_end(Some(End::Complete), false), None, "won before the file's end: it plays on");
        assert_eq!(replay_end(Some(End::Complete), true), Some(Outcome::Success));
        assert_eq!(replay_end(Some(End::Failed(None)), true), Some(Outcome::Failure));
        assert_eq!(replay_end(None, true), Some(Outcome::Aborted));
    }

    // rr's own CONTINUE saved the next mission when it goes on to that mission's planning; the credits save nothing
    #[test]
    fn rrs_continue_is_marked_only_when_it_saved() {
        assert!(continue_saved(Some("campaign:plan:Alpha:camp0000:a02.mis")));
        assert!(!continue_saved(Some("credits")));
        assert!(!continue_saved(None));
    }
}
