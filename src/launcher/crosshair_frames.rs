//! The crosshair page's stage backgrounds (PLAN-launcher-crosshair Q2): three views of the install's own levels, taken
//! by `rr` itself without its HUD at the game's window size the first time the page opens, kept in the user data folder
//! (the launcher ships no game art). The views are the launcher's own choice.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// A view: the level, which way it looks (none: the level's own start), and the name the page shows
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub level: &'static str,
    pub yaw: Option<f32>,
    pub name: &'static str,
}

pub const VIEWS: [View; 3] = [
    View { level: "BT09", yaw: None, name: "Day street" },
    View { level: "BT02", yaw: Some(90.0), name: "Night garden" },
    View { level: "CL08", yaw: None, name: "Dusk yard" },
];

/// The frames' folder in the user data folder, one for each install (`root`: another install's levels look otherwise),
/// window size and field of view: a frame is shown a pixel of it a pixel of the game's
pub fn dir(user: &Path, root: &Path, size: [u32; 2], fov: f32) -> PathBuf {
    user.join("crosshair-frames").join(crate::datapath::install_key(root)).join(format!("{}x{}-{fov}", size[0], size[1]))
}

/// The settings `rr` takes the frames with, in a file of the frames' folder: a run for a picture reads no other
const SETTINGS: &str = "frames.cfg";

/// The `k`-th view's frame
pub fn path(dir: &Path, k: usize) -> PathBuf {
    dir.join(format!("{k}.png"))
}

/// The words `rr` is started with to take `v` at `size` into `out`
pub fn command_line(v: &View, game_dir: Option<&Path>, size: [u32; 2], out: &Path) -> Vec<OsString> {
    let mut w: Vec<OsString> = vec![
        "--level".into(), v.level.into(),
        "--resolution".into(), format!("{}x{}", size[0], size[1]).into(),
        "--no-hud".into(), "--first-person".into(),
    ];
    if let Some(y) = v.yaw {
        w.extend(["--yaw".into(), format!("{y}").into()]);
    }
    w.extend(["--screenshot".into(), out.as_os_str().to_owned()]);
    if let Some(d) = out.parent() {
        w.extend(["--config".into(), d.join(SETTINGS).into_os_string()]);
    }
    if let Some(g) = game_dir {
        w.extend(["--game-dir".into(), g.as_os_str().to_owned()]);
    }
    w
}

/// Takes the frames that are missing, one after the other on its own thread
pub struct Maker {
    done: mpsc::Receiver<usize>,
    /// Set to stop: no view is begun after it
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Each view: its frame was tried (made or not)
    pub tried: Vec<bool>,
    /// The folder they are for
    pub dir: PathBuf,
}

impl Maker {
    /// Starts taking every missing frame of `dir` at the field of view `fov`; `wake` is called after each
    pub fn start(rr: PathBuf, game_dir: Option<PathBuf>, dir: PathBuf, size: [u32; 2], fov: f32, wake: impl Fn() + Send + 'static) -> Maker {
        let (tx, done) = mpsc::channel();
        let tried = (0..VIEWS.len()).map(|k| path(&dir, k).exists()).collect();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let of = dir.clone();
        std::thread::spawn(move || {
            for (k, v) in VIEWS.iter().enumerate() {
                if stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let out = path(&dir, k);
                if !out.exists() && std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join(SETTINGS), format!("fov {fov}\n")).is_ok() {
                    // Written beside it first, so a frame is either whole or not there
                    let part = out.with_extension("part.png");
                    let made = std::process::Command::new(&rr)
                        .args(command_line(v, game_dir.as_deref(), size, &part))
                        .env("RR_SOUND_NULL", "1")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success());
                    if made && part.exists() {
                        let _ = std::fs::rename(&part, &out);
                    } else {
                        let _ = std::fs::remove_file(&part);
                    }
                }
                if tx.send(k).is_err() {
                    break;
                }
                wake();
            }
        });
        Maker { done, stop, tried, dir: of }
    }

    /// Stops taking frames: the view being taken ends, no other is begun
    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Takes in the views tried since the last call; true when one was
    pub fn poll(&mut self) -> bool {
        let mut any = false;
        for k in self.done.try_iter() {
            if let Some(t) = self.tried.get_mut(k) {
                *t = true;
                any = true;
            }
        }
        any
    }

    /// Whether every view was tried (a stopped maker counts as done)
    pub fn finished(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Relaxed) || self.tried.iter().all(|t| *t)
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Whether every view's frame is in `dir`
pub fn all_made(dir: &Path) -> bool {
    (0..VIEWS.len()).all(|k| path(dir, k).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rr_takes_each_view_without_its_hud_at_the_games_size() {
        let words = |v: &View, g: Option<&Path>| command_line(v, g, [1920, 1080], Path::new("f/o.png")).into_iter().map(|w| w.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(words(&VIEWS[0], Some(Path::new("g"))), ["--level", "BT09", "--resolution", "1920x1080", "--no-hud", "--first-person", "--screenshot", "f/o.png", "--config", "f/frames.cfg", "--game-dir", "g"]);
        assert_eq!(words(&VIEWS[1], None), ["--level", "BT02", "--resolution", "1920x1080", "--no-hud", "--first-person", "--yaw", "90", "--screenshot", "f/o.png", "--config", "f/frames.cfg"]);
        assert_eq!(path(Path::new("/u/crosshair-frames"), 2), PathBuf::from("/u/crosshair-frames/2.png"));
        assert!(dir(Path::new("/u"), Path::new("/g"), [64, 48], 90.0).starts_with("/u/crosshair-frames"));
    }

    #[test]
    fn a_stopped_maker_takes_no_more_views() {
        let dir = tempfile::tempdir().unwrap();
        let rr = dir.path().join("rr");
        let log = dir.path().join("log");
        std::fs::write(&rr, format!("#!/bin/sh\necho run >> {}\nsleep 0.4\n", log.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let m = Maker::start(rr, None, dir.path().join("frames"), [64, 48], 90.0, || {});
        std::thread::sleep(std::time::Duration::from_millis(100));
        m.stop();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let runs = std::fs::read_to_string(&log).map(|t| t.lines().count()).unwrap_or(0);
        assert!(runs <= 1, "{runs} views taken after the stop");
    }

    #[test]
    fn each_install_keeps_its_own_frames() {
        let user = Path::new("/u");
        let of = |g: &str, size, fov| dir(user, Path::new(g), size, fov);
        assert_ne!(of("/games/a", [64, 48], 90.0), of("/games/b", [64, 48], 90.0));
        // And each window size and field of view its own
        assert_ne!(of("/games/a", [64, 48], 90.0), of("/games/a", [96, 48], 90.0));
        assert_ne!(of("/games/a", [64, 48], 90.0), of("/games/a", [64, 48], 75.0));
    }
}
