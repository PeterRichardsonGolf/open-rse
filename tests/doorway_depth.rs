//! Looking through one of the player's doorways, the depth in the opening is cleared so that the
//! room beyond shows in front of the player's room where the two overlap. What that clearing may
//! let through is checked here, each time against the same picture with one room left out: a room
//! behind one of the player's walls must not show through it, and a room seen through the room
//! beyond must. They need the game's data and a display; without either the test says SKIPPED
//! and goes on.

use std::path::Path;
use std::process::Command;

/// A picture taken with `args`, as rows of RGB, with its width; None without a display
fn picture(folder: &Path, name: &str, args: &[&str]) -> Option<(usize, Vec<u8>)> {
    let file = folder.join(name);
    let out = Command::new(env!("CARGO_BIN_EXE_rr"))
        .args(args)
        .args(["--screenshot", &file.display().to_string()])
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
    let pixels = info.width as usize * info.height as usize;
    Some((info.width as usize, buf.chunks_exact(channels).take(pixels).flat_map(|p| [p[0], p[1], p[2]]).collect()))
}

/// How many pixels of the box (x0, x1, y0, y1) differ between two pictures of width `w`
fn changed(a: &[u8], b: &[u8], w: usize, (x0, x1, y0, y1): (usize, usize, usize, usize)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * w + x) * 3;
            let d: i32 = (0..3).map(|c| (i32::from(a[at + c]) - i32::from(b[at + c])).abs()).sum();
            if d > 24 {
                n += 1;
            }
        }
    }
    n
}

/// The pictures of a view with every room and with `left_out` left out, or None if the test skips
fn with_and_without(level: &str, view: &[&str], left_out: &str) -> Option<(usize, Vec<u8>, Vec<u8>)> {
    let required = std::env::var_os("RR_REQUIRE_SCENES").is_some_and(|v| v == "1");
    let skip = |why: &str| {
        println!("SKIPPED: {why}");
        assert!(!required, "RR_REQUIRE_SCENES=1 and the test skipped: {why}");
    };
    if !Path::new(level).is_file() {
        skip("needs the game's data in data/");
        return None;
    }
    let folder = tempfile::tempdir().unwrap();
    let mut without_args = view.to_vec();
    without_args.extend(["--hide-rooms", left_out]);
    let (Some((w, with)), Some((_, without))) = (picture(folder.path(), "with.png", view), picture(folder.path(), "without.png", &without_args)) else {
        skip("no display to open the hidden window on (set DISPLAY)");
        return None;
    };
    Some((w, with, without))
}

// EP04's stair hall (room 901), from its far end, looking down the hall at the door. The opening
// into the room by the stairs (905) is a doorway of the player's room, and its depth is cleared so
// that 905 shows in front. 905's floor plan, a box, reaches past its own portal back into the
// hall, so a strip of the hall's far wall was cleared too, and 905 draws nothing there. The room
// upstairs behind that wall (101), drawn later in a rectangle that covers the strip, filled it: a
// tall thin window in the wall, with whoever stood upstairs in it.
#[test]
fn the_room_upstairs_does_not_show_through_the_stair_halls_wall() {
    let view = ["--map", "data/map/ep04/ep04.map", "--pos", "31893.6,32582.0,-34558.9", "--yaw", "-164.9", "--pitch", "-1.5",
        "--exec", "fov 102", "--resolution", "1920x1080", "--seed", "7", "--walk", "0"];
    let Some((w, with, without)) = with_and_without("data/map/ep04/ep04.map", &view, "101") else { return };
    assert_eq!(w, 1920, "the picture's size");
    // The hall's far wall left of the door, where the strip was: between the end of the stair
    // rail and the corner by the door
    let wall = (990, 1060, 300, 500);
    let n = changed(&with, &without, w, wall);
    println!("wall pixels that change with room 101 left out: {n} of {}", (wall.1 - wall.0) * (wall.3 - wall.2));
    assert_eq!(n, 0, "room 101 shows through the stair hall's wall in {n} pixels");
}

// On rm11, one step into 119 from the hall, the hall's wall that stands inside room 120 is gone
// from 120's far doorway, in the original engine too (BUGS.txt): room 124, past 120, is seen
// there. The cleared depth of 120's doorway stays open where 120 opens onward.
#[test]
fn the_room_past_the_next_doorway_shows_where_the_halls_wall_is_hidden() {
    let view = ["--level", "rm11", "--doors-open", "1", "--pos", "29495.1,32932,-39551.7", "--yaw", "-51.2", "--pitch", "-2.9",
        "--first-person", "--textured", "--resolution", "1280x1024", "--seed", "1", "--walk", "3", "--hold", "-"];
    let Some((w, with, without)) = with_and_without("data/map/rm11/rm11.map", &view, "124") else { return };
    assert_eq!(w, 1280, "the picture's size");
    // The left edge of 120's far doorway, where the hall's wall would stand
    let strip = (572, 594, 360, 580);
    let n = changed(&with, &without, w, strip);
    let area = (strip.1 - strip.0) * (strip.3 - strip.2);
    println!("pixels of the doorway's edge that room 124 draws: {n} of {area}");
    assert!(n * 10 >= area * 9, "the hall's wall covers 120's far doorway: room 124 draws only {n} of {area} pixels there");
}

// CL02's balcony: the player stands on room 1's floor strip, in the doorway into the upper floor
// (room 302) that faces the house, so 302 is cut at that doorway's plane. 302's floor goes on
// past the strip's other doorway into it, on the camera's side of that plane, and was cut away
// with the rest: nothing painted the floor there, a black quad at the player's feet. Past that
// doorway 302 is drawn, so leaving it out changes the floor there.
#[test]
fn the_upper_floor_shows_past_the_balconys_other_doorway() {
    let view = ["--map", "data/map/cl02/cl02.map", "--pos", "33927.9,33282.0,-29919.5", "--yaw", "83", "--pitch", "-25.7",
        "--first-person", "--flat-light", "--exec", "fov 90", "--resolution", "1920x1080", "--seed", "7", "--walk", "0"];
    let Some((w, with, without)) = with_and_without("data/map/cl02/cl02.map", &view, "302") else { return };
    assert_eq!(w, 1920, "the picture's size");
    // The floor past the second doorway, under the crosshair
    let floor = (880, 1000, 500, 740);
    let n = changed(&with, &without, w, floor);
    let area = (floor.1 - floor.0) * (floor.3 - floor.2);
    println!("floor pixels room 302 paints: {n} of {area}");
    assert!(n * 10 >= area * 9, "room 302's floor is missing past the balcony's other doorway: {n} of {area} pixels drawn");
}

// BT02's stairwell, at the top of the stairs in room 211: the player stands in the doorway from
// 211 into the stairs' room (5104), so 211 is drawn cut at that doorway's plane, and its
// balusters and the floor past the rail were cut with it, though they are seen through 211's
// other doorway into the stairwell: a black void under the rail. They are drawn there.
#[test]
fn the_stairwells_balusters_show_from_the_top_of_the_stairs() {
    let view = ["--map", "data/map/BT02/bt02.map", "--pos", "32960.0,32929.5,-31281.5", "--yaw", "-40.4", "--pitch", "-17.2",
        "--first-person", "--exec", "fov 102", "--resolution", "1920x1080", "--seed", "7", "--walk", "0"];
    let Some((w, with, without)) = with_and_without("data/map/BT02/bt02.map", &view, "211") else { return };
    assert_eq!(w, 1920, "the picture's size");
    // Under the rail, between the balusters and the floor past them
    let under = (900, 1300, 650, 900);
    let n = changed(&with, &without, w, under);
    let area = (under.1 - under.0) * (under.3 - under.2);
    println!("pixels under the rail room 211 paints: {n} of {area}");
    // Before, 23% (the rail's edges and what shows past the floor's gaps); now about 80%: between
    // the balusters, rooms past them show too
    assert!(n * 10 >= area * 7, "room 211's balusters and floor are missing under the rail: {n} of {area} pixels drawn");
}
