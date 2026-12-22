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
pub fn draw(gl: &mut ShellGl, art: ArtSource, mission: Option<&str>, difficulty: Difficulty, framebuffer: [i32; 2]) {
    let facts = loading::facts(art.assets, art.tables, mission, difficulty);
    draw_facts(gl, art, &facts, 0, framebuffer);
}

fn draw_facts(gl: &mut ShellGl, art: ArtSource, facts: &Facts, logo_frame: u32, framebuffer: [i32; 2]) {
    let list = loading::draws(facts, art.tables, art.assets, logo_frame);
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
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// Draws the screen with art of its own, read from the game's files now (the game's window is
/// the first thing up, before any level is read), and puts it on the display; the saved picture
/// when `picture` says so, the logo `at` into its turning. Without a picture the art stays for
/// `tick` until `finish`; with one, it is freed again.
pub fn show(window: &mut glfw::PWindow, glfw: &mut glfw::Glfw, mission: Option<&str>, difficulty: Difficulty, picture: Option<&Path>, at: Duration) {
    use glfw::Context;
    let dp = DataPath::current();
    let tables = Tables::load(&dp);
    let assets = Assets::new(dp);
    let mut gl = ShellGl::for_art(&tables);
    let framebuffer = window.get_framebuffer_size();
    let fb = [framebuffer.0, framebuffer.1];
    let facts = loading::facts(&assets, &tables, mission, difficulty);
    let shown = loading::logo_frame(at);
    draw_facts(&mut gl, ArtSource { assets: &assets, tables: &tables }, &facts, shown, fb);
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
    LIVE.with(|l| *l.borrow_mut() = Some(Live { gl, assets, tables, facts, framebuffer: fb, began, shown }));
}

/// Between the load's steps: the screen is drawn again and put on the display when the logo has
/// turned to another frame since it was last drawn. Nothing when no loading screen is up.
pub fn tick() {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let Some(live) = l.as_mut() else { return };
        let frame = loading::logo_frame(live.began.elapsed());
        if frame == live.shown {
            return;
        }
        draw_facts(&mut live.gl, ArtSource { assets: &live.assets, tables: &live.tables }, &live.facts, frame, live.framebuffer);
        // The window being loaded for is the one whose context is current
        unsafe { glfw::ffi::glfwSwapBuffers(glfw::ffi::glfwGetCurrentContext()) };
        live.shown = frame;
    });
}

/// The level is loaded: the screen's art is freed (the window's context is still current)
pub fn finish() {
    if let Some(mut live) = LIVE.with(|l| l.borrow_mut().take()) {
        live.gl.release();
    }
}
