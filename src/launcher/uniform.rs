//! The GEAR screen's UNIFORM slot, as data: the figure in a uniform's picture, the weight tabs from the armour files'
//! names, the armour rows a uniform's armour file gives, and the pattern word of a uniform's name. The launcher's own
//! design (par+: launcher_uniform); every value shown is read from the game's files.

/// A pixel is the black ground while each of its red, green and blue is under this (par+: launcher_uniform, the
/// approved mock's ground limit)
pub const BLACK_LIMIT: u8 = 14;

/// A box of a picture's pixels: left, top, right, bottom (the right and the bottom just past the last pixel)
pub type PixelBox = [u32; 4];

/// The figure of a uniform picture: the bounds of its pixels that are not black, the whole picture when it is all black
pub fn figure_box(rgba: &[u8], w: u32, h: u32) -> PixelBox {
    let whole = [0, 0, w, h];
    if rgba.len() < (w as usize) * (h as usize) * 4 {
        return whole;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if rgba[i..i + 3].iter().any(|c| *c >= BLACK_LIMIT) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 || y1 <= y0 { whole } else { [x0, y0, x1, y1] }
}

/// Where a figure `fig` (a `figure_box`) is drawn in a well `well` (left, top, width, height in points): as tall as the
/// well (no wider than it), centred across, its feet on the well's foot. With `ppp` the screen's pixels per point:
/// whether it is drawn nearest (a whole multiple of its pixels) or smoothed. Its rectangle (left, top, width, height)
pub fn figure_fit(fig: PixelBox, well: [f32; 4], ppp: f32) -> ([f32; 4], bool) {
    let fw = fig[2].saturating_sub(fig[0]).max(1) as f32;
    let fh = fig[3].saturating_sub(fig[1]).max(1) as f32;
    let k = (well[3] / fh).min(well[2] / fw);
    let (w, h) = (fw * k, fh * k);
    let px = k * ppp;
    let nearest = px >= 1.0 && (px - px.round()).abs() < 1e-3;
    ([well[0] + (well[2] - w) / 2.0, well[1] + well[3] - h, w, h], nearest)
}

/// Where a picture's figure `fig` (a `figure_box`) is drawn in `area` (left, top, width, height): as large as fits, no
/// larger than `most` points a pixel, centred. Its rectangle
pub fn fit_in(fig: PixelBox, area: [f32; 4], most: f32) -> [f32; 4] {
    let fw = fig[2].saturating_sub(fig[0]).max(1) as f32;
    let fh = fig[3].saturating_sub(fig[1]).max(1) as f32;
    let k = (area[2] / fw).min(area[3] / fh).min(most);
    let (w, h) = (fw * k, fh * k);
    [area[0] + (area[2] - w) / 2.0, area[1] + (area[3] - h) / 2.0, w, h]
}

/// Makes a picture's black ground clear: every pixel whose red, green and blue are each under `BLACK_LIMIT`
pub fn clear_black(rgba: &mut [u8]) {
    for c in rgba.chunks_exact_mut(4) {
        if c[..3].iter().all(|v| *v < BLACK_LIMIT) {
            c[3] = 0;
        }
    }
}

/// The weight word of an armour file: its name's first word before `_` (`light_grey.eq` is `light`), none with no `_`
pub fn weight_word(eq_file: &str) -> Option<String> {
    let (word, _) = eq_file.split_once('_')?;
    (!word.trim().is_empty()).then(|| word.trim().to_string())
}

/// The tabs over the uniforms' armour files: ALL with them all, then one per weight word in the order the list first has
/// it, with how many it holds
pub fn tabs(eqs: &[String]) -> Vec<(String, usize)> {
    let mut out = vec![("ALL".to_string(), eqs.len())];
    for word in eqs.iter().filter_map(|e| weight_word(e)) {
        let word = word.to_uppercase();
        match out.iter_mut().skip(1).find(|(w, _)| *w == word) {
            Some((_, n)) => *n += 1,
            None => out.push((word, 1)),
        }
    }
    out
}

/// The rows an armour file gives: ENCUMBRANCE with its number, then CHEST, STOMACH, LEGS and HEAD with the file's own
/// protection words; none for a file that is not body armour
pub fn armour_rows(eq_text: &str) -> Vec<(String, String)> {
    let v = crate::equipment::values(eq_text);
    if !v.get(2).is_some_and(|t| t.eq_ignore_ascii_case("BodyArmor")) {
        return Vec::new();
    }
    // After the type: the encumbrance, then the chest's, the stomach's, the legs' and the head's protection
    ["ENCUMBRANCE", "CHEST", "STOMACH", "LEGS", "HEAD"].iter().enumerate().filter_map(|(k, label)| v.get(3 + k).map(|val| (label.to_string(), val.clone()))).collect()
}

/// A row of the showcase: its label, the equipped side's value and the selected side's, and which side is marked
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub a: String,
    pub b: String,
    /// Drawn marked (FOCUS): the selected side only, when its value is not the equipped side's
    pub marked: [bool; 2],
}

/// The showcase's rows for an equipped uniform's armour rows `a` and a selected one's `b`, in `a`'s order (then any of
/// `b`'s it does not have)
pub fn compare(a: &[(String, String)], b: &[(String, String)]) -> Vec<Row> {
    let mut labels: Vec<&String> = a.iter().map(|(l, _)| l).collect();
    labels.extend(b.iter().map(|(l, _)| l).filter(|l| !a.iter().any(|(x, _)| x == *l)));
    let value = |side: &[(String, String)], l: &String| side.iter().find(|(x, _)| x == l).map(|(_, v)| v.clone()).unwrap_or_default();
    labels.into_iter().map(|l| {
        let (va, vb) = (value(a, l), value(b, l));
        let marked = [false, !vb.is_empty() && !va.eq_ignore_ascii_case(&vb)];
        Row { label: l.clone(), a: va, b: vb, marked }
    }).collect()
}

/// The pattern of a uniform's name: its words before the last (`Woodland Light` is `Woodland`); none for a name of
/// one word
pub fn pattern(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    (words.len() > 1).then(|| words[..words.len() - 1].join(" "))
}

/// A uniform's name where its weight stands beside it: without its last word when that is the weight
pub fn beside_weight(name: &str, weight: &str) -> String {
    let last = name.split_whitespace().next_back().is_some_and(|w| w.eq_ignore_ascii_case(weight));
    pattern(name).filter(|_| last).unwrap_or_else(|| name.to_string())
}

// ---------------------------------------------------------------------------- turnaround shots

/// A uniform's turnaround: this many shots, one each 360 / ANGLES degrees (par+: launcher_uniform, PLAN 06 Task 5)
pub const ANGLES: usize = 8;
/// A shot's size in pixels (par+: launcher_uniform, PLAN 06 Task 5)
pub const SHOT_W: u32 = 512;
pub const SHOT_H: u32 = 768;

/// The name a uniform's shots go by: its armour file's stem, in lower case (`medium_black.eq` -> `medium_black`)
pub fn shot_name(eq_file: &str) -> String {
    let stem = eq_file.rsplit_once('.').map_or(eq_file, |(s, _)| s);
    stem.to_ascii_lowercase()
}

/// The angle of step `n` of the turnaround, in degrees
pub fn angle_of(n: usize) -> u32 {
    (n % ANGLES) as u32 * (360 / ANGLES as u32)
}

/// Step `n` turned by `by` steps (either way), round the eight
pub fn turn(n: usize, by: i32) -> usize {
    (n as i32 + by).rem_euclid(ANGLES as i32) as usize
}

/// The cache's key for an install: its kit lists (the uniforms' and the models' of every kit root, in order) and where
/// they are; another key when any of them changes, so the old shots are not used
pub fn cache_key(roots: &[std::path::PathBuf]) -> String {
    let mut all = Vec::new();
    for root in roots {
        all.extend_from_slice(root.to_string_lossy().as_bytes());
        all.push(0);
        for rel in ["kit/uniforms.itm", "kit/models.itm"] {
            if let Some(bytes) = crate::util::find_path(root, rel).filter(|p| p.is_file()).and_then(|p| std::fs::read(p).ok()) {
                all.extend_from_slice(rel.as_bytes());
                all.extend_from_slice(&bytes);
            }
            all.push(0);
        }
    }
    short_hash(&all)
}

/// Where a uniform's shot at step `n` is kept: `<cache>/rogue-reborn/uniform-shots/<key>/<uniform>_<angle>.png`
pub fn shot_path(cache: &std::path::Path, key: &str, uniform: &str, n: usize) -> std::path::PathBuf {
    cache.join("rogue-reborn").join("uniform-shots").join(key).join(format!("{uniform}_{}.png", angle_of(n)))
}

/// Whether all of a uniform's shots are in its folder
pub fn shots_made(dir: &std::path::Path, uniform: &str) -> bool {
    (0..ANGLES).all(|n| dir.join(format!("{uniform}_{}.png", angle_of(n))).is_file())
}

/// The uniforms waiting for their shots: one made at a time, the one focused last first
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotQueue {
    waiting: Vec<String>,
}

impl ShotQueue {
    /// Uniforms to make, after the ones waiting (one already waiting keeps its place)
    pub fn add(&mut self, names: &[String]) {
        for n in names {
            if !self.waiting.contains(n) {
                self.waiting.push(n.clone());
            }
        }
    }

    /// The uniform focused now goes first
    pub fn focus(&mut self, name: &str) {
        self.waiting.retain(|n| n != name);
        self.waiting.insert(0, name.to_string());
    }

    /// The next uniform to make, taken off the queue
    pub fn next(&mut self) -> Option<String> {
        (!self.waiting.is_empty()).then(|| self.waiting.remove(0))
    }

    /// Whether nothing waits
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

/// The model a uniform is drawn with: the first (finest) of the models its place in the uniforms list pairs it with in
/// the models list, as `character/<folder>/<model>.crp`; None when the lists do not hold it
pub fn uniform_model(cat: &crate::shell::kit_page::Catalogue, uniform: &str) -> Option<String> {
    // The two lists pair by place only while they are as long as each other (a repeated armour name folds the
    // uniforms list and not the models list)
    if cat.uniforms.len() != cat.models.len() {
        return None;
    }
    let at = cat.uniforms.iter().position(|u| shot_name(&u.file) == shot_name(uniform))?;
    let (folder, models) = cat.models.get(at)?;
    Some(format!("character/{folder}/{}.crp", models.first()?))
}

/// The rr run that draws one shot (par+: launcher_uniform): the demo room's one character in `crp`, turned to step
/// `n`, the room's own faces hidden so the ground is black, seen from the front at a fixed place and field of view,
/// at twice the shot's size (`crop_middle` keeps its middle), written to `file`
pub fn shot_command(crp: &std::path::Path, n: usize, file: &std::path::Path, game_dir: Option<&std::path::Path>) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    if let Some(d) = game_dir {
        v.extend(["--game-dir".to_string(), d.display().to_string()]);
    }
    let words = [
        "--demo", "--npcs", "1", "--hide-rooms", SHOT_HIDE_ROOMS, "--yaw", SHOT_VIEW_YAW, "--pitch", "0", "--pos", SHOT_EYE,
        "--exec", SHOT_FOV, "--no-hud", "--no-sky", "--no-sound", SHOT_FREE,
    ];
    v.extend(words.iter().map(|w| w.to_string()));
    v.extend([
        "--model".to_string(), crp.display().to_string(),
        "--model-yaw".to_string(), angle_of(n).to_string(),
        "--resolution".to_string(), format!("{}x{}", SHOT_W * SHOT_DRAWN, SHOT_H * SHOT_DRAWN),
        "--screenshot".to_string(), file.display().to_string(),
    ]);
    v
}

/// The shot's camera (par+: launcher_uniform; set so the figure fills the shot in the demo room's runs): its rooms hidden, the
/// view turned to face the character at the room's middle, the eye's place in front of him at his middle height, the
/// field of view's narrowest setting, and the size drawn (times the shot's) before the middle is kept
const SHOT_HIDE_ROOMS: &str = "0,1";
const SHOT_VIEW_YAW: &str = "180";
const SHOT_EYE: &str = "0,92,-260";
const SHOT_FOV: &str = "fov 50";
const SHOT_DRAWN: u32 = 2;
/// The view stays at the shot's own place: a player's would go to a standing man's eye
const SHOT_FREE: &str = "--free-fly";

/// A program's file name on this platform (`rrlab`, `rrlab.exe`)
pub fn exe_name(stem: &str) -> String {
    exe_name_with(stem, std::env::consts::EXE_SUFFIX)
}

/// The same with the platform's suffix given (`.exe` on Windows)
pub fn exe_name_with(stem: &str, suffix: &str) -> String {
    format!("{stem}{suffix}")
}

/// A shot from rr's frame: its middle at the shot's size; refused when the frame is smaller than it was asked to be
pub fn shot_from(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    if w < SHOT_W || h < SHOT_H || rgb.len() < (w * h * 3) as usize {
        return Err(format!("the frame is {w}x{h}, smaller than the shot's {SHOT_W}x{SHOT_H}"));
    }
    Ok(crop_middle(rgb, w, h, SHOT_W, SHOT_H))
}

/// What a uniform's shots were drawn from: a short hash of its model file's bytes and of the shot's camera. Kept beside
/// the shots (`<uniform>.stamp`), written last; another model (a mod's, or the file changed in place) or another camera
/// makes them again
pub fn stamp(model: &[u8]) -> String {
    let mut all = model.to_vec();
    for word in [SHOT_HIDE_ROOMS, SHOT_VIEW_YAW, SHOT_EYE, SHOT_FOV, SHOT_FREE] {
        all.push(0);
        all.extend_from_slice(word.as_bytes());
    }
    short_hash(&all)
}

/// The first sixteen hex digits of a SHA-256: a folder's or a stamp's name
pub fn short_hash(data: &[u8]) -> String {
    crate::sha256::hex(data)[..STAMP_DIGITS].to_string()
}

/// A stamp's or a cache key's hex digits (par+: launcher_uniform)
const STAMP_DIGITS: usize = 16;

/// The stamp file of a uniform's shots
pub fn stamp_path(dir: &std::path::Path, uniform: &str) -> std::path::PathBuf {
    dir.join(format!("{uniform}.stamp"))
}

/// Whether a uniform's shots are all there and drawn from the model `stamp` names
pub fn shots_current(dir: &std::path::Path, uniform: &str, stamp: &str) -> bool {
    shots_made(dir, uniform) && std::fs::read_to_string(stamp_path(dir, uniform)).is_ok_and(|s| s.trim() == stamp)
}

/// Runs `cmd` to its end, or kills it after `limit`: Ok when it ended well
pub fn run_bounded(cmd: &mut std::process::Command, limit: std::time::Duration) -> Result<(), String> {
    let mut child = crate::own_console::quiet(cmd).spawn().map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => return Ok(()),
            Some(s) => return Err(format!("ended {s}")),
            None if start.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("still running after {} s: stopped", limit.as_secs()));
            }
            None => std::thread::sleep(POLL),
        }
    }
}

/// How often a bounded run is looked at
const POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// The middle `w` x `h` of an RGB picture `iw` x `ih` (the whole picture when it is smaller)
pub fn crop_middle(rgb: &[u8], iw: u32, ih: u32, w: u32, h: u32) -> Vec<u8> {
    if w >= iw && h >= ih {
        return rgb.to_vec();
    }
    let (w, h) = (w.min(iw) as usize, h.min(ih) as usize);
    let (x0, y0) = ((iw as usize - w) / 2, (ih as usize - h) / 2);
    let mut out = Vec::with_capacity(w * h * 3);
    for y in y0..y0 + h {
        let at = (y * iw as usize + x0) * 3;
        out.extend_from_slice(&rgb[at..at + w * 3]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Without it the player stands on the demo room's floor and the eye is his, not the place asked for: the man was
    // drawn low in the shot and his feet were cut off
    #[test]
    fn a_shot_is_seen_from_the_place_asked_for_not_from_a_standing_mans_eye() {
        let v = shot_command(std::path::Path::new("a.crp"), 0, std::path::Path::new("o.png"), None);
        assert!(v.iter().any(|w| w == "--free-fly"), "{v:?}");
    }

    #[test]
    fn shots_made_with_another_camera_are_made_again() {
        assert_ne!(stamp(b"model"), short_hash(b"model"), "a stamp of the model alone, as the cut-off shots have");
        assert_eq!(stamp(b"model"), stamp(b"model"));
        assert_ne!(stamp(b"model"), stamp(b"other"));
    }

    #[test]
    fn the_cache_key_changes_when_a_kit_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        std::fs::create_dir_all(root.join("kit")).unwrap();
        std::fs::write(root.join("kit/uniforms.itm"), "1\n\"medium_black.eq\"\n").unwrap();
        std::fs::write(root.join("kit/models.itm"), "1\n\"team_hrt\" 1 \"black_M_a\"\n").unwrap();
        let roots = vec![root.clone()];
        let a = cache_key(&roots);
        assert!(!a.is_empty());
        assert_eq!(cache_key(&roots), a, "the same files: the same key");
        std::fs::write(root.join("kit/models.itm"), "1\n\"team_hrt\" 1 \"black_M_b\"\n").unwrap();
        let b = cache_key(&roots);
        assert_ne!(a, b, "a changed models list");
        // A mod's own uniforms list on top changes it too
        let m = dir.path().join("mod");
        std::fs::create_dir_all(m.join("kit")).unwrap();
        std::fs::write(m.join("kit/uniforms.itm"), "1\n\"heavy_x.eq\"\n").unwrap();
        assert_ne!(cache_key(&[m, root]), b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()), "a folder name");
    }

    #[test]
    fn the_shot_queue_takes_the_newest_focus_first() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut q = ShotQueue::default();
        q.add(&names(&["a", "b", "c", "d"]));
        q.add(&names(&["b", "e"]));
        q.focus("c");
        q.focus("d");
        assert_eq!(q.next().as_deref(), Some("d"), "the last focused first");
        assert_eq!(q.next().as_deref(), Some("c"));
        q.focus("zz");
        assert_eq!(q.next().as_deref(), Some("zz"), "a focus not yet waiting is made first");
        assert_eq!([q.next(), q.next(), q.next(), q.next()], [Some("a".into()), Some("b".into()), Some("e".into()), None], "the rest in the list's order, each once");
    }

    #[test]
    fn the_shots_are_named_by_uniform_and_angle_and_turn_round_eight() {
        assert_eq!(shot_name("Medium_Black.eq"), "medium_black");
        assert_eq!((0..ANGLES).map(angle_of).collect::<Vec<_>>(), [0, 45, 90, 135, 180, 225, 270, 315]);
        assert_eq!((turn(0, -1), turn(7, 1), turn(3, 9), turn(2, -10)), (7, 0, 4, 0));
        let p = shot_path(std::path::Path::new("/c"), "k1", "medium_black", 3);
        assert_eq!(p, std::path::Path::new("/c/rogue-reborn/uniform-shots/k1/medium_black_135.png"));
        let dir = tempfile::tempdir().unwrap();
        let folder = shot_path(dir.path(), "k", "u", 0).parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&folder).unwrap();
        for n in 0..ANGLES - 1 {
            std::fs::write(shot_path(dir.path(), "k", "u", n), b"x").unwrap();
        }
        assert!(!shots_made(&folder, "u"));
        std::fs::write(shot_path(dir.path(), "k", "u", ANGLES - 1), b"x").unwrap();
        assert!(shots_made(&folder, "u"));
    }

    #[test]
    fn a_hung_render_is_stopped_at_its_limit() {
        let t = std::time::Instant::now();
        let r = run_bounded(std::process::Command::new("sleep").arg("30"), std::time::Duration::from_millis(300));
        assert!(r.is_err(), "past its limit: not made");
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "it did not wait for the sleep");
        assert!(run_bounded(&mut std::process::Command::new("true"), std::time::Duration::from_secs(10)).is_ok());
    }

    #[test]
    fn a_uniform_model_needs_the_lists_side_by_side() {
        use crate::shell::kit_page::{Catalogue, Item};
        let item = |f: &str| Item { token: f.to_string(), file: f.to_string(), count: 1, ..Item::default() };
        let mut cat = Catalogue::of(vec![], vec![], vec![], vec![item("light_a.eq"), item("medium_b.eq")]);
        cat.models = vec![("team_x".to_string(), vec!["a_L".to_string()]), ("team_y".to_string(), vec!["b_M".to_string()])];
        assert_eq!(uniform_model(&cat, "medium_b.eq").as_deref(), Some("character/team_y/b_M.crp"));
        // A list folded by a repeated armour name no longer pairs place by place: no model rather than another's
        cat.models.push(("team_z".to_string(), vec!["c".to_string()]));
        assert_eq!(uniform_model(&cat, "medium_b.eq"), None);
    }

    #[test]
    fn a_changed_model_or_a_partial_set_is_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let st = stamp(b"model one");
        assert_ne!(st, stamp(b"model two"));
        for n in 0..ANGLES {
            std::fs::write(dir.path().join(format!("u_{}.png", angle_of(n))), b"x").unwrap();
        }
        assert!(!shots_current(dir.path(), "u", &st), "no stamp: an unfinished set");
        std::fs::write(dir.path().join("u.stamp"), &st).unwrap();
        assert!(shots_current(dir.path(), "u", &st));
        assert!(!shots_current(dir.path(), "u", &stamp(b"model two")), "the model changed in place");
        std::fs::remove_file(dir.path().join("u_45.png")).unwrap();
        assert!(!shots_current(dir.path(), "u", &st));
    }

    #[test]
    fn a_short_frame_is_no_shot_and_helpers_have_platform_names() {
        let big = vec![0u8; (SHOT_W * 2 * SHOT_H * 2 * 3) as usize];
        assert_eq!(shot_from(&big, SHOT_W * 2, SHOT_H * 2).unwrap().len(), (SHOT_W * SHOT_H * 3) as usize);
        let small = vec![0u8; (SHOT_W * SHOT_H) as usize * 3 / 4];
        assert!(shot_from(&small, SHOT_W / 2, SHOT_H / 2).is_err(), "a smaller frame is refused");
        assert_eq!(exe_name("rrlab"), format!("rrlab{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(exe_name_with("rrlab", ".exe"), "rrlab.exe", "Windows: rrlab.exe beside rr.exe");
    }

    #[test]
    fn the_middle_of_a_picture_is_cropped() {
        // 4 x 2, each pixel's red its x, green its y
        let rgb: Vec<u8> = (0..2u8).flat_map(|y| (0..4u8).flat_map(move |x| [x, y, 0])).collect();
        assert_eq!(crop_middle(&rgb, 4, 2, 2, 2), vec![1, 0, 0, 2, 0, 0, 1, 1, 0, 2, 1, 0]);
        assert_eq!(crop_middle(&rgb, 4, 2, 8, 8), rgb, "larger than the picture: all of it");
    }

    /// A picture `w` by `h`, black, with the pixels of `lit` in grey 200
    fn picture(w: u32, h: u32, lit: &[(u32, u32)]) -> Vec<u8> {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for c in px.chunks_exact_mut(4) {
            c[3] = 255;
        }
        for &(x, y) in lit {
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 3].fill(200);
        }
        px
    }

    #[test]
    fn figure_box_finds_the_figure_on_black() {
        let mut px = picture(20, 30, &[(5, 4), (12, 25), (8, 10)]);
        // Near-black noise in the ground (all three channels under the black limit) stays ground
        let i = ((2 * 20 + 18) * 4) as usize;
        px[i..i + 3].copy_from_slice(&[13, 13, 13]);
        assert_eq!(figure_box(&px, 20, 30), [5, 4, 13, 26]);
        // One channel at the limit is figure
        px[i..i + 3].copy_from_slice(&[0, 14, 0]);
        assert_eq!(figure_box(&px, 20, 30), [5, 2, 19, 26]);
    }

    #[test]
    fn an_all_black_picture_keeps_its_whole_box() {
        assert_eq!(figure_box(&picture(7, 9, &[]), 7, 9), [0, 0, 7, 9]);
        // A short buffer is not read past its end: the whole picture
        assert_eq!(figure_box(&[0u8; 8], 7, 9), [0, 0, 7, 9]);
        // A picture wider than tall keeps a box of its own figure, never one of no size
        let wide = picture(40, 10, &[(3, 3)]);
        assert_eq!(figure_box(&wide, 40, 10), [3, 3, 4, 4]);
    }

    #[test]
    fn the_figure_stands_on_the_wells_foot_at_its_full_height() {
        // A 92 x 290 figure in a 260 x 380 well: 380 tall, centred, feet on the foot
        let (r, nearest) = figure_fit([40, 10, 132, 300], [100.0, 50.0, 260.0, 380.0], 1.0);
        let k = 380.0 / 290.0;
        assert!((r[3] - 380.0).abs() < 1e-3 && (r[2] - 92.0 * k).abs() < 1e-3);
        assert!((r[0] + r[2] / 2.0 - 230.0).abs() < 1e-3, "centred across");
        assert!((r[1] + r[3] - 430.0).abs() < 1e-3, "feet on the well's foot");
        assert!(!nearest, "not a whole multiple: smoothed");
        // Twice its pixels on the screen: nearest
        assert!(figure_fit([0, 0, 50, 100], [0.0, 0.0, 300.0, 100.0], 2.0).1);
        assert!(figure_fit([0, 0, 50, 100], [0.0, 0.0, 300.0, 200.0], 1.0).1);
        // A figure wider than the well's shape is fitted to its width, standing on the foot, never of no size
        let (w, _) = figure_fit([0, 0, 400, 100], [0.0, 0.0, 200.0, 380.0], 1.0);
        assert!((w[2] - 200.0).abs() < 1e-3 && (w[3] - 50.0).abs() < 1e-3 && (w[1] + w[3] - 380.0).abs() < 1e-3);
        let (z, _) = figure_fit([5, 5, 5, 5], [0.0, 0.0, 200.0, 380.0], 1.0);
        assert!(z[2] > 0.0 && z[3] > 0.0, "an empty box is drawn as one pixel, not nothing: {z:?}");
    }

    #[test]
    fn a_picture_fits_its_area_centred_and_no_larger_than_its_most() {
        // 164 x 66 in 234 x 62: the height decides
        let r = fit_in([36, 3, 200, 69], [10.0, 20.0, 234.0, 62.0], 1.6);
        assert!((r[3] - 62.0).abs() < 1e-3 && (r[2] - 164.0 * 62.0 / 66.0).abs() < 1e-3);
        assert!((r[0] + r[2] / 2.0 - 127.0).abs() < 1e-3 && (r[1] + r[3] / 2.0 - 51.0).abs() < 1e-3, "centred");
        // A small picture grows no more than its most
        let s = fit_in([0, 0, 20, 10], [0.0, 0.0, 234.0, 62.0], 1.6);
        assert!((s[2] - 32.0).abs() < 1e-3 && (s[3] - 16.0).abs() < 1e-3);
        let z = fit_in([4, 4, 4, 4], [0.0, 0.0, 10.0, 10.0], 1.6);
        assert!(z[2] > 0.0 && z[3] > 0.0);
    }

    #[test]
    fn the_black_ground_is_made_clear_and_the_figure_kept() {
        let mut px = vec![13, 13, 13, 255, 0, 14, 0, 255, 200, 10, 10, 255];
        clear_black(&mut px);
        assert_eq!(px, vec![13, 13, 13, 0, 0, 14, 0, 255, 200, 10, 10, 255]);
    }

    #[test]
    fn a_name_beside_its_weight_does_not_say_it_again() {
        assert_eq!(beside_weight("GREY LIGHT", "light"), "GREY");
        assert_eq!(beside_weight("WOODLAND", "medium"), "WOODLAND");
        assert_eq!(beside_weight("DESERT STORM", "heavy"), "DESERT STORM");
        assert_eq!(beside_weight("LIGHT", "light"), "LIGHT", "a name of one word stays");
    }

    #[test]
    fn weight_tabs_follow_the_first_word_and_mods_get_their_own() {
        assert_eq!(weight_word("light_grey.eq").as_deref(), Some("light"));
        assert_eq!(weight_word("Medium_Black.eq").as_deref(), Some("Medium"));
        assert_eq!(weight_word("biosuit.eq"), None, "no _: no weight word");
        assert_eq!(weight_word("_grey.eq"), None, "nothing before the _");
        let eqs: Vec<String> = ["light_grey.eq", "medium_grey.eq", "heavy_grey.eq", "light_black.eq", "ghillie_wood.eq", "biosuit.eq", "LIGHT_tan.eq", "ghillie_snow.eq"]
            .iter().map(|s| s.to_string()).collect();
        let t = tabs(&eqs);
        assert_eq!(t, vec![
            ("ALL".to_string(), 8),
            ("LIGHT".to_string(), 3),
            ("MEDIUM".to_string(), 1),
            ("HEAVY".to_string(), 1),
            ("GHILLIE".to_string(), 2),
        ], "a mod's word gets its own tab; a name with no _ is under ALL only");
    }

    const LIGHT: &str = "RSS_NONE\t\t// Position of name text in localization file\n\"\"\t\t\t// Simulation name\nBodyArmor\t\t// Type\n60\t\t\t// Encumberance\n\"light armor\"\t\t// Chest Protection\n\"light armor\"\t\t// Stomach Protection\n\"light armor\"\t\t// Legs Protection\n\"light armor\"\t\t// Head Protection\n\"TeamMotionType\" \t// MotionType";
    const MEDIUM: &str = "RSS_NONE\n\"\"\nBodyArmor\n180\n\"standard armor\"\n\"standard armor\"\n\"light armor\"\n\"standard armor\"\n";

    #[test]
    fn armour_rows_read_the_files_own_words() {
        let r = armour_rows(LIGHT);
        let want = |v: [&str; 5]| -> Vec<(String, String)> {
            ["ENCUMBRANCE", "CHEST", "STOMACH", "LEGS", "HEAD"].iter().zip(v).map(|(l, v)| (l.to_string(), v.to_string())).collect()
        };
        assert_eq!(r, want(["60", "light armor", "light armor", "light armor", "light armor"]));
        assert_eq!(armour_rows(MEDIUM), want(["180", "standard armor", "standard armor", "light armor", "standard armor"]));
        // A mod's own protection word is shown as its file has it
        assert_eq!(armour_rows(&MEDIUM.replace("\"light armor\"", "\"kevlar weave\""))[3].1, "kevlar weave");
        assert!(armour_rows("RSS_NONE\n\"\"\nGrenade\n5\n").is_empty(), "not body armour");
        assert!(armour_rows("").is_empty());
    }

    #[test]
    fn a_differing_row_is_marked_on_the_selected_side_only() {
        let rows = compare(&armour_rows(LIGHT), &armour_rows(MEDIUM));
        assert_eq!(rows.len(), 5);
        assert_eq!((rows[0].a.as_str(), rows[0].b.as_str(), rows[0].marked), ("60", "180", [false, true]));
        assert_eq!(rows[3].label, "LEGS");
        assert_eq!(rows[3].marked, [false, false], "the same words: not marked");
        assert!(rows.iter().all(|r| !r.marked[0]), "the equipped side is never marked");
        // The same uniform on both sides: nothing marked
        assert!(compare(&armour_rows(MEDIUM), &armour_rows(MEDIUM)).iter().all(|r| r.marked == [false, false]));
        // A side with no armour file: its values empty, the other side's shown, the selected side marked where it has one
        let half = compare(&[], &armour_rows(MEDIUM));
        assert_eq!(half.len(), 5);
        assert_eq!((half[1].a.as_str(), half[1].b.as_str(), half[1].marked), ("", "standard armor", [false, true]));
    }

    #[test]
    fn the_pattern_is_the_name_before_its_last_word() {
        assert_eq!(pattern("Woodland Light").as_deref(), Some("Woodland"));
        assert_eq!(pattern("Desert Camo  Heavy").as_deref(), Some("Desert Camo"));
        assert_eq!(pattern("Biosuit"), None);
        assert_eq!(pattern("  "), None);
    }
}
