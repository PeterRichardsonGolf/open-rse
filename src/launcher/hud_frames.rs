//! The HUD page's look pictures: rr takes them from the user's own files the first time the page opens, as it takes
//! the crosshair page's backgrounds, and they stay in the user data folder (the launcher ships no game art)
//! (par+: hud_style)

use super::crosshair_frames::{Maker, Shot};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The pictures: the modern HUD, no HUD, and the classic strip in one piece
pub const NAMES: [&str; 3] = ["modern", "bare", "strip"];
pub const MODERN: usize = 0;
pub const BARE: usize = 1;
pub const STRIP: usize = 2;

/// The pictures' folder for this install, screen and the video mode the strip is drawn in
pub fn dir(user: &Path, root: &Path, size: [u32; 2], mode: [u32; 2]) -> PathBuf {
    user.join("hud-frames").join(crate::datapath::install_key(root)).join(format!("{}x{}-{}x{}", size[0], size[1], mode[0], mode[1]))
}

pub fn path(dir: &Path, k: usize) -> PathBuf {
    dir.join(format!("{}.png", NAMES[k]))
}

/// The settings the picture `k` is taken with
pub fn settings(k: usize, mode: [u32; 2]) -> String {
    let own = match k {
        MODERN => "hud_style modern\n",
        STRIP => "hud_style original\nhud_strip overlay\nhud_strip_scale 1\nhud_strip_opacity 1\n",
        _ => "",
    };
    format!("video_resolution {}x{}\n{own}", mode[0], mode[1])
}

/// The words rr is started with to take the picture `k` at `size` into `out`, its settings in `config`
pub fn command_line(k: usize, game_dir: Option<&Path>, size: [u32; 2], out: &Path, config: &Path) -> Vec<OsString> {
    // The crosshair page's first view
    let level = super::crosshair_frames::VIEWS[0].level;
    let mut w: Vec<OsString> = vec!["--level".into(), level.into(), "--resolution".into(), format!("{}x{}", size[0], size[1]).into(), "--first-person".into()];
    if k == BARE {
        w.push("--no-hud".into());
    }
    w.extend(["--screenshot".into(), out.as_os_str().to_owned(), "--config".into(), config.as_os_str().to_owned()]);
    if let Some(g) = game_dir {
        w.extend(["--game-dir".into(), g.as_os_str().to_owned()]);
    }
    w
}

/// Takes the pictures of `dir` that are missing
pub fn take(rr: PathBuf, game_dir: Option<PathBuf>, dir: PathBuf, size: [u32; 2], mode: [u32; 2], wake: impl Fn() + Send + 'static) -> Maker {
    let shots = (0..NAMES.len())
        .map(|k| {
            let out = path(&dir, k);
            let config = dir.join(format!("{}.cfg", NAMES[k]));
            let args = command_line(k, game_dir.as_deref(), size, &out.with_extension("part.png"), &config);
            Shot { out, config, settings: settings(k, mode), args }
        })
        .collect();
    Maker::run(rr, dir, shots, wake)
}

pub fn all_made(dir: &Path) -> bool {
    (0..NAMES.len()).all(|k| path(dir, k).exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bare_picture_is_taken_without_a_hud_and_each_in_its_own_settings() {
        let words = |k| command_line(k, None, [1920, 1080], Path::new("f/o.png"), Path::new("f/o.cfg")).into_iter().map(|w| w.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert!(words(BARE).contains(&"--no-hud".to_string()));
        assert!(!words(MODERN).contains(&"--no-hud".to_string()) && !words(STRIP).contains(&"--no-hud".to_string()));
        assert_eq!(settings(STRIP, [640, 480]), "video_resolution 640x480\nhud_style original\nhud_strip overlay\nhud_strip_scale 1\nhud_strip_opacity 1\n");
        assert_eq!(settings(MODERN, [800, 600]), "video_resolution 800x600\nhud_style modern\n");
    }
}
