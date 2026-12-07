//! The original's in-game QUICK MENU (Esc in a mission): the shell's (`rogue_reborn::shell`)
//! window, its prompt and its options window, drawn over the game with the shell's renderer. The
//! menus are read the first time it opens. Alone, the game stands still under it (the original
//! pauses its game unless the game is a network one).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rogue_reborn::binds::Input;
use rogue_reborn::shell::debrief::{Debrief, Operative, Outcome};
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
    let alone = c.session.net.is_none() && c.session.playback.is_none();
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
    // The mission is over: the game goes on a moment, then the debriefing
    if alone && !quick.debriefed {
        let outcome = world.sim.mission_status().and_then(|s| match s.outcome {
            rogue_reborn::objectives::Outcome::Complete => Some(Outcome::Success),
            rogue_reborn::objectives::Outcome::Failed(_) => Some(Outcome::Failure),
            _ => None,
        });
        if let Some(o) = outcome {
            let since = *quick.ended_at.get_or_insert(world.sim.time);
            let wait = if o == Outcome::Success { AFTER_WIN } else { AFTER_LOSS };
            if world.sim.time - since >= wait && !quick.is_open() {
                quick.debriefed = true;
                open_results(quick, o, false, overlay, c, world);
            }
        }
    }
    let (ww, wh) = c.window.get_size();
    let (fw, fh) = c.window.get_framebuffer_size();
    quick.scaled = c.toggles.menu_scale == 1;
    for e in quick.frame([ww, wh], [fw, fh], overlay.menu_pointer.take(), 1.0 / 60.0) {
        match e {
            // The options window's changes take at once, through the console
            Effect::Cvar(line) => c.run(&line),
            Effect::Sound(name) => {
                if let (Some(snd), Some(path)) = (audio.sound.as_mut(), quick.sound_path(&name)) {
                    snd.play_path(&path, 1.0);
                }
            }
            // STATUS DISPLAY: the results so far, over the game
            Effect::Status => open_results(quick, Outcome::Failure, true, overlay, c, world),
            // ABORT MISSION: the debriefing, the mission aborted
            Effect::Abort => {
                quick.debriefed = true;
                open_results(quick, Outcome::Aborted, false, overlay, c, world);
            }
            Effect::MainMenu | Effect::Quit | Effect::Continue | Effect::Retry => {
                let words = match e {
                    Effect::Quit => vec!["quit".to_string()],
                    Effect::Retry => vec!["restart".to_string()],
                    Effect::MainMenu => crate::shell_run::shell_words(args, Some("main_menu")),
                    _ => crate::shell_run::shell_words(args, None),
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

/// The results, filled from the game: the debriefing's (after the mission) or STATUS DISPLAY's
fn open_results(quick: &mut QuickMenu, outcome: Outcome, in_game: bool, overlay: &mut Overlay, c: &mut Controls, world: &World) {
    let level = c.session.map_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    // The mission's name as its level's mission file has it; its location is the briefing's,
    // which this engine does not read yet: blank
    let mission = rogue_reborn::levels::mission_name(&c.session.map_path.to_string_lossy()).unwrap_or_else(|| level.to_uppercase());
    let d = results_of(world, outcome, in_game, &mission, "");
    if quick.open_results(d, &level, crate::shell_run::cvars_of(c.console, c.toggles)) && !c.toggles.menu_open {
        c.toggles.menu_open = true;
        hand_off(overlay, c);
    }
}

/// What the results show of the mission now
pub fn results_of(world: &World, outcome: Outcome, in_game: bool, mission: &str, location: &str) -> Debrief {
    let sim = world.sim;
    let status = sim.mission_status();
    let text = |id: &str| rogue_reborn::levels::game_text(id).unwrap_or_else(|| id.to_string());
    let objectives = status.as_ref().map(|s| s.goals.iter().map(|(id, st)| (text(id), match st {
        rogue_reborn::objectives::State::Met => Some(true),
        rogue_reborn::objectives::State::Failed => Some(false),
        _ => None,
    })).collect()).unwrap_or_default();
    let secs = status.as_ref().map_or(sim.time.max(0.0) as u32, |s| s.secs);
    // The player's own team first, then the others
    let mut slots: Vec<usize> = vec![world.me];
    if let Some(q) = world.squad {
        for t in q.teams() {
            for m in t.members() {
                if !slots.contains(&m.slot) {
                    slots.push(m.slot);
                }
            }
        }
    }
    let team = slots.into_iter().filter(|s| sim.players.get(*s).is_some_and(|p| p.active)).map(|slot| {
        let p = &sim.players[slot];
        let st = sim.stats_of(slot);
        Operative {
            name: world.squad.map_or_else(|| "PLAYER".to_string(), |q| q.name_of(slot)),
            health: if p.respawn_at.is_some() { 0 } else { p.hp.clamp(0.0, 100.0).round() as u32 },
            kills: st.kills,
            hit_percent: st.hit_percent(),
            fired: st.fired,
            taken: st.taken,
        }
    }).collect();
    Debrief {
        outcome,
        picture: None,
        objectives,
        mission: mission.to_string(),
        location: location.to_string(),
        // The original's date is the campaign's, which this engine does not keep: blank
        date: String::new(),
        elapsed: format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60),
        team,
        in_game,
        shown: false,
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
}

impl QuickMenu {
    /// The menu, its prompt or the options window it opened is up
    pub fn is_open(&self) -> bool {
        self.shell.as_ref().is_some_and(Shell::quick_menu_open)
    }

    /// The results: the debriefing's (over the level's picture, won or failed) or STATUS DISPLAY's;
    /// false without them in the menus
    pub fn open_results(&mut self, mut d: Debrief, level: &str, cvars: HashMap<String, Cvar>) -> bool {
        self.load();
        let Some(s) = self.shell.as_mut() else { return false };
        s.set_cvars(cvars);
        if !d.in_game {
            // The level's own picture, else the game's
            let won = d.outcome == Outcome::Success;
            let names = if won { [format!("{level}_dbwin"), "r6bo_dbwin".to_string()] } else { [format!("{level}_dbfail"), "r6bo_dbfail".to_string()] };
            d.picture = names.into_iter().find(|n| s.assets.bitmap_path(n).is_some());
        }
        let opened = s.open_debrief(d);
        if !opened {
            eprintln!("data/menus.toml has no results window: make it again with tools/menus_extract.py");
        }
        opened
    }

    /// How the mission ended, once its debriefing shows
    pub fn debrief_outcome(&self) -> Option<Outcome> {
        self.shell.as_ref().and_then(|s| s.debrief.as_ref()).filter(|d| !d.in_game).map(|d| d.outcome)
    }

    fn load(&mut self) {
        if self.shell.is_none() && !self.tried {
            self.tried = true;
            match Shell::open(Path::new(".")) {
                Ok(mut s) => {
                    s.cursor = true;
                    s.backdrop_apart = true;
                    self.shell = Some(s);
                }
                Err(e) => eprintln!("no quick menu: {e}"),
            }
        }
    }

    /// Opens it with the game's settings for its options window; false without the menus (no
    /// data/menus.toml, or one made before the extractor read the quick menu)
    pub fn open(&mut self, cvars: HashMap<String, Cvar>) -> bool {
        if self.shell.is_none() && !self.tried {
            self.tried = true;
            match Shell::open(Path::new(".")) {
                Ok(mut s) => {
                    // Its own arrow for the pointer, and its haze under the HUD
                    s.cursor = true;
                    s.backdrop_apart = true;
                    self.shell = Some(s);
                }
                Err(e) => eprintln!("no quick menu: {e}"),
            }
        }
        let Some(s) = self.shell.as_mut() else { return false };
        s.set_cvars(cvars);
        let opened = s.open_quick_menu();
        if !opened {
            eprintln!("data/menus.toml has no quick menu: make it again with tools/menus_extract.py");
        }
        opened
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

    /// Where its grid goes: one pixel a unit in the middle of the display, as the original draws
    /// its windows over a game; or as large as the shell draws (a setting)
    fn fit(&self, framebuffer: [i32; 2]) -> Fit {
        // The debriefing is a screen of the shell's, which takes the whole display as the shell does
        if self.scaled || self.debrief_outcome().is_some() { Fit::of(framebuffer) } else { Fit::one_to_one(framebuffer) }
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
