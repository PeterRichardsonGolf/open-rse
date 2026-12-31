//! The loading screen on the display: the game's art and tables read through the data path, the
//! screen's draws (`rogue_reborn::loading`) drawn on black. The window stays up while the level
//! loads, and the logo turns: the load calls `tick` between its steps (the level is read on the
//! one thread that owns the window, so the logo moves only between the steps), which redraws the
//! screen whenever the logo's frame has changed.

use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};

use rogue_reborn::datapath::DataPath;
use rogue_reborn::loading::{self, Facts};
use rogue_reborn::mission::Difficulty;
use rogue_reborn::shell::assets::Assets;
use rogue_reborn::shell::tables::Tables;

use crate::shell_gl::{ArtSource, Fit, ShellGl};

/// Draws the screen for `mission` into the back buffer with this art, the logo on its first frame
pub fn draw(gl: &mut ShellGl, art: ArtSource, mission: Option<&str>, difficulty: Difficulty, course: bool, framebuffer: [i32; 2]) {
    let facts = loading::facts(art.assets, art.tables, mission, difficulty, course);
    draw_facts(gl, art, &facts, 0, None, framebuffer);
}

fn draw_facts(gl: &mut ShellGl, art: ArtSource, facts: &Facts, logo_frame: u32, percent: Option<u8>, framebuffer: [i32; 2]) {
    let mut list = loading::draws(facts, art.tables, art.assets, logo_frame);
    list.extend(percent.map(|p| loading::preparing_line(art.assets, art.tables, p)));
    gl.draw_screen(art, &list, framebuffer, Fit::unstretched(framebuffer));
}

/// What stays up while the level loads
struct Live {
    gl: ShellGl,
    assets: Assets,
    tables: Tables,
    facts: Facts,
    framebuffer: [i32; 2],
    /// When the logo's turning began, and the frame on the display
    began: Instant,
    shown: u32,
    /// How far a map's first making is, when one is under way
    percent: Option<u8>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    static MUSIC: RefCell<Option<Box<dyn std::any::Any>>> = const { RefCell::new(None) };
}

/// Draws the screen with art of its own, read from the game's files now (the game's window is
/// the first thing up, before any level is read), and puts it on the display; the saved picture
/// when `picture` says so, the logo `at` into its turning. Without a picture the art stays for
/// `tick` until `finish`; with one, it is freed again.
pub fn show(window: &mut glfw::PWindow, glfw: &mut glfw::Glfw, mission: Option<&str>, difficulty: Difficulty, course: bool, picture: Option<&Path>, at: Duration, percent: Option<u8>) {
    use glfw::Context;
    let dp = DataPath::current();
    let tables = Tables::load(&dp);
    let assets = Assets::new(dp);
    let mut gl = ShellGl::for_art(&tables);
    let framebuffer = window.get_framebuffer_size();
    let fb = [framebuffer.0, framebuffer.1];
    let facts = loading::facts(&assets, &tables, mission, difficulty, course);
    let shown = loading::logo_frame(at);
    draw_facts(&mut gl, ArtSource { assets: &assets, tables: &tables }, &facts, shown, percent, fb);
    if let Some(path) = picture {
        let rgb = crate::opengl::read_framebuffer(fb[0], fb[1]);
        match rogue_reborn::png::write_png(path, fb[0] as u32, fb[1] as u32, &rgb) {
            Ok(()) => println!("wrote {}", path.display()),
            Err(e) => eprintln!("could not write {}: {e}", path.display()),
        }
    }
    window.swap_buffers();
    glfw.poll_events();
    if picture.is_some() {
        gl.release();
        return;
    }
    let began = Instant::now().checked_sub(at).unwrap_or_else(Instant::now);
    LIVE.with(|l| *l.borrow_mut() = Some(Live { gl, assets, tables, facts, framebuffer: fb, began, shown, percent }));
    rogue_reborn::preparing::listen(Some(heard));
}

/// What the preparing says (`preparing`): a figure is put on the screen at once, else as `tick`
fn heard(percent: Option<u8>) {
    match percent {
        None => tick(),
        Some(_) => redraw(percent),
    }
}

/// Between the load's steps and within the long ones: the window answers the system, and the
/// screen is drawn again when the logo has turned to another frame since it was last drawn.
/// Nothing when no loading screen is up.
pub fn tick() {
    redraw(None);
}

fn redraw(percent: Option<u8>) {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let Some(live) = l.as_mut() else { return };
        // What comes of it waits in the window's queue for the game's first frame
        unsafe { glfw::ffi::glfwPollEvents() };
        let frame = loading::logo_frame(live.began.elapsed());
        if frame == live.shown && percent.is_none() {
            return;
        }
        live.percent = percent.or(live.percent);
        draw_facts(&mut live.gl, ArtSource { assets: &live.assets, tables: &live.tables }, &live.facts, frame, live.percent, live.framebuffer);
        // The window being loaded for is the one whose context is current
        unsafe { glfw::ffi::glfwSwapBuffers(glfw::ffi::glfwGetCurrentContext()) };
        live.shown = frame;
    });
}

/// What plays while the level is read, until `finish`
pub fn hold_music(playing: Box<dyn std::any::Any>) {
    MUSIC.with(|m| *m.borrow_mut() = Some(playing));
}

/// The load's music: one of the CD's planning tracks, over and over, until `finish`. Silent with
/// --no-sound, with the music settings off, and without the track
pub fn music(args: &crate::args::Args) {
    if args.no_sound {
        return;
    }
    let Some(level) = rogue_reborn::config::load_music_volume(&args.config_path()) else { return };
    let dp = DataPath::current();
    let tracks = rogue_reborn::music::find_cd(&dp.root).map(|(_, t)| t).unwrap_or_default();
    let mut seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64) | 1;
    let Some(track) = rogue_reborn::music::load_track(&tracks, &mut seed) else { return };
    let Some(mut sound) = rogue_reborn::sound::Sound::open_on(&dp) else { return };
    let master = args.volume.unwrap_or(1.0).clamp(0.0, 1.0);
    if let Some(player) = sound.play_music(&track.path, master * level, true) {
        // the player before the device it plays on: a tuple lets go of its fields in order
        hold_music(Box::new((player, sound)));
    }
}

/// The level is loaded, or could not be: the music stops and the screen's art is freed (the window's context is still current)
pub fn finish() {
    MUSIC.with(|m| m.borrow_mut().take());
    rogue_reborn::preparing::listen(None);
    if let Some(mut live) = LIVE.with(|l| l.borrow_mut().take()) {
        live.gl.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn what_plays_while_the_load_runs_is_let_go_when_it_ends() {
        let playing = Rc::new(());
        hold_music(Box::new(playing.clone()));
        assert_eq!(Rc::strong_count(&playing), 2, "held while the level is read");
        finish();
        assert_eq!(Rc::strong_count(&playing), 1);
    }
}
