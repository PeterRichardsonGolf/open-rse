//! par+: splitscreen
//! The loading screen of a split screen: the starter shows single player's over the whole screen while the server and the
//! windows load. Each window is made unseen, says by a file in the game's folder that it has drawn the game, and shows
//! itself when the starter says so, over its pipe, which is when all of them have.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::args::Args;
use crate::loading_gl;

/// The longest the screen waits for the windows, from their start, before it goes whatever they have said
pub const LIMIT: Duration = Duration::from_secs(60);

/// A window's files in the game's folder, each with its place after it
const DRAWN: &str = "drawn";
const SHOWN: &str = "shown";
/// What a window is told over its pipe when it is to be seen
pub const SHOW: &str = "show";
/// Set for a window that is to stay unseen until it is told
pub const HOLD: &str = "RR_SPLIT_HOLD";

fn file(folder: &Path, what: &str, place: usize) -> PathBuf {
    folder.join(format!("{what}-{place}"))
}

/// How many of `players` windows have said `what`
fn count(folder: &Path, what: &str, players: usize) -> usize {
    (0..players).filter(|&i| file(folder, what, i).exists()).count()
}

/// What the windows of a hunt before this one said
pub fn forget(folder: &Path, players: usize) {
    for i in 0..players {
        for what in [DRAWN, SHOWN] {
            let _ = std::fs::remove_file(file(folder, what, i));
        }
    }
}

/// What the starter does about the screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Stay,
    /// Every window has drawn: all are told to be seen, the screen still up
    Show,
    /// The screen goes
    Go,
    /// The player closed it: the start ends
    Stop,
}

/// `asked`: the player closed the screen. `ended`: a window or the server has. `waited`: since the windows were started.
/// `told`: the windows have been told to be seen
fn step(asked: bool, ended: bool, waited: Duration, drawn: usize, shown: usize, players: usize, told: bool) -> Step {
    if asked {
        Step::Stop
    } else if ended || waited >= LIMIT || shown == players {
        Step::Go
    } else if drawn == players && !told {
        Step::Show
    } else {
        Step::Stay
    }
}

/// The loading screen, as the starter's waits see it
pub trait Cover {
    /// Keeps it turning. Whether the player has closed it
    fn asked(&mut self) -> bool;
}

/// Single player's loading screen in a window of the starter's own over the whole screen, its music with it
pub struct Screen {
    window: glfw::PWindow,
    // after the window, which it must outlive
    _glfw: glfw::Glfw,
}

impl Screen {
    /// Up over `[x, y, width, height]`; none where no window can be had, and the start goes on as it would without
    pub fn up(args: &Args, [x, y, w, h]: [i32; 4]) -> Option<Screen> {
        use glfw::Context;
        let mut glfw = glfw::init_no_callbacks().ok()?;
        // As the players' windows: no border, over the task bar, never minimised for the focus. It takes the keyboard, for
        // Escape and Alt+F4; the players' windows, which take none, are unseen until it is done
        glfw.window_hint(glfw::WindowHint::Decorated(false));
        glfw.window_hint(glfw::WindowHint::Floating(true));
        glfw.window_hint(glfw::WindowHint::AutoIconify(false));
        let (mut window, _) = glfw.create_window(w as u32, h as u32, "Open-RSE", glfw::WindowMode::Windowed)?;
        window.set_pos(x, y);
        window.set_cursor_mode(glfw::CursorMode::Hidden);
        // A press shorter than the time between two looks is still seen
        window.set_sticky_keys(true);
        window.make_current();
        gl::load_with(|s| window.get_proc_address(s) as *const _);
        let size = window.get_framebuffer_size();
        unsafe { gl::Viewport(0, 0, size.0, size.1) };
        loading_gl::show(&mut window, &mut glfw, args.hunt.as_deref(), args.difficulty, false, None, Duration::ZERO, None);
        loading_gl::music(args);
        Some(Screen { window, _glfw: glfw })
    }
}

impl Cover for Screen {
    fn asked(&mut self) -> bool {
        loading_gl::tick();
        self.window.should_close() || self.window.get_key(glfw::Key::Escape) == glfw::Action::Press
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        loading_gl::finish();
    }
}

/// The screen while the windows load. It goes when this does
pub struct Waiting {
    cover: Box<dyn Cover>,
    folder: PathBuf,
    since: Instant,
    told: bool,
    stopped: bool,
}

/// What a look at the screen asks of the starter
#[derive(Debug, Default)]
pub struct Look {
    /// Tell every window `SHOW`
    pub tell: bool,
    /// The screen is done with
    pub over: bool,
}

impl Waiting {
    pub fn new(cover: Box<dyn Cover>, folder: &Path) -> Waiting {
        Waiting { cover, folder: folder.to_path_buf(), since: Instant::now(), told: false, stopped: false }
    }

    /// Whether the player closed the screen
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    pub fn look(&mut self, players: usize, ended: bool) -> Look {
        let (drawn, shown) = (count(&self.folder, DRAWN, players), count(&self.folder, SHOWN, players));
        match step(self.cover.asked(), ended, self.since.elapsed(), drawn, shown, players, self.told) {
            Step::Stay => Look::default(),
            Step::Show => {
                self.told = true;
                Look { tell: true, over: false }
            }
            // One that went early leaves no window unseen
            Step::Go => Look { tell: !self.told, over: true },
            Step::Stop => {
                self.stopped = true;
                Look::default()
            }
        }
    }
}

/// A window's side: what it has said of itself
#[derive(Default)]
pub struct Held {
    drawn: bool,
    called: bool,
    shown: bool,
}

impl Held {
    /// After each frame is put up. `told`: the starter has said to be seen, now or before. Whether the window is to be
    /// shown now
    pub fn after_frame(&mut self, folder: &Path, place: usize, told: bool) -> bool {
        let say = |what| {
            if let Err(e) = std::fs::write(file(folder, what, place), "") {
                eprintln!("split screen: the starter could not be told: {e}");
            }
        };
        if !self.drawn {
            self.drawn = true;
            say(DRAWN);
        } else if self.called && !self.shown {
            self.shown = true;
            say(SHOWN);
        }
        let show = told && !self.called;
        self.called |= told;
        show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_secs(1);

    #[test]
    fn the_screen_stays_until_every_window_has_drawn_and_then_until_every_one_is_seen() {
        assert_eq!(step(false, false, SOON, 0, 0, 2, false), Step::Stay);
        assert_eq!(step(false, false, SOON, 1, 0, 2, false), Step::Stay);
        assert_eq!(step(false, false, SOON, 2, 0, 2, false), Step::Show);
        assert_eq!(step(false, false, SOON, 2, 1, 2, true), Step::Stay, "told once");
        assert_eq!(step(false, false, SOON, 2, 2, 2, true), Step::Go);
    }

    #[test]
    fn it_goes_when_a_window_or_the_server_has_ended_and_after_its_time() {
        assert_eq!(step(false, true, SOON, 0, 0, 2, false), Step::Go);
        assert_eq!(step(false, false, LIMIT, 1, 0, 2, false), Step::Go);
        assert_eq!(step(false, false, LIMIT, 2, 1, 2, true), Step::Go);
    }

    #[test]
    fn closing_it_ends_the_start_whatever_else_is_so() {
        assert_eq!(step(true, false, SOON, 0, 0, 2, false), Step::Stop);
        assert_eq!(step(true, true, LIMIT, 2, 2, 2, true), Step::Stop);
    }

    #[test]
    fn a_window_says_it_has_drawn_and_that_it_is_seen_once_told() {
        let dir = tempfile::tempdir().unwrap();
        let said = || (count(dir.path(), DRAWN, 2), count(dir.path(), SHOWN, 2));
        let mut held = Held::default();
        assert!(!held.after_frame(dir.path(), 1, false));
        assert_eq!(said(), (1, 0));
        assert!(!held.after_frame(dir.path(), 1, false), "it waits");
        assert!(held.after_frame(dir.path(), 1, true), "shown now");
        assert_eq!(said(), (1, 0), "not seen before its next frame");
        assert!(!held.after_frame(dir.path(), 1, false));
        assert_eq!(said(), (1, 1));
        forget(dir.path(), 2);
        assert_eq!(said(), (0, 0), "another hunt counts anew");
    }

    // Told before its first frame was drawn: a screen that went on its time limit
    #[test]
    fn a_window_told_early_is_shown_at_its_first_frame() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Held::default().after_frame(dir.path(), 0, true));
    }
}
