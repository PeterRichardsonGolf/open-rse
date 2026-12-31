//! The F2 debug dump (and the F4 clip, which is one every frame): a screenshot and a text report of where you are.

use std::path::Path;

// What F2 records. Positions are in MAP space (the camera's Z is negated), except
// the `--pos` in the repro command, which takes the camera's own coordinates.
pub struct DebugReport<'a> {
    pub map_path: &'a Path,
    pub map_num: &'a str,
    pub level: &'a dyn rogue_reborn::level::Level,
    pub eye: [f32; 3],
    pub feet: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub dir: [f32; 3],
    pub hit: Option<(rogue_reborn::collision::RayHit, [f32; 3], &'a str)>,
    pub first_person: bool,
    pub third_person: bool,
    pub textured: bool,
    pub room_debug: bool,
    pub show_portals: bool,
    pub show_collisions: bool,
    /// How soft sprites are drawn (H cycles it, --sprite-mode starts it)
    pub sprite_mode: usize,
    /// The depth buffer's precision, which decides how close two surfaces can lie without fighting
    pub depth_bits: i32,
    pub fps: f32,
    pub render_ms: f32,
    pub culling: bool,
    /// Drawing each room once per path of portals (--portal-paths)
    pub portal_paths: bool,
    /// The room the player is in
    pub room: Option<&'a str>,
    /// The rooms drawn this frame, when culling is on
    pub drawn: &'a [String],
    /// The rooms that can stop movement and bullets, when culling is on
    pub collision: &'a Option<Vec<rogue_reborn::collision::SolidRoom>>,
    /// Every room whose volume holds the player (rooms overlap)
    pub player_rooms: &'a [u32],
    /// The rooms drawing starts from (the rooms of the floor under the feet)
    pub render_rooms: &'a [u32],
    /// Doors within reach, and how open they are
    pub doors: &'a [String],
    /// Each terrorist: where it is, what it knows and does, and whether it sees the player
    pub terrorists: &'a [String],
    /// Each team of the mission: the step it is at, who is up, its rules
    pub teams: &'a [String],
    /// Each mission vehicle: where it is, how fast, what it is doing
    pub vehicles: &'a [String],
    /// Every actor: id, kind, team and side, what drives it, where, its state, weapon, target, plan step
    pub roster: &'a [String],
    /// The round's kills so far, oldest first
    pub kills: &'a [String],
    /// What the modern HUD shows beyond its text: the waypoint, the context icon, the caption, the
    /// messages and the stance
    pub hud: &'a [String],
    /// The game's latest log lines (shots, hits, doors, what terrorists turn to)
    pub log: &'a [String],
    /// The last presses of the team order keys and what became of each
    pub order_keys: &'a [String],
    /// The rules in force and every saved setting's value (see `settinglog`)
    pub settings: &'a [String],
    /// The last second's frames and the last hitches in plain words, from `hitch`
    pub frame_timing: &'a [String],
    /// The voices playing now and the sounds started in the last seconds
    pub sounds: &'a [String],
    /// The session's folder (`sessions/<time>-<pid>`), where its events file is
    pub session: Option<&'a str>,
}

// The seconds since the epoch, to name dumps and clips by
pub fn stamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// How long the line saying a dump was saved stays on screen, in seconds
pub const DUMP_SAID: f32 = 3.0;

/// The line that says where F2 saved its picture and notes
pub fn dump_saved_line(stem: &str) -> String {
    format!("Saved {stem}.png and .txt")
}

/// The saved line and the game time it stays until, for a dump taken at `now`
pub fn dump_said(stem: &str, now: f32) -> (String, f32) {
    (dump_saved_line(stem), now + DUMP_SAID)
}

/// The line still to show at `now`, if its time has not passed
pub fn dump_line_shown(said: &Option<(String, f32)>, now: f32) -> Option<&str> {
    said.as_ref().filter(|(_, until)| now < *until).map(|(line, _)| line.as_str())
}

/// Write `<stem>.png` and `<stem>.txt` (by default debug/dump-<time>); returns the path without
/// extension. Every F2 writes its files here: the game's, the menus' and the later-map viewer's.
pub fn write_dump_files(text: &str, rgb: &[u8], width: u32, height: u32, stem: Option<String>) -> anyhow::Result<String> {
    std::fs::create_dir_all(rogue_reborn::portable::debug_dir())?;
    let stem = stem.unwrap_or_else(|| rogue_reborn::telemetry::unique_stem(&format!("{}/dump-{}{}", rogue_reborn::portable::debug_dir(), stamp(), crate::split::mark_suffix())));
    rogue_reborn::png::write_png(Path::new(&format!("{stem}.png")), width, height, rgb)?;
    std::fs::write(format!("{stem}.txt"), text)?;
    Ok(stem)
}

// Write `<stem>.png` and `.txt` (by default debug/dump-<time>); returns the path without extension
pub fn write_debug_dump(r: &DebugReport, rgb: &[u8], width: u32, height: u32, stem: Option<String>) -> anyhow::Result<String> {
    use std::fmt::Write as _;

    let rooms_at = |p: [f32; 3]| -> Vec<&str> {
        r.level.rooms().rooms.iter().filter(|room| room.contains(p, 50.0)).map(|room| room.section_name.as_str()).collect()
    };
    let in_rooms = rooms_at(r.feet);
    let mut t = String::new();
    writeln!(t, "map: {} ({})", r.map_path.display(), r.map_num)?;
    if let Some(session) = r.session {
        writeln!(t, "session: {session}")?;
    }
    writeln!(t, "args: {}", std::env::args().skip(1).collect::<Vec<_>>().join(" "))?;
    writeln!(t, "mode: {}{}", if r.first_person { "first person" } else { "free fly" }, if r.third_person { ", third person view" } else { "" })?;
    writeln!(t, "toggles: textured={} room_colors={} portals={} collisions={}", r.textured, r.room_debug, r.show_portals, r.show_collisions)?;
    writeln!(t, "sprite mode: {} ({})", r.sprite_mode, crate::SPRITE_MODES[r.sprite_mode % crate::SPRITE_MODES.len()])?;
    writeln!(t, "depth buffer: {} bits", r.depth_bits)?;
    for line in rogue_reborn::perf_panel::dump_head(r.fps, r.render_ms) {
        writeln!(t, "{line}")?;
    }
    writeln!(t)?;
    for line in r.frame_timing {
        writeln!(t, "{line}")?;
    }
    writeln!(t)?;
    writeln!(t, "eye (map space): {:.1}, {:.1}, {:.1}", r.eye[0], r.eye[1], r.eye[2])?;
    writeln!(t, "feet (map space): {:.1}, {:.1}, {:.1}", r.feet[0], r.feet[1], r.feet[2])?;
    writeln!(t, "yaw {:.1}, pitch {:.1}; looking along ({:.3}, {:.3}, {:.3})", r.yaw, r.pitch, r.dir[0], r.dir[1], r.dir[2])?;
    writeln!(t, "rooms whose volumes contain the feet: {in_rooms:?}")?;
    writeln!(t, "room the player is in: {}", r.room.unwrap_or("none"))?;
    writeln!(t, "rooms whose volumes hold the player (collide): {:?}", r.player_rooms)?;
    writeln!(t, "rooms drawing starts from (floors under the feet): {:?}", r.render_rooms)?;
    if r.culling {
        writeln!(t, "rooms drawn (visible through portals): {}", r.drawn.join(" "))?;
        let collide: Vec<String> = r.collision.as_deref().unwrap_or_default().iter()
            .map(|c| {
                let part = if c.keep.is_empty() && c.cut.is_empty() { "" } else { " (part)" };
                let holes = if c.holes.is_empty() { "" } else { " (holed)" };
                format!("{}{part}{holes}", c.room)
            })
            .collect();
        writeln!(t, "rooms that collide (\"part\" is cut at a portal, \"holed\" where the player's room reaches through it): {}", collide.join(" "))?;
    } else {
        writeln!(t, "room culling is off: every room is drawn")?;
    }

    // Portals touching those rooms
    let numbers: Vec<u32> = r.room.and_then(|n| n.parse().ok()).into_iter().collect();
    let portals: Vec<String> = r.level.portals().iter()
        .filter(|p| numbers.contains(&p.room) || numbers.contains(&p.opposite_room))
        .map(|p| format!("{} ({} -> {})", p.name, p.room, p.opposite_room))
        .collect();
    writeln!(t, "portals of that room: {}", if portals.is_empty() { "none".to_string() } else { portals.join(", ") })?;

    writeln!(t, "doors within 500 units: {}", if r.doors.is_empty() { "none".to_string() } else { format!("\n  {}", r.doors.join("\n  ")) })?;

    match &r.hit {
        Some((hit, point, material)) => {
            writeln!(t, "\nlooking at: {:.0} units away, point ({:.1}, {:.1}, {:.1}), normal ({:.2}, {:.2}, {:.2})",
                hit.dist, point[0], point[1], point[2], hit.normal[0], hit.normal[1], hit.normal[2])?;
            writeln!(t, "  material: {material}")?;
            writeln!(t, "  room whose geometry this is: {}", hit.room.map_or("none".to_string(), |n| n.to_string()))?;
            writeln!(t, "  rooms at that point: {:?}", rooms_at(*point))?;
        }
        None => writeln!(t, "\nlooking at: nothing within range")?,
    }

    // `--pos` takes the camera's own coordinates, with Z negated
    let mut repro = format!("cargo rdev --map {} --pos {:.1},{:.1},{:.1} --yaw {:.1} --pitch {:.1}",
        r.map_path.display(), r.eye[0], r.eye[1], -r.eye[2], r.yaw, r.pitch);
    for (on, flag) in [(!r.culling, "--no-cull"), (r.portal_paths, "--portal-paths"), (!r.first_person, "--free-fly"), (!r.textured, "--wireframe"), (r.room_debug, "--rooms"), (r.show_portals, "--portals"), (r.show_collisions, "--collisions")] {
        if on {
            repro.push(' ');
            repro.push_str(flag);
        }
    }
    if r.sprite_mode != 0 {
        repro.push_str(&format!(" --sprite-mode {}", r.sprite_mode));
    }
    if !r.terrorists.is_empty() {
        writeln!(t, "\nterrorists:")?;
        for line in r.terrorists {
            writeln!(t, "  {line}")?;
        }
    }
    if !r.teams.is_empty() {
        writeln!(t, "\nteams:")?;
        for line in r.teams {
            writeln!(t, "  {line}")?;
        }
    }
    if !r.vehicles.is_empty() {
        writeln!(t, "\nvehicles:")?;
        for line in r.vehicles {
            writeln!(t, "  {line}")?;
        }
    }
    writeln!(t, "\nroster ({} actors; p = operative by player slot, n = character by number):", r.roster.len())?;
    for line in r.roster {
        writeln!(t, "  {line}")?;
    }
    writeln!(t, "\nkill feed (this round, {} kills):", r.kills.len())?;
    for line in r.kills {
        writeln!(t, "  {line}")?;
    }
    if !r.hud.is_empty() {
        writeln!(t, "\nhud:")?;
        for line in r.hud {
            writeln!(t, "  {line}")?;
        }
    }
    if !r.sounds.is_empty() {
        writeln!(t, "\nsounds:")?;
        for line in r.sounds {
            writeln!(t, "  {line}")?;
        }
    }
    if !r.order_keys.is_empty() {
        writeln!(t)?;
        writeln!(t, "order keys (the last ten):")?;
        for line in r.order_keys {
            writeln!(t, "  {line}")?;
        }
    }
    write!(t, "{}", crate::settinglog::dump_block(r.settings))?;
    if !r.log.is_empty() {
        writeln!(t, "\nlatest log:")?;
        for line in r.log {
            writeln!(t, "  {line}")?;
        }
    }
    writeln!(t, "\nreproduce: {repro}")?;
    writeln!(t, "build: {}", option_env!("GIT_HASH").unwrap_or("unknown"))?;
    write_dump_files(&t, rgb, width, height, stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dump_says_where_it_was_saved() {
        assert_eq!(dump_saved_line("debug/dump-17"), "Saved debug/dump-17.png and .txt");
    }

    #[test]
    fn the_saved_line_stays_for_its_time_and_then_goes() {
        let said = Some(dump_said("debug/dump-17", 10.0));
        assert_eq!(dump_line_shown(&said, 10.0), Some("Saved debug/dump-17.png and .txt"));
        assert_eq!(dump_line_shown(&said, 10.0 + DUMP_SAID - 0.01), Some("Saved debug/dump-17.png and .txt"));
        assert_eq!(dump_line_shown(&said, 10.0 + DUMP_SAID), None);
        assert_eq!(dump_line_shown(&None, 0.0), None);
    }
}
