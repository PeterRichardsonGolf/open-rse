//! The movies the menus play: which files, when, what skips one, where it is drawn and by what
//! clock. The playing itself (sound, picture) is the program's.

use std::collections::VecDeque;
use std::path::PathBuf;

use super::{Effect, Shell};
use crate::binds::Input;

/// The two at a start, the one at the campaign's end and the one after its credits, in `video/`
pub const START_MOVIES: [&str; 2] = ["splash.mpg", "bointro.mpg"];
pub const END_MOVIE: &str = "boendgame.mpg";
pub const FINAL_MOVIE: &str = "bofinal.mpg";

/// What ends the movie that plays
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skip {
    /// Letting go of any key or button, or a step of the wheel
    Release,
    /// The left mouse button (or the pad's A, which clicks) going down
    LeftPress,
}

/// The movie playing and those that follow it
pub struct Movies {
    skip: Skip,
    path: PathBuf,
    /// One more for each movie, so that the player knows a new one from the last
    serial: u32,
    rest: VecDeque<&'static str>,
    /// What has gone down during this movie
    down: Vec<Input>,
}

impl Shell {
    /// The original's Show Movies setting (`PlayIntroMovie`), on unless it says otherwise. It
    /// turns only the two movies of a start off.
    pub fn show_movies(&self) -> bool {
        self.registry.get("PlayIntroMovie").and_then(|v| v.as_bool()).unwrap_or(true)
    }

    /// The movies of a start that goes to the main menu
    pub fn play_start_movies(&mut self) {
        if self.show_movies() {
            self.play_movies(&START_MOVIES, Skip::Release);
        }
    }

    /// Plays `names` one after the other over the screen that is up
    pub(super) fn play_movies(&mut self, names: &[&'static str], skip: Skip) {
        let names = if self.movies_off { &[] } else { names };
        // The main menu and its music come after its movies, and no music goes on under the last
        // movie before the program ends
        if self.screen == "main_menu" || self.quit_after_movies {
            self.effects.retain(|e| !matches!(e, Effect::Music { .. }));
            self.cd_stop();
        }
        self.movies = Some(Movies { skip, path: PathBuf::new(), serial: self.movie_serial, rest: names.iter().copied().collect(), down: Vec::new() });
        self.movie_over();
    }

    /// The movie to show now, and its number
    pub fn movie(&self) -> Option<(&std::path::Path, u32)> {
        self.movies.as_ref().map(|m| (m.path.as_path(), m.serial))
    }

    /// The movie has ended or was skipped: the next one, else the screen it stood over
    pub fn movie_over(&mut self) {
        let Some(mut movies) = self.movies.take() else { return };
        if let Some(name) = movies.rest.pop_front() {
            match self.assets.dp.find(&format!("video/{name}")) {
                Some(path) => {
                    self.movie_serial += 1;
                    movies.serial = self.movie_serial;
                    movies.path = path;
                    movies.down.clear();
                    self.movies = Some(movies);
                    return;
                }
                None => println!("movie: no video/{name}"),
            }
        }
        self.after_movies();
    }

    /// The movie cannot be opened or read: said, and nothing more of it or after it
    pub fn movie_failed(&mut self, why: &str) {
        if let Some(movies) = self.movies.take() {
            println!("movie: {}: {why}", movies.path.display());
            self.after_movies();
        }
    }

    fn after_movies(&mut self) {
        self.screen_time = 0.0;
        if std::mem::take(&mut self.quit_after_movies) {
            self.effects.push(Effect::Quit);
        }
        if std::mem::take(&mut self.moved_under_movie) {
            self.pointer_moved(self.pointer);
        }
        if self.screen == "main_menu" {
            self.play_menu_music();
        }
    }

    /// A key or button while a movie plays; false when none does
    pub fn movie_input(&mut self, input: Input, down: bool) -> bool {
        let Some(movies) = self.movies.as_mut() else { return false };
        // A stick pushed or let go is no button
        if input.is_stick() {
            return true;
        }
        let wheel = matches!(input, Input::WheelUp | Input::WheelDown);
        let over = match movies.skip {
            // Only what went down during this movie: the release of the press that led here
            // does not take it away
            // A step of the wheel has no release
            Skip::Release if wheel => true,
            Skip::Release if down => {
                movies.down.push(input);
                false
            }
            Skip::Release => movies.down.contains(&input),
            Skip::LeftPress => down && matches!(input, Input::Mouse1 | Input::PadA),
        };
        if over {
            self.movie_over();
        }
        true
    }

    /// A step of the wheel while a movie plays; false when none does
    pub(super) fn movie_wheel(&mut self) -> bool {
        let Some(movies) = self.movies.as_ref() else { return false };
        if movies.skip == Skip::Release {
            self.movie_over();
        }
        true
    }

    /// Where a movie of `size` pixels goes on a display of `framebuffer` pixels: at its own size
    /// in the middle, or with the `movie_fit` setting as large as the display takes it in its own shape
    pub fn movie_rect(&self, size: (usize, usize), framebuffer: [i32; 2]) -> [f32; 4] {
        let fit = matches!(self.cvars.get("movie_fit"), Some(super::Cvar::Bool(true)));
        rect(size, framebuffer, fit)
    }
}

fn rect(size: (usize, usize), framebuffer: [i32; 2], fit: bool) -> [f32; 4] {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let (fw, fh) = (framebuffer[0] as f32, framebuffer[1] as f32);
    let scale = if fit { (fw / w).min(fh / h) } else { 1.0 };
    let (w, h) = ((w * scale).round(), (h * scale).round());
    [((fw - w) / 2.0).floor(), ((fh - h) / 2.0).floor(), w, h]
}

/// The longest the sound may stand still, in seconds, before the real clock takes over
const STALL: f64 = 0.5;
/// The most the real clock runs on between two takings of sound
const AHEAD: f64 = 0.1;

/// A movie's time: the sound's while sound is taken, else the real clock's
#[derive(Default)]
pub struct Clock {
    /// The sound's time when it last moved, and the real time then
    sound: f64,
    at: f64,
    last: f64,
}

impl Clock {
    /// The movie's time at real time `real` (seconds from its start), `sound` being how much
    /// sound has been taken, or None when there is none or no more of it
    pub fn read(&mut self, real: f64, sound: Option<f64>) -> f64 {
        if let Some(s) = sound.filter(|s| *s > self.sound) {
            (self.sound, self.at) = (s, real);
        }
        let since = (real - self.at).max(0.0);
        let time = match sound {
            // Sound is taken in pieces: the real clock fills in between them
            Some(_) if since < STALL => self.sound + since.min(AHEAD),
            _ => self.sound + since,
        };
        self.last = self.last.max(time);
        self.last
    }
}
