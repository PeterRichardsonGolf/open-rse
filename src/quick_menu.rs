//! The original's in-game QUICK MENU (Esc in a mission): the shell's (`rogue_reborn::shell`)
//! window, its prompt and its options window, drawn over the game with the shell's renderer. The
//! menus are read the first time it opens. Alone, the game stands still under it (the original
//! pauses its game unless the game is a network one).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rogue_reborn::binds::Input;
use rogue_reborn::shell::debrief::{Debrief, Health, Operative, Outcome};
use rogue_reborn::shell::{Cvar, Effect, Shell};

use rogue_reborn::testrun_expect::MenuFacts;

use crate::args::Args;
use crate::audio::Audio;
use crate::input::{hand_off, Controls};
use crate::overlay::Overlay;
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
    // The man the player drives now, unless he is watching
    if !world.squad.is_some_and(|q| q.observing()) && !quick.played.contains(&world.me) {
        quick.played.push(world.me);
    }
    let alone = c.session.net.is_none() && c.session.playback.is_none();
    // A new mission played alone waits behind the original's start prompt, the game standing still,
    // while the setting is on: the game's first frame (a restart's too), or in a test run the
    // scene's start. Not in a replay: whether the original shows it there is not known
    let starts = if c.testrun.on() { quick.scene_starts(c.testrun.under_way()) } else { !std::mem::replace(&mut quick.begun, true) };
    if starts && alone && c.toggles.start_prompt && !quick.is_open() && quick.open_start_prompt() {
        c.toggles.menu_open = true;
        hand_off(overlay, c);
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
        if alone && quick.open(crate::shell_run::cvars_of(c.console, c.toggles)) {
            c.toggles.menu_open = true;
            hand_off(overlay, c);
        } else if input == Input::Escape {
            c.window.set_should_close(true);
        }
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
        if let Some(o) = end {
            let since = *quick.ended_at.get_or_insert(world.sim.time);
            let wait = if ran_out { 0.0 } else if o == Outcome::Success { AFTER_WIN } else { AFTER_LOSS };
            if world.sim.time - since >= wait && !quick.is_open() {
                quick.debriefed = true;
                // A replay wins no medal
                let recorded = o == Outcome::Success && !replaying && !quick.cheated && !c.testrun.on() && record_custom_win(args);
                open_results(quick, o, false, overlay, c, world, args, recorded);
                leave_for_launcher(leaving, args, c);
            }
        }
    }
    let (ww, wh) = c.window.get_size();
    let (fw, fh) = c.window.get_framebuffer_size();
    quick.scaled = c.toggles.menu_scale == 1;
    let mut preset = false;
    for e in quick.frame([ww, wh], [fw, fh], overlay.menu_pointer.take(), 1.0 / 60.0) {
        match e {
            // The options window's changes take at once, through the console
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
                    snd.play_path(&path, 1.0);
                }
            }
            // STATUS DISPLAY: the results so far, over the game
            Effect::Status => open_results(quick, Outcome::Failure, true, overlay, c, world, args, false),
            // ABORT MISSION: the debriefing, the mission aborted
            Effect::Abort => {
                quick.debriefed = true;
                open_results(quick, Outcome::Aborted, false, overlay, c, world, args, false);
                leave_for_launcher(leaving, args, c);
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
}

/// Whether a mission's end goes straight back to the launcher, which shows the results file on its RESULTS page (every
/// team, the extra stats), in place of rr's debriefing window: the launcher started this game (`attempt`, its
/// start's word) and waits for it to end (`exit_after`, its Return to the launcher option). rr started alone, a game
/// that goes back to rr's menus and a test run's scenes keep rr's debriefing window
pub fn launcher_takes_results(exit_after: bool, attempt: Option<&str>, testrun: bool) -> bool {
    exit_after && attempt.is_some() && !testrun
}

/// At a mission's end, once its results file is written: when the launcher takes the results, the game ends at once
fn leave_for_launcher(leaving: &mut Option<Effect>, args: &Args, c: &mut Controls) {
    let attempt = rogue_reborn::results_file::attempt_from_env();
    if launcher_takes_results(args.exit_after, attempt.as_deref(), c.testrun.on()) {
        println!("results: the launcher shows them, leaving");
        *leaving = Some(Effect::Quit);
        c.window.set_should_close(true);
    }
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
    let Some(key) = custom_win_key(args.from_shell.as_deref(), args.mission.as_deref(), &rogue_reborn::shell::content::mission_types()) else { return false };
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
    // The type whose mission files have the played file's extension, else the custom mission screen's type
    let kind = mission_file.as_deref().and_then(|p| p.extension()).and_then(|e| types.iter().find(|t| e.eq_ignore_ascii_case(t.ext.as_str())))
        .or_else(|| {
            let mut parts = args.from_shell.as_deref()?.split(':');
            (parts.next()? == "custom_mission").then_some(())?;
            types.get(parts.next()?.parse::<usize>().ok()?)
        })
        .map(|t| t.key.clone());
    let difficulty = format!("{:?}", args.difficulty).to_ascii_lowercase();
    let medal = custom_win_key(args.from_shell.as_deref(), args.mission.as_deref(), &types).and_then(|key| {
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
        terrorists: status.as_ref().map_or_else(Default::default, |s| rf::Terrorists { total: s.terrorists_total as u32, down: (s.terrorists_total - s.terrorists_left) as u32 }),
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
pub fn debrief_objectives(listed: &[Listed], in_game: bool, text: &dyn Fn(&str) -> String) -> Vec<(String, Option<bool>)> {
    listed.iter().map(|(id, _, st, _)| (text(id), objective_state(st, in_game))).collect()
}

/// The goals the results file lists: the listed ones, a failed one with its failure's words as its reason
pub fn results_goals(listed: &[Listed], in_game: bool) -> Vec<rogue_reborn::results_file::Goal> {
    use rogue_reborn::results_file as rf;
    listed.iter().map(|(key, primary, state, failure)| rf::Goal {
        key: key.clone(),
        kind: if *primary { rf::GoalKind::Primary } else { rf::GoalKind::Additional },
        reason: failure.clone().filter(|_| *state == rogue_reborn::objectives::State::Failed),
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
        // The game's wounds: whole, wounded, or down (a hit that incapacitates takes all of the
        // health here, so an operative is never shown incapacitated)
        let health = if p.respawn_at.is_some() || p.hp <= 0.0 {
            Health::Dead
        } else if p.hp < 100.0 {
            Health::Wounded
        } else {
            Health::Whole
        };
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
    /// The game came from a campaign mission's planning (`Some(true)`) or a practice of one (`Some(false)`)
    pub from_campaign: Option<bool>,
    /// Where CONTINUE sends the shell after a won campaign mission: the next mission's planning, or the credits
    pub next_state: Option<String>,
    /// The slots of the men the player has driven in this mission, for the results file (`was_player`)
    pub played: Vec<usize>,
}

/// The original's own video mode until its settings say another (its first-run default)
pub const DEFAULT_MODE: [u32; 2] = [640, 480];

/// The shell's screens' mode, whatever the game's
pub const SHELL_MODE: [u32; 2] = [640, 480];

/// The video mode the original's settings keep (its VIDEO RESOLUTION, as "1280x720")
pub fn video_mode(registry: &HashMap<String, rogue_reborn::winreg::RegValue>) -> [u32; 2] {
    registry.get("VideoResolution").and_then(|v| v.as_str()).and_then(|t| {
        let (w, h) = t.trim().split_once(['x', 'X'])?;
        Some([w.trim().parse().ok()?, h.trim().parse().ok()?])
    }).filter(|[w, h]: &[u32; 2]| *w > 0 && *h > 0).unwrap_or(DEFAULT_MODE)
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
        apply_briefing(&mut d, Some(stem.as_str()).filter(|n| !n.is_empty()).and_then(|n| s.briefing(n)));
        if !d.in_game {
            // The mission file's splash list: line 3 for a win (loaded only then), none for a loss
            let won = d.outcome == Outcome::Success;
            let list = rogue_reborn::splash::for_debrief(&s.assets.dp, &stem);
            d.picture = list.debrief_picture(won, &rogue_reborn::splash::defaults_of(&s.assets.dp)).filter(|n| s.assets.bitmap_path(n).is_some());
        }
        s.results_campaign = self.from_campaign;
        let opened = s.open_debrief(d);
        if !opened {
            eprintln!("data/menus.toml has no results window: make it again with tools/menus_extract.py");
        }
        opened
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
                    self.mode = video_mode(&s.registry);
                    self.shell = Some(s);
                }
                Err(e) => eprintln!("no quick menu: {e}"),
            }
        }
    }

    /// Opens it with the game's settings for its options window; false without the menus (no
    /// data/menus.toml, or one made before the extractor read the quick menu)
    pub fn open(&mut self, cvars: HashMap<String, Cvar>) -> bool {
        self.load();
        let Some(s) = self.shell.as_mut() else { return false };
        s.set_cvars(cvars);
        let opened = s.open_quick_menu();
        if !opened {
            eprintln!("data/menus.toml has no quick menu: make it again with tools/menus_extract.py");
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

    /// The frame: what of the grid the display shows, the pointer (in the window's units) if it
    /// moved, the time; what the menu asks of the game
    pub fn frame(&mut self, window: [i32; 2], framebuffer: [i32; 2], pointer: Option<(f64, f64)>, dt: f32) -> Vec<Effect> {
        let fit = self.fit(framebuffer);
        let Some(s) = self.shell.as_mut() else { return Vec::new() };
        s.view = [-fit.offset[0] / fit.scale, -fit.offset[1] / fit.scale, framebuffer[0] as f32 / fit.scale, framebuffer[1] as f32 / fit.scale];
        if let Some((x, y)) = pointer.filter(|_| s.quick_menu_open()) {
            s.pointer_moved(fit.grid_point([x, y], window, framebuffer));
        }
        s.tick(dt);
        s.take_effects()
    }

    /// The map's scale the player saved in the original's settings, or the default
    pub fn map_zoom(&mut self) -> f32 {
        self.load();
        self.shell.as_ref().map_or(rogue_reborn::map_view::DEFAULT_ZOOM, |s| rogue_reborn::map_view::MapView::saved_zoom(&s.registry))
    }

    /// The original's video mode, which a unit of its windows over a game comes from: the
    /// settings' own, or its first-run one
    pub fn video_mode(&mut self) -> [u32; 2] {
        self.load();
        if self.mode[1] == 0 { DEFAULT_MODE } else { self.mode }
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
            Fit::for_mode(framebuffer, if self.mode[1] == 0 { DEFAULT_MODE } else { self.mode })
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
        Fit::panel(framebuffer, if self.mode[1] == 0 { DEFAULT_MODE } else { self.mode })
    }

    /// The original's fullscreen ammo counter's icon, in the corner of a view that is the whole
    /// window, in the units of the video mode
    pub fn draw_ammo_icon(&mut self, framebuffer: [i32; 2]) {
        self.load();
        let unit = self.panel_fit(framebuffer).scale;
        let Some(s) = self.shell.as_ref() else { return };
        let at = rogue_reborn::viewport::ammo_icon_at([framebuffer[0] as f32 / unit, framebuffer[1] as f32 / unit]);
        let draws = [rogue_reborn::shell::Draw::Bitmap { name: rogue_reborn::viewport::AMMO_ICON.to_string(), frame: 0, frames: 1, x: at[0], y: at[1], src: None, size: None, alpha: 1.0 }];
        let gl = self.gl.get_or_insert_with(|| ShellGl::new(s));
        gl.draw_over(s, &draws, framebuffer, Fit::at(unit, [0.0, 0.0], [0.0, 0.0]));
    }

    /// Under the HUD, while it is open: the view all but blacked out, the haze over it
    pub fn draw_backdrop(&mut self, framebuffer: [i32; 2]) {
        let fit = self.fit(framebuffer);
        let Some(s) = self.shell.as_ref().filter(|s| s.quick_menu_open()) else { return };
        let gl = self.gl.get_or_insert_with(|| ShellGl::new(s));
        gl.draw_over(s, &s.draw_backdrop(), framebuffer, fit);
    }

    /// Over the game's frame, while it is open
    pub fn draw(&mut self, framebuffer: [i32; 2]) {
        let fit = self.fit(framebuffer);
        let Some(s) = self.shell.as_ref().filter(|s| s.quick_menu_open()) else { return };
        let gl = self.gl.get_or_insert_with(|| ShellGl::new(s));
        gl.draw_over(s, &s.draw(), framebuffer, fit);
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
    fn the_video_mode_is_the_originals_setting_else_its_first_run_one() {
        let mut reg = HashMap::new();
        assert_eq!(video_mode(&reg), DEFAULT_MODE);
        reg.insert("VideoResolution".to_string(), RegValue::Str("1280x720".to_string()));
        assert_eq!(video_mode(&reg), [1280, 720]);
        reg.insert("VideoResolution".to_string(), RegValue::Str("nonsense".to_string()));
        assert_eq!(video_mode(&reg), DEFAULT_MODE);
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
        let mode = video_mode(&rogue_reborn::winreg::game_settings(&ours, &prefix));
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
        let shown: Vec<String> = debrief_objectives(&listed, false, &|k: &str| k.to_string()).into_iter().map(|(t, _)| t).collect();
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
