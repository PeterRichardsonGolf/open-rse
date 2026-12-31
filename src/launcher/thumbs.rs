//! Pictures for the missions the game ships none for (most multiplayer maps): `rr` renders the
//! mission's start, hidden and without the HUD, and the picture is kept in the cache folder, so
//! each is made once. One is made at a time, in the background, as the list shows them.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// The size the pictures are rendered at (the game's briefing pictures are 4:3)
pub const SIZE: [u32; 2] = [480, 360];

/// The folder the pictures are kept in: `rogue-reborn/launcher-thumbs` in the cache folder, beside
/// the tactical maps' cache
pub fn dir() -> Option<PathBuf> {
    crate::sim::tactical::cache::dir()?.parent().map(|d| d.join("launcher-thumbs"))
}

/// The folder in `dir` for the pictures of the game whose folders are `roots`, in their order: another install, or the
/// same with other mods on, may have another level under the same name
pub fn set_dir(dir: &Path, roots: &[PathBuf]) -> PathBuf {
    let mut all = Vec::new();
    for root in roots {
        all.extend_from_slice(std::path::absolute(root).as_deref().unwrap_or(root).to_string_lossy().as_bytes());
        all.push(0);
    }
    dir.join(super::uniform::short_hash(&all))
}

/// The picture of `mission` in `dir`
pub fn path_in(dir: &Path, mission: &str) -> PathBuf {
    dir.join(format!("{}.png", mission.to_lowercase()))
}

/// The words `rr` is started with to render `mission` to `out`
pub fn command_line(mission: &str, game_dir: Option<&Path>, out: &Path) -> Vec<OsString> {
    let mut words: Vec<OsString> = vec![
        "--mission".into(), mission.into(),
        "--resolution".into(), format!("{}x{}", SIZE[0], SIZE[1]).into(),
        "--no-hud".into(),
        "--screenshot".into(), out.as_os_str().to_owned(),
    ];
    if let Some(g) = game_dir {
        words.extend(["--game-dir".into(), g.as_os_str().to_owned()]);
    }
    words
}

/// A PNG as RGBA: its width, height and pixels
pub fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png_reader::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png_reader::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let n = info.width as usize * info.height as usize;
    let rgba = match info.color_type {
        png_reader::ColorType::Rgba => buf.get(..n * 4)?.to_vec(),
        png_reader::ColorType::Rgb => buf.chunks_exact(3).take(n).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// How long rr may take over one picture
const LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// How often a held renderer looks whether it has been let go
const HELD_LOOK: std::time::Duration = std::time::Duration::from_millis(100);

/// Renders the pictures asked for, one at a time, on its own thread
pub struct Renderer {
    asked: HashSet<String>,
    tx: mpsc::Sender<String>,
    done: mpsc::Receiver<String>,
    /// Set while no picture is to be started (`hold`)
    held: Arc<AtomicBool>,
}

impl Renderer {
    /// Starts the thread: `rr` is the program, `wake` is called after each picture
    pub fn start(rr: PathBuf, game_dir: Option<PathBuf>, dir: PathBuf, wake: impl Fn() + Send + 'static) -> Renderer {
        Renderer::start_within(rr, game_dir, dir, LIMIT, wake)
    }

    /// `start`, a picture not made within `limit` given up
    fn start_within(rr: PathBuf, game_dir: Option<PathBuf>, dir: PathBuf, limit: std::time::Duration, wake: impl Fn() + Send + 'static) -> Renderer {
        let (tx, rx) = mpsc::channel::<String>();
        let (dtx, done) = mpsc::channel();
        let held = Arc::new(AtomicBool::new(false));
        let hold = held.clone();
        std::thread::spawn(move || {
            for mission in rx {
                while hold.load(Ordering::Relaxed) {
                    std::thread::sleep(HELD_LOOK);
                }
                let out = path_in(&dir, &mission);
                if !out.exists() && std::fs::create_dir_all(&dir).is_ok() {
                    // Written beside it first, so a picture is either whole or not there
                    let part = out.with_extension("part.png");
                    let mut cmd = std::process::Command::new(&rr);
                    cmd.args(command_line(&mission, game_dir.as_deref(), &part))
                        .env("RR_SOUND_NULL", "1")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    let made = super::uniform::run_bounded(&mut cmd, limit).is_ok();
                    if made && part.exists() {
                        let _ = std::fs::rename(&part, &out);
                    } else {
                        let _ = std::fs::remove_file(&part);
                    }
                }
                if dtx.send(mission).is_err() {
                    break;
                }
                wake();
            }
        });
        Renderer { asked: HashSet::new(), tx, done, held }
    }

    /// While held no picture is started, so that a game loading has the machine; one already
    /// under way is finished, and what was asked for is made once let go
    pub fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
    }

    pub fn held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    /// Asks for `mission`'s picture; true the first time it is asked for
    pub fn ask(&mut self, mission: &str) -> bool {
        if !self.asked.insert(mission.to_lowercase()) {
            return false;
        }
        let _ = self.tx.send(mission.to_string());
        true
    }

    /// The missions whose rendering ended since the last call (made or not)
    pub fn finished(&self) -> Vec<String> {
        self.done.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_missions_picture_has_one_file_whatever_the_case() {
        let d = Path::new("/c/thumbs");
        assert_eq!(path_in(d, "MP_BO_Arena_lwf"), PathBuf::from("/c/thumbs/mp_bo_arena_lwf.png"));
        assert_eq!(path_in(d, "mp_bo_arena_LWF"), path_in(d, "MP_BO_Arena_lwf"));
    }

    #[test]
    fn rr_renders_the_mission_hidden_without_the_hud() {
        let words: Vec<String> = command_line("MP_BO_Arena_lwf", Some(Path::new("g")), Path::new("o.png")).into_iter().map(|w| w.to_string_lossy().into_owned()).collect();
        assert_eq!(words, ["--mission", "MP_BO_Arena_lwf", "--resolution", "480x360", "--no-hud", "--screenshot", "o.png", "--game-dir", "g"]);
        let alone: Vec<String> = command_line("x", None, Path::new("o.png")).into_iter().map(|w| w.to_string_lossy().into_owned()).collect();
        assert!(!alone.iter().any(|w| w == "--game-dir"));
    }

    #[test]
    fn a_png_reads_back_as_rgba() {
        let mut bytes = Vec::new();
        {
            let mut enc = png_reader::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png_reader::ColorType::Rgb);
            enc.set_depth(png_reader::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&[255, 0, 0, 0, 0, 255]).unwrap();
        }
        assert_eq!(decode(&bytes), Some((2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255])));
        assert_eq!(decode(b"not a png"), None);
    }

    /// A stand-in for `rr` that writes the file named after --screenshot (or fails for "bad")
    fn fake_rr(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("fake-rr");
        std::fs::write(&p, "#!/bin/sh\nfor a; do case $prev in --screenshot) out=$a;; --mission) m=$a;; esac; prev=$a; done\n[ \"$m\" = bad ] && exit 2\nprintf x > \"$out\"\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn wait(r: &Renderer, n: usize) -> Vec<String> {
        let mut got = Vec::new();
        let start = Instant::now();
        while got.len() < n && start.elapsed() < Duration::from_secs(60) {
            got.extend(r.finished());
            std::thread::sleep(Duration::from_millis(10));
        }
        got
    }

    #[test]
    fn each_picture_is_asked_for_once_and_made_once() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("thumbs");
        let mut r = Renderer::start(fake_rr(tmp.path()), None, out.clone(), || {});
        assert!(r.ask("MP_A"));
        assert!(!r.ask("MP_A"), "a second ask makes nothing more");
        assert!(r.ask("bad"));
        let mut got = wait(&r, 2);
        got.sort();
        assert_eq!(got, ["MP_A", "bad"]);
        assert!(path_in(&out, "MP_A").exists());
        // A mission rr could not render leaves no file, and no half-written one
        assert!(!path_in(&out, "bad").exists());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    }

    #[test]
    fn no_picture_is_started_while_the_renderer_is_held() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("thumbs");
        let mut r = Renderer::start(fake_rr(tmp.path()), None, out.clone(), || {});
        r.hold(true);
        assert!(r.ask("MP_A"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(r.finished().is_empty() && !path_in(&out, "MP_A").exists(), "held, nothing is made");
        r.hold(false);
        assert_eq!(wait(&r, 1), ["MP_A"]);
        assert!(path_in(&out, "MP_A").exists(), "and what was asked for is made once let go");
    }

    #[test]
    fn a_picture_that_hangs_is_given_up_and_the_next_is_made() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("thumbs");
        let rr = tmp.path().join("slow-rr");
        std::fs::write(&rr, "#!/bin/sh\nfor a; do case $prev in --screenshot) out=$a;; --mission) m=$a;; esac; prev=$a; done\n[ \"$m\" = hangs ] && exec sleep 30\nprintf x > \"$out\"\n").unwrap();
        std::fs::set_permissions(&rr, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut r = Renderer::start_within(rr, None, out.clone(), Duration::from_millis(500), || {});
        r.ask("hangs");
        r.ask("MP_A");
        assert_eq!(wait(&r, 2), ["hangs", "MP_A"]);
        assert!(!path_in(&out, "hangs").exists() && path_in(&out, "MP_A").exists());
    }

    #[test]
    fn each_install_and_each_set_of_mods_keeps_its_own_pictures() {
        let of = |roots: &[&str]| set_dir(Path::new("/c/thumbs"), &roots.iter().map(PathBuf::from).collect::<Vec<_>>());
        let plain = of(&["/games/a/data"]);
        assert_eq!(plain, of(&["/games/a/data"]));
        assert!(plain.starts_with("/c/thumbs"));
        assert_ne!(plain, of(&["/games/b/data"]), "another install");
        assert_ne!(plain, of(&["/games/a/mods/x", "/games/a/data"]), "a mod that may have the level too");
    }

    #[test]
    fn a_picture_already_made_is_not_made_again() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("thumbs");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(path_in(&out, "MP_A"), "old").unwrap();
        let mut r = Renderer::start(fake_rr(tmp.path()), None, out.clone(), || {});
        r.ask("MP_A");
        assert_eq!(wait(&r, 1), ["MP_A"]);
        assert_eq!(std::fs::read_to_string(path_in(&out, "MP_A")).unwrap(), "old");
    }
}
