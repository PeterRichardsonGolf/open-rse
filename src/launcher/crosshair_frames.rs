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

/// A picture rr is to take: where it goes, the settings it is taken with and the file they are written to, and rr's
/// words, which write it as `<out>.part.png`
pub struct Shot {
    pub out: PathBuf,
    pub config: PathBuf,
    pub settings: String,
    pub args: Vec<OsString>,
}

type Held = std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>;

/// How long one picture may take before its run is taken to hang
const LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

fn held(run: &Held) -> std::sync::MutexGuard<'_, Option<std::process::Child>> {
    run.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends a run this program started, and takes it off the system's list
fn end(run: &mut Option<std::process::Child>) {
    if let Some(mut child) = run.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Starts `command` unless the maker has stopped, and waits for it no longer than `limit`: true when it ran well
fn run_one(command: &mut std::process::Command, under_way: &Held, stopped: &std::sync::atomic::AtomicBool, limit: std::time::Duration) -> bool {
    let stop = || stopped.load(std::sync::atomic::Ordering::Relaxed);
    {
        // Held while starting, so that a stop either finds the run or is seen here
        let mut run = held(under_way);
        if stop() {
            return false;
        }
        let Ok(child) = command.spawn() else { return false };
        *run = Some(child);
    }
    let began = std::time::Instant::now();
    loop {
        {
            let mut run = held(under_way);
            let Some(child) = run.as_mut() else { return false };
            if let Ok(Some(status)) = child.try_wait() {
                run.take();
                return status.success();
            }
            if stop() || began.elapsed() >= limit {
                end(&mut run);
                return false;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Takes the frames that are missing, one after the other on its own thread
pub struct Maker {
    done: mpsc::Receiver<usize>,
    /// Set to stop: no view is begun after it
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The picture run under way, to end it when the maker stops
    under_way: Held,
    /// Each view: its frame was tried (made or not)
    pub tried: Vec<bool>,
    /// The folder they are for
    pub dir: PathBuf,
}

impl Maker {
    /// Starts taking every missing frame of `dir` at the field of view `fov`; `wake` is called after each
    pub fn start(rr: PathBuf, game_dir: Option<PathBuf>, dir: PathBuf, size: [u32; 2], fov: f32, wake: impl Fn() + Send + 'static) -> Maker {
        let shots = VIEWS
            .iter()
            .enumerate()
            .map(|(k, v)| {
                let out = path(&dir, k);
                let args = command_line(v, game_dir.as_deref(), size, &out.with_extension("part.png"));
                Shot { out, config: dir.join(SETTINGS), settings: format!("fov {fov}\n"), args }
            })
            .collect();
        Maker::run(rr, dir, shots, wake)
    }

    /// Takes the `shots` of `dir` that are missing, one after the other
    pub fn run(rr: PathBuf, dir: PathBuf, shots: Vec<Shot>, wake: impl Fn() + Send + 'static) -> Maker {
        Maker::run_within(rr, dir, shots, LIMIT, wake)
    }

    /// `run`, each picture given `limit`
    pub fn run_within(rr: PathBuf, dir: PathBuf, shots: Vec<Shot>, limit: std::time::Duration, wake: impl Fn() + Send + 'static) -> Maker {
        let (tx, done) = mpsc::channel();
        let tried = shots.iter().map(|s| s.out.exists()).collect();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = stop.clone();
        let of = dir.clone();
        let under_way = Held::default();
        let running = under_way.clone();
        std::thread::spawn(move || {
            for (k, shot) in shots.iter().enumerate() {
                if stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let out = &shot.out;
                if !out.exists() && std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&shot.config, &shot.settings).is_ok() {
                    // Written beside it first, so a frame is either whole or not there
                    let part = out.with_extension("part.png");
                    let mut command = std::process::Command::new(&rr);
                    crate::own_console::quiet(&mut command)
                        .args(&shot.args)
                        .env("RR_SOUND_NULL", "1")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    let made = run_one(&mut command, &running, &stopped, limit);
                    if made && part.exists() {
                        let _ = std::fs::rename(&part, out);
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
        Maker { done, stop, under_way, tried, dir: of }
    }

    /// Stops taking frames: the run under way is ended, no other is begun
    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        end(&mut held(&self.under_way));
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

    /// An rr that notes its process and then takes a long time
    #[cfg(unix)]
    fn slow_rr(dir: &Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let (rr, pid) = (dir.join("slow-rr"), dir.join("pid"));
        std::fs::write(&rr, format!("#!/bin/sh\necho $$ > {}\nexec sleep 30\n", pid.display())).unwrap();
        std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
        (rr, pid)
    }

    #[cfg(unix)]
    fn started(pid: &Path) -> PathBuf {
        for _ in 0..500 {
            if let Some(n) = std::fs::read_to_string(pid).ok().filter(|t| t.ends_with('\n')) {
                return Path::new("/proc").join(n.trim());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the picture run never started");
    }

    #[cfg(unix)]
    #[test]
    fn dropping_the_maker_ends_the_picture_under_way() {
        let dir = tempfile::tempdir().unwrap();
        let (rr, pid) = slow_rr(dir.path());
        let m = Maker::start(rr, None, dir.path().join("frames"), [64, 48], 90.0, || {});
        let process = started(&pid);
        drop(m);
        assert!(!process.exists(), "the run lives on");
    }

    #[cfg(unix)]
    #[test]
    fn a_picture_run_that_hangs_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let (rr, pid) = slow_rr(dir.path());
        let frames = dir.path().join("frames");
        let out = path(&frames, 0);
        let shot = Shot { out, config: frames.join(SETTINGS), settings: String::new(), args: Vec::new() };
        let mut m = Maker::run_within(rr, frames, vec![shot], std::time::Duration::from_millis(300), || {});
        let process = started(&pid);
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(m.poll() && !process.exists(), "still waiting on the run");
    }
}
