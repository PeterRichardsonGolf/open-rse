//! A light pool on a floor (rm05's 747 cabin) must not flicker as the camera moves. The room
//! standing over a doorway is drawn once for each way to stay, so its soft sprites were blended
//! several times over the same pixels, and which pixels got a second dose changed with every
//! tiny move of the camera. Here the camera moves a fraction of a unit between pictures: the
//! floor under the pools must come out the same. It needs the game's data and a display; without
//! either the test says SKIPPED and goes on.

use std::path::Path;
use std::process::Command;

const SPOT: [f32; 3] = [37801.5, 32482.0, -34936.2];

/// One picture of the cabin from `SPOT` moved `along` units, as rows of RGB
fn picture(folder: &Path, name: &str, along: f32) -> Option<(usize, usize, Vec<u8>)> {
    let file = folder.join(name);
    let pos = format!("{},{},{}", SPOT[0] + along, SPOT[1], SPOT[2]);
    // `--walk 0` (a scripted run that presses nothing) takes one tick a frame: the picture is taken
    // at the same game time however slow the machine is. Kept by the clock, a loaded machine's
    // frames ran further into the scene, and the scene's motion made pixels jump between pictures
    // taken from the same spot.
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(["--map", "data/map/rm05/rm05.map", "--pos", &pos, "--yaw", "-1146.8", "--pitch", "-8.2", "--seed", "7", "--walk", "0", "--screenshot", &file.display().to_string()])
        .env("XDG_DATA_HOME", folder.join("data"))
        .env("XDG_CACHE_HOME", folder.join("cache"))
        .env("RR_SOUND_NULL", "1")
        .output()
        .expect("rr starts");
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("panicked") && (stderr.contains("window.rs") || stderr.contains("GLFW")) {
        return None;
    }
    assert!(out.status.success(), "rr failed: {stderr}");
    let mut reader = png_reader::Decoder::new(std::io::BufReader::new(std::fs::File::open(&file).unwrap())).read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let channels = info.color_type.samples();
    let rgb = buf.chunks_exact(channels).take(info.width as usize * info.height as usize).flat_map(|p| [p[0], p[1], p[2]]).collect();
    Some((info.width as usize, info.height as usize, rgb))
}

#[test]
fn a_light_pool_does_not_change_with_a_tiny_move_of_the_camera() {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let skip = |why: &str| {
        println!("SKIPPED: {why}");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the test skipped: {why}");
    };
    if !Path::new("data/map/rm05/rm05.map").is_file() {
        skip("needs the game's data in data/");
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let mut shots = Vec::new();
    for (i, along) in [0.0f32, 0.01, 0.02, 0.03].into_iter().enumerate() {
        match picture(folder.path(), &format!("{i}.png"), along) {
            Some(p) => shots.push(p),
            None => {
                skip("no display to open the hidden window on (set DISPLAY)");
                return;
            }
        }
    }
    let (w, h) = (shots[0].0, shots[0].1);
    // The floor and its pools: the lower half of the picture, clear of the HUD's panels
    let (x0, x1, y0, y1) = (w * 3 / 10, w * 3 / 4, h * 5 / 8, h * 15 / 16);
    let mut worst = 0usize;
    for pair in shots.windows(2) {
        let mut changed = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let at = (y * w + x) * 3;
                let d: i32 = (0..3).map(|c| (i32::from(pair[0].2[at + c]) - i32::from(pair[1].2[at + c])).abs()).sum();
                // A sub-pixel move shifts texture and edges a little; a pixel that jumps
                // is a flicker
                if d > 120 {
                    changed += 1;
                }
            }
        }
        worst = worst.max(changed);
    }
    let area = (x1 - x0) * (y1 - y0);
    println!("pixels that jumped between pictures: {worst} of {area}");
    assert!(worst * 2000 < area, "{worst} of {area} floor pixels jump when the camera moves a hundredth of a unit");
}
