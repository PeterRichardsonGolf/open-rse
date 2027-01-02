//! The added settings' pages: one list that the game's options window and the launcher both read, the
//! HUD's three looks, and which rows of the HUD page belong to which HUD.

use super::Widget;

/// A page: its key, its name, and its rows (the setting and its line)
pub type Page = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

pub const PAGES: [Page; 7] = [
    ("hud", "HUD", &[
        ("hud_style", "HUD LOOK"),
        ("hud_strip", "STRIP LAYOUT"),
        ("hud_strip_scale", "STRIP SIZE"),
        ("hud_strip_opacity", "STRIP OPACITY"),
        ("action_display", "PREFERRED ACTION DISPLAY"),
        ("hud_scale", "HUD SIZE"),
        ("menu_scale", "IN-GAME MENU SIZE"),
        ("hud_panels", "HUD PANELS"),
        ("hud_classic_waypoints", "PLAN WAYPOINTS"),
        ("hud_waypoints", "PLAN WAYPOINTS"),
        ("hud_waypoint_action", "WAYPOINT ACTIONS"),
        ("hud_context_icon", "USE KEY ICON"),
        ("hud_max_aspect", "HUD WIDTH"),
        ("hud_map", "SMALL MAP"),
        ("sensor_panel", "SENSOR SCREEN"),
        ("hud_dev", "FRAME RATE"),
    ]),
    ("view", "VIEW", &[
        ("fov", "FIELD OF VIEW"),
        #[cfg(feature = "viewmodel")]
        ("viewmodel_fov", "WEAPON FIELD OF VIEW"),
        ("camera_follow", "THIRD-PERSON CAMERA"),
        ("cam3p_modern", "OVER-THE-SHOULDER CAMERA"),
        ("cam3p_back", "SHOULDER DISTANCE"),
        ("cam3p_up", "SHOULDER HEIGHT"),
        ("cam3p_side", "SHOULDER TO THE SIDE"),
        ("cam3p_left", "OVER THE LEFT SHOULDER"),
        ("movie_fit", "MOVIES FILL THE SCREEN"),
        ("language", "LANGUAGE"),
    ]),
    ("aim", "AIM AND MOVE", &[
        ("aim_fov_scale", "AIM ZOOM"),
        ("aim_time", "AIM TIME"),
        ("zoom_hold", "HOLD TO ZOOM"),
        ("pad_dpad_zoom", "D-PAD ZOOM WHILE AIMING"),
        ("aim_assist", "PAD AIM ASSIST"),
        ("reticle_set", "RETICLES"),
        ("handling", "GUN HANDLING"),
        ("fire_mode_announce", "SAY THE FIRE MODE"),
        ("throw_to_gun", "GUN BACK AFTER A THROW"),
        ("lean_move", "WALK WHILE LEANING"),
        ("pad_analog_walk", "STICK SETS WALKING SPEED"),
        ("fluid_doors", "FLUID DOOR OPENING"),
    ]),
    ("team", "TEAM", &[
        ("rainbow_ai", "TEAM AI"),
        ("snipe_anywhere", "SNIPE HERE"),
        ("team_room_entry", "TEAM CLEARS THE ROOM AFTER A BANG"),
        ("team_wait_arcs", "WAITING TEAMMATES COVER ARCS"),
        ("team_search_help", "SEARCH HELP"),
        ("team_walk_through", "TEAMMATES PASS THROUGH EACH OTHER"),
        ("watch_late_finish", "WATCHED TEAMS FINISH THE MISSION"),
        ("man_down", "WHEN OPERATIVES FALL"),
        ("hostages_hold_back", "HOSTAGES STAY PUT WHEN CLOSE"),
        ("friendly_fire", "FRIENDLY FIRE"),
    ]),
    ("terrorists", "TERRORISTS", &[
        // par+: elite_balance
        ("elite_balance", "TERRORISTS BY DIFFICULTY"),
        ("footsteps_heard", "TERRORISTS HEAR FOOTSTEPS"),
        ("hear_through_walls", "TERRORISTS HEAR THROUGH WALLS"),
        ("walk_to_any_sound", "TERRORISTS CHECK EVERY SOUND"),
        ("panic_to_cover", "PANIC RUNS TO COVER"),
        ("room_centre_patrol", "PATROL FROM ROOM TO ROOM"),
        ("hunt_safe_distance", "HUNT SAFE DISTANCE"),
        ("hunt_uncapped", "MORE HUNT TERRORISTS (UP TO 120)"),
        ("hunt_teams", "TERRORISTS START IN FIRE TEAMS"),
        ("lan_hunt", "TERRORISTS LEFT IN SHARED HUNTS"),
        ("death_fall_speed", "FASTER TERRORIST FALLS"),
    ]),
    ("mission", "MISSION", &[
        ("map_plans", "SAME-MAP PLANS"),
        ("plan_names", "PLAN NAMES AND BACKUPS"),
        ("prompt_default_plan", "ASK ABOUT HQ'S PLAN"),
        ("prompt_execute", "ASK BEFORE ACTION PHASE"),
        ("plan_3d_routes", "3D PLAN VIEW SHOWS ALL ROUTES"),
        ("require_insertion_point", "START IN INSERTION ZONE"),
        ("start_prompt", "PROMPT FOR GAME START"),
        ("quick_restart", "RESTART IN PAUSE MENU"),
    ]),
    ("effects", "EFFECTS", &[
        ("effective_flashes", "EFFECTIVE FLASHES"),
        ("hostage_flash", "FLASHBANGS STUN HOSTAGES"),
        ("smoke_cloud", "SMOKE BLOCKS SIGHT"),
        ("doors_stop_blasts", "SHUT DOORS STOP BLASTS"),
        ("leaf_concealment", "SHOOT THROUGH LEAVES"),
        ("body_clearance", "KEEP MEN OUT OF WALLS"),
        ("dynamic_blast_light", "BLASTS LIGHT THE WORLD"),
        ("flash_wash", "FLASHBANG DARK AND WASH"),
        ("blast_whiteout", "BLAST WHITE-OUT AND RINGING"),
        ("fx_extras", "EXTRA BLAST AND IMPACT DEBRIS"),
        ("casings", "SPENT CASINGS"),
        ("near_miss_whiz", "BULLET WHIZ"),
        ("corpse_wounds", "WOUNDS ON THE DEAD"),
        ("fog_distance", "FOG DISTANCE"),
    ]),
];

/// The rows of the HUD page only the original HUD's lines use
const ORIGINAL_ROWS: [&str; 5] = ["hud_strip", "hud_strip_scale", "hud_strip_opacity", "action_display", "hud_classic_waypoints"];
/// And those only the modern HUD draws
const MODERN_ROWS: [&str; 5] = ["hud_panels", "hud_waypoints", "hud_context_icon", "hud_max_aspect", "hud_map"];

/// The GAME page's rows that are not shown: three that do nothing in this engine, and one that is on the HUD page
const GAME_LEFT_OUT: [&str; 5] = ["OMW_RECORD_MISSION", "OMW_FORCE_FEEDBACK_DEVICE", "OMW_FORCE_FEEDBACK_MOUSE", "OMW_FORCE_FEEDBACK_JOYSTICK", "OMW_PREFERRED_ACTION_DISPLAY"];

/// Takes the rows `GAME_LEFT_OUT` names off the options window's GAME page; the rows right under one close up
pub fn trim_game_page(widgets: &mut Vec<Widget>) {
    let game = |w: &Widget| w.page.as_deref() == Some("game");
    let named = |w: &Widget| [&w.text_key, &w.tooltip_key].into_iter().flatten().any(|k| GAME_LEFT_OUT.contains(&k.as_str()));
    let mut gone: Vec<i32> = widgets.iter().filter(|w| game(w) && named(w)).map(|w| w.y).collect();
    widgets.retain(|w| !(game(w) && named(w)));
    gone.sort();
    gone.dedup();
    for hole in gone.into_iter().rev() {
        let mut y = hole + super::ROW_PITCH;
        while widgets.iter().any(|w| game(w) && w.y == y) {
            widgets.iter_mut().filter(|w| game(w) && w.y == y).for_each(|w| w.y -= super::ROW_PITCH);
            y += super::ROW_PITCH;
        }
    }
}

/// The words for a setting's choices where the console's would not do
pub fn choice_words(cvar: &str) -> Option<&'static [&'static str]> {
    (cvar == "action_display").then_some(&["ACTION BAR", "MAP AND AMMO", "NOTHING"])
}

/// Whether a row of the HUD page belongs to the HUD in use
pub fn row_shown(cvar: &str, original: bool) -> bool {
    !if original { MODERN_ROWS.contains(&cvar) } else { ORIGINAL_ROWS.contains(&cvar) }
}

/// A ready-made HUD. It is worked out from the other settings and is not saved
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudLook {
    Modern,
    Original,
    Large,
}

pub const LOOKS: [HudLook; 3] = [HudLook::Modern, HudLook::Original, HudLook::Large];
pub const LOOK_NAMES: [&str; 3] = ["MODERN", "ORIGINAL", "ORIGINAL LARGE"];
/// The words on SET THIS PAGE BACK's button on the HUD page
pub const LOOK_BACK: [&str; 3] = ["TO MODERN", "TO ORIGINAL", "TO LARGE"];

/// The strip's size from which the original HUD is the large look
const LARGE_FROM: f32 = 0.8;

/// The look of the settings as they are when the options open
/// What the setting `hud_look` holds: the HUD LOOK last picked, `auto` before one was
pub const LOOK_WORDS: [&str; 4] = ["auto", "modern", "original", "large"];

/// The word `hud_look` keeps for `look`
pub fn look_word(look: HudLook) -> &'static str {
    match look {
        HudLook::Modern => LOOK_WORDS[1],
        HudLook::Original => LOOK_WORDS[2],
        HudLook::Large => LOOK_WORDS[3],
    }
}

/// The look in use: the one picked (`saved`, the setting `hud_look`) while the HUD drawn is still its kind, else as
/// the HUD's settings have it
pub fn look_in_use(modern: bool, strip_scale: f32, saved: &str) -> HudLook {
    LOOKS.into_iter().find(|&l| saved.eq_ignore_ascii_case(look_word(l)) && (l == HudLook::Modern) == modern).unwrap_or_else(|| look_of(modern, strip_scale))
}

pub fn look_of(modern: bool, strip_scale: f32) -> HudLook {
    match (modern, strip_scale >= LARGE_FROM) {
        (true, _) => HudLook::Modern,
        (false, true) => HudLook::Large,
        (false, false) => HudLook::Original,
    }
}

/// What a look writes, each setting with its word as the console takes it (a setting not listed is not touched)
pub fn look_table(look: HudLook) -> &'static [(&'static str, &'static str)] {
    match look {
        HudLook::Modern => &[("hud_style", "modern"), ("hud_waypoints", "1"), ("hud_panels", "1"), ("hud_context_icon", "1"), ("hud_waypoint_action", "1"), ("hud_scale", "1"), ("sensor_panel", "auto")],
        HudLook::Original => &[("hud_style", "original"), ("hud_strip", "overlay"), ("hud_strip_scale", "0.6"), ("hud_strip_opacity", "0.72"), ("hud_classic_waypoints", "1"), ("hud_waypoint_action", "1"), ("hud_scale", "0.9"), ("sensor_panel", "auto"), ("menu_scale", "original")],
        HudLook::Large => &[("hud_style", "original"), ("hud_strip", "overlay"), ("hud_strip_scale", "1"), ("hud_strip_opacity", "1"), ("hud_classic_waypoints", "0"), ("hud_scale", "1"), ("sensor_panel", "auto"), ("menu_scale", "original")],
    }
}

/// ORIGINAL's strip size on a display: 0.6, and with a RESOLUTION set (`mode`) the size that keeps the
/// share of the screen 0.6 has at 640x480, on the slider's steps of 0.1 within its range
pub fn original_strip_scale(framebuffer: [i32; 2], mode: Option<[u32; 2]>) -> f32 {
    let Some(mode) = mode else { return 0.6 };
    let unit = |m| crate::strip::layout::mode_unit(framebuffer, m);
    let (low, high) = crate::strip::layout::SCALE_RANGE;
    ((0.6 * unit([640, 480]) / unit(mode)).clamp(low, high) * 10.0).round() / 10.0
}

/// What a number row's value is, so that it is shown in a unit a player knows
#[derive(Clone, Copy)]
pub enum Unit {
    Count,
    /// A part of one, as a percentage
    Percent,
    /// Times the default
    Times,
    Degrees,
    Seconds,
    /// Map units, as metres
    Metres,
    /// A width over a height, as so many to nine; FULL at the setting's top
    Aspect,
    /// The pad's aim help: off, low, medium, high
    Strength,
    /// No unit a player knows
    None,
}

pub fn unit(key: &str) -> Unit {
    match key {
        "bullet_holes" => Unit::Count,
        "hud_max_aspect" => Unit::Aspect,
        "aim_assist" => Unit::Strength,
        "aim_fov_scale" | "hud_scale" | "hud_strip_scale" | "hud_strip_opacity" => Unit::Percent,
        k if k.ends_with("_volume") => Unit::Percent,
        "sensitivity" => Unit::Times,
        "fov" | "viewmodel_fov" | "hrtf_low_angle" => Unit::Degrees,
        "aim_time" => Unit::Seconds,
        "cam3p_back" | "cam3p_up" | "cam3p_side" => Unit::Metres,
        _ => Unit::None,
    }
}

/// A number to two places, without trailing zeros
pub fn short(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The widest shape the modern HUD's side blocks spread to: 16:9, and FULL where nothing holds them in
pub fn aspect_word(v: f32) -> String {
    let (_, top) = crate::hud_modern::MAX_ASPECT_RANGE;
    if v >= top - 0.01 { "FULL".to_string() } else { format!("{:.0}:9", v * 9.0) }
}

/// The aim help by the nearest of its named strengths, OFF only at nothing
pub fn strength_word(v: f32) -> String {
    let word = match v {
        v if v <= 0.0 => "OFF",
        v if v < 1.5 => "LOW",
        v if v < 2.5 => "MEDIUM",
        _ => "HIGH",
    };
    word.to_string()
}

/// A slider's value as the options window writes beside it: in the setting's unit, else its notch of the twenty
pub fn shown_value(key: &str, v: f32, level: i32, default: f32) -> String {
    match unit(key) {
        Unit::Count => format!("{v:.0}"),
        Unit::Percent => format!("{:.0}%", v * 100.0),
        Unit::Times => format!("{}x", short(v / default)),
        Unit::Degrees => format!("{v:.0}\u{b0}"),
        Unit::Seconds => format!("{} s", short(v)),
        Unit::Metres => format!("{} m", short(v / crate::waypoint::UNITS_PER_METRE)),
        Unit::Aspect => aspect_word(v),
        Unit::Strength => strength_word(v),
        Unit::None => format!("{level} of 20"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The added settings each once, whichever front end reads the list
    #[test]
    fn the_seven_pages_hold_every_added_setting_once() {
        assert_eq!(PAGES.map(|p| p.1), ["HUD", "VIEW", "AIM AND MOVE", "TEAM", "TERRORISTS", "MISSION", "EFFECTS"]);
        let mut all: Vec<&str> = PAGES.iter().flat_map(|p| p.2.iter().map(|r| r.0)).collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n, "a setting is on two pages");
        let expected = if cfg!(feature = "viewmodel") { 81 } else { 80 };
        assert_eq!(n, expected);
        let view = if cfg!(feature = "viewmodel") { 10 } else { 9 };
        assert_eq!(PAGES.map(|p| p.2.len()), [16, view, 12, 10, 11, 8, 14]);
    }

    #[test]
    fn the_game_pages_idle_rows_go_and_the_rows_under_a_gap_close_up() {
        let mut t = String::from("[screens.options]\noverlay = true\n");
        for (key, y, page) in [("OMW_BLOOD", 86, "game"), ("OMW_RECORD_MISSION", 106, "game"), ("OMW_UNLIMITED_PRACTICE", 126, "game"), ("OMW_ALWAYS_RUN", 146, "game"), ("OMW_MOUSE_LOOK", 186, "game"), ("OMW_PREFERRED_RATE_OF_FIRE", 286, "game"), ("OMW_PREFERRED_ACTION_DISPLAY", 306, "game"), ("OMW_FORCE_FEEDBACK_DEVICE", 346, "game"), ("OMW_FORCE_FEEDBACK_MOUSE", 366, "game"), ("OMW_FORCE_FEEDBACK_JOYSTICK", 386, "game"), ("OMW_SOUND_ROW", 126, "sound")] {
            t += &format!("[[screens.options.widgets]]\nkind = \"label\"\nid = -1\nx = 206\ny = {y}\ntext_key = \"{key}\"\npage = \"{page}\"\n\n");
        }
        let mut ws = crate::shell::layout::Menus::parse(&t).unwrap().screen("options").unwrap().widgets.clone();
        trim_game_page(&mut ws);
        let left: Vec<(&str, i32)> = ws.iter().map(|w| (w.text_key.as_deref().unwrap(), w.y)).collect();
        assert_eq!(left, [("OMW_BLOOD", 86), ("OMW_UNLIMITED_PRACTICE", 106), ("OMW_ALWAYS_RUN", 126), ("OMW_MOUSE_LOOK", 186), ("OMW_PREFERRED_RATE_OF_FIRE", 286), ("OMW_SOUND_ROW", 126)]);
    }

    #[test]
    fn the_hud_page_shows_the_rows_of_the_hud_in_use() {
        let shown = |original: bool| PAGES[0].2.iter().filter(|(c, _)| row_shown(c, original)).map(|r| r.1).collect::<Vec<_>>();
        assert_eq!(shown(true), ["HUD LOOK", "STRIP LAYOUT", "STRIP SIZE", "STRIP OPACITY", "PREFERRED ACTION DISPLAY", "HUD SIZE", "IN-GAME MENU SIZE", "PLAN WAYPOINTS", "WAYPOINT ACTIONS", "SENSOR SCREEN", "FRAME RATE"]);
        assert_eq!(shown(false), ["HUD LOOK", "HUD SIZE", "IN-GAME MENU SIZE", "HUD PANELS", "PLAN WAYPOINTS", "WAYPOINT ACTIONS", "USE KEY ICON", "HUD WIDTH", "SMALL MAP", "SENSOR SCREEN", "FRAME RATE"]);
    }

    #[test]
    fn a_look_writes_exactly_its_column_of_the_table() {
        let t = |l| look_table(l).to_vec();
        assert_eq!(t(HudLook::Modern), [("hud_style", "modern"), ("hud_waypoints", "1"), ("hud_panels", "1"), ("hud_context_icon", "1"), ("hud_waypoint_action", "1"), ("hud_scale", "1"), ("sensor_panel", "auto")]);
        assert_eq!(t(HudLook::Original), [("hud_style", "original"), ("hud_strip", "overlay"), ("hud_strip_scale", "0.6"), ("hud_strip_opacity", "0.72"), ("hud_classic_waypoints", "1"), ("hud_waypoint_action", "1"), ("hud_scale", "0.9"), ("sensor_panel", "auto"), ("menu_scale", "original")]);
        assert_eq!(t(HudLook::Large), [("hud_style", "original"), ("hud_strip", "overlay"), ("hud_strip_scale", "1"), ("hud_strip_opacity", "1"), ("hud_classic_waypoints", "0"), ("hud_scale", "1"), ("sensor_panel", "auto"), ("menu_scale", "original")]);
    }

    #[test]
    fn the_look_is_worked_out_from_the_style_and_the_strips_size() {
        assert_eq!(look_of(true, 0.6), HudLook::Modern);
        assert_eq!(look_of(false, 0.8), HudLook::Large);
        assert_eq!(look_of(false, 0.79), HudLook::Original);
        assert_eq!(look_in_use(false, 1.0, "original"), HudLook::Original);
        assert_eq!(look_in_use(false, 0.5, "large"), HudLook::Large);
        assert_eq!(look_in_use(false, 1.0, "auto"), HudLook::Large);
        assert_eq!(look_in_use(true, 1.0, "original"), HudLook::Modern);
    }

    /// With RESOLUTION set the strip keeps its share of the screen: 0.6 times the fit of 640x480 over the fit of that mode
    #[test]
    fn originals_strip_keeps_its_share_of_the_screen_under_a_resolution() {
        assert_eq!(original_strip_scale([3840, 2160], None), 0.6);
        assert_eq!(original_strip_scale([3840, 2160], Some([640, 480])), 0.6);
        assert_eq!(original_strip_scale([3840, 2160], Some([1280, 960])), 1.2);
        assert_eq!(original_strip_scale([3840, 2160], Some([3840, 2160])), 2.5, "held to the slider's top");
        assert_eq!(original_strip_scale([640, 480], Some([320, 240])), 0.5, "held to its bottom");
    }

    /// A player reads what a setting does, not its notch
    #[test]
    fn hud_width_and_aim_assist_say_what_they_do() {
        let wide = |v| shown_value("hud_max_aspect", v, 0, 16.0 / 9.0);
        assert_eq!([wide(16.0 / 9.0), wide(2.41), wide(5.8), wide(6.0)], ["16:9", "22:9", "52:9", "FULL"]);
        let aim = |v| shown_value("aim_assist", v, 13, 2.0);
        assert_eq!([aim(0.0), aim(0.15), aim(1.0), aim(2.0), aim(3.0)], ["OFF", "LOW", "LOW", "MEDIUM", "HIGH"]);
    }
}
