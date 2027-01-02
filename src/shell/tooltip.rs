//! The menus' pop-up tips: the original's rules for when one shows, where and how it looks, and the
//! tips of the settings this engine adds to the options window.
//!
//! A tip shows half a second after the pointer comes onto a control that has one, and goes five
//! seconds after it came on; it shows again only when the pointer leaves the control and comes back.
//! It sits just past the pointer's arrow (one pixel beyond the arrow's art, right and down), kept on
//! the screen, in the DEFAULT font, two pixels in from a one-pixel border, in the colour table's
//! tooltip colours. The player's ShowTooltips setting turns tips off. Where the pointer is when the
//! tip first shows is where it goes; it does not follow the pointer after that.
//!
//! Ours, not the original's (it shows tips for the pointer only): a control the pad or the keys
//! move the focus onto shows its tip after the same delay, for the same time. Its place starts
//! from the original's own anchor for a control (a pixel past its lower right corner) and moves to
//! the nearest height, below or above, where the tip covers no text or control of the window
//! (`at_focus`), so every row stays readable. Also ours: no tip while a dropdown's list is open,
//! and no tip on a screen until the pointer or the focus has moved.

/// Seconds from coming onto a control to its tip, and to the tip going
pub const DELAY: f32 = 0.5;
pub const LIFE: f32 = 5.0;

/// The tip's font, and the pixels between its box and its text
pub const FONT: &str = "DEFAULT";
pub const INSET: f32 = 2.0;

/// The colour table's keys: the text, the box and its border
pub const TEXT: &str = "RSC_TT_TEXT_NORMAL";
pub const BACKGROUND: &str = "RSC_TT_TEXT_BACKGROUND";
pub const BORDER: &str = "RSC_TT_TEXT_BORDER";

/// The longest tip of ours, in characters
pub const MAX_CHARS: usize = 90;

/// The tips of the added settings, by the setting. Adding a row to the options window's added pages
/// (`pages::PAGES`) needs its line here: say what it does and what off (or each end) means.
pub const OURS: &[(&str, &str)] = &[
    // Added settings the menus lacked
    ("hostage_flash", "A flashbang also stuns a hostage who is up, playing alone. Off: it leaves him be."),
    ("hear_through_walls", "Gunfire, blasts and hits carry faintly through walls. Off: rooms and doorways only."),
    ("walk_to_any_sound", "Terrorists go to see any sound, and give up after 10 seconds. Off: as before."),
    ("panic_to_cover", "A badly panicking terrorist runs to near cover. Off: to the level's one panic spot."),
    ("room_centre_patrol", "Patrols walk from one room's middle to another. Off: from spot to spot."),
    ("snipe_anywhere", "A Snipe order needs no target: the team covers the way you face. Off: it needs one."),
    ("team_wait_arcs", "A teammate with nothing to watch faces his place's arc. Off: he faces as he did."),
    ("team_search_help", "Helps a searching team find the last terrorists. Off: it must look."),
    ("team_walk_through", "AI teammates walk through each other, so doors do not jam. Off: they are solid."),
    ("watch_late_finish", "Watching only: teams whose plans are done go on to finish the mission. Off: they stop."),
    ("pad_analog_walk", "With a pad, a light push of the left stick creeps, a full one walks. Off: one pace."),
    ("hud_map", "Modern HUD, playing alone: a small map with its zoom and full-map keys. Off: no map."),
    ("lan_hunt", "A hunt over a network shows the terrorists left, and when it is won. Off: no words."),
    ("movie_fit", "The movies fill the screen, their shape kept. Off: their own size, in the middle."),
    ("fire_mode_announce", "The fire mode key writes FIRE MODE and the mode on the screen. Off: no words."),
    ("cam3p_modern", "The third-person view sits over the shoulder and aims with him. Off: as the original."),
    ("cam3p_back", "How far behind the head. Needs Over-the-shoulder camera on."),
    ("cam3p_up", "How far above the head. Needs Over-the-shoulder camera on."),
    ("cam3p_side", "How far to the side of the head. Needs Over-the-shoulder camera on."),
    ("cam3p_left", "Over the left shoulder instead of the right. Needs Over-the-shoulder camera on."),
    // VIEW
    ("fov", "How wide you see, in degrees across a 4:3 screen. Further right shows more."),
    ("viewmodel_fov", "How wide the held gun is drawn: further left draws it larger and closer."),
    ("viewmodel_ads", "Aiming raises the gun to the middle of the view. Off: it stays at the hip."),
    ("aim_fov_scale", "How far the view zooms in while you aim. Fully left: no zoom."),
    ("aim_time", "How long the gun takes to come up when you aim, and to go back down."),
    ("camera_follow", "Classic: a slow glide after him. Close: stays close and smooth at any frame rate."),
    ("hud_style", "A ready-made HUD in one step. The rows below fine-tune it."),
    ("sensor_panel", "The round sensor screen. Auto: with the modern HUD only."),
    ("hud_scale", "How large the HUD is drawn."),
    ("hud_strip", "Original HUD: the strip in one piece, split to the corners, or without the member page."),
    ("hud_strip_scale", "How large the strip is. 100% is Stock."),
    ("hud_strip_opacity", "How solid the strip is. Left end: see-through."),
    ("action_display", "Original HUD: what is on screen as a mission starts. The view size keys change it."),
    ("hud_panels", "Coloured team boxes behind the modern HUD. Off: just the text and pictures."),
    ("hud_waypoints", "Marks your team's next plan point on the modern HUD. Off: no marker."),
    ("hud_classic_waypoints", "Marks your team's next plan point over the original HUD's view too. Off: no marker."),
    ("hud_waypoint_action", "Names what the team does at that point (WAIT ALPHA, BREACH). Off: not named."),
    ("hud_context_icon", "Shows what the use key would do, such as open a door. Off: not shown."),
    ("hud_max_aspect", "How far the modern HUD spreads across a wide screen. Further right: wider."),
    ("menu_scale", "How large the in-game menu is: its original size, or as large as the main menu."),
    ("hud_dev", "Shows the frame rate at the top right: the number, a small panel, or every row."),
    // GAMEPLAY+
    ("aim_assist", "With a pad, how much a near miss on a terrorist is pulled onto him. Fully left: off."),
    ("pad_dpad_zoom", "Aim trigger held: d-pad up zooms in one step, down zooms out. Off: its usual jobs."),
    ("lean_move", "Lets you walk while leaning. Off: leaning keeps you still, as in the original."),
    ("zoom_hold", "Hold aim to zoom, to the step you last left that gun at; let go to stop. Off: a tap zooms."),
    ("throw_to_gun", "After a grenade throw your primary weapon comes back. Off: the next grenade stays in hand."),
    ("smoke_cloud", "Terrorists and teammates cannot see through a smoke grenade's cloud. Off: it is only seen."),
    ("doors_stop_blasts", "A shut door shields those behind it from blasts and flashes. Off: most do not."),
    ("pad_pointer", "Right stick moves a pointer, RT and LT click. Off: the stick scrolls, as before."),
    ("fluid_doors", "At a door: hold use and turn the wheel or move the mouse, or tap the d-pad up or down."),
    ("friendly_fire", "Your shots and grenades can hurt your team, as in the original. Off: they cannot."),
    ("man_down", "Voice call: a teammate says an operative fell. Lines show it too. Off: the original's."),
    ("hostages_hold_back", "A hostage who caught up waits till you are further off. Off: he closes up sooner."),
    ("body_clearance", "Men stand clear of walls and are not shot through them by a limb. Off: as before."),
    ("leaf_concealment", "Bullets go through leaves, which still hide a man but for their gaps. Off: as before."),
    ("footsteps_heard", "Terrorists take notice of your team's footsteps. Off: they do not hear them."),
    ("effective_flashes", "A flashed terrorist can't see, hear or shoot for 3 to 5 seconds. Off: he can still shoot."),
    ("team_room_entry", "After a flashbang, frag or breach, the team clears the room. Off: it carries on as before."),
    ("map_plans", "On: also list the plans made for this map's other mission types. Off: only this mission's."),
    ("plan_names", "Saving a plan offers its name and asks before replacing another. Off: as the original."),
    ("rainbow_ai", "How your teammates think. Original: the game's own bot. Elite: ours, smarter."),
    // par+: elite_balance
    ("elite_balance", "Elite team AI: slower, wilder terrorists on Recruit, or on Veteran too. Off: never."),
    ("death_fall_speed", "Plays a terrorist's death fall faster, so he lies still sooner. 1x: as the original."),
    ("handling", "Modern: tight at a walk, wide on a sprint; less firing or hurt; frags reach further."),
    ("hunt_safe_distance", "Hunt terrorists start at least this far from your team's start. Off: as the original."),
    ("hunt_teams", "Hunt terrorists start in teams of 1 to 4, away from insertion zones. Off: as original."),
    ("hunt_uncapped", "Hunts can take up to 120 terrorists, not just 30. Off: 30 at most, as the original."),
    ("language", "Which language's fonts the game uses, as Black Ops's language tool sets it."),
    ("reticle_set", "Which reticles to use: the game's own (default) or a set from the rets folder."),
    ("quick_restart", "The pause menu gets RESTART MISSION, same plan, team and kit. Off: as the original."),
    ("start_prompt", "New missions and restarts pause for OK; not in replays or network play. Off: no pause."),
    ("prompt_execute", "Going on from the EXECUTE page asks first. Off: it starts the mission at once."),
    ("prompt_default_plan", "Going on from INTEL asks to use HQ's plan. Off: no question, no plan."),
    ("require_insertion_point", "A team's first waypoint goes only inside an insertion zone. Off: anywhere."),
    // EFFECTS+
    ("dynamic_blast_light", "Blasts and muzzle flashes light up the walls and people near them. Off: they don't."),
    ("flash_wash", "A flashbang not faced, but in sight, also washes the view pale for a moment."),
    ("blast_whiteout", "A near blast shakes, dazzles and rings more than the original's. Off: the original's only."),
    ("plan_3d_routes", "The 3D plan view shows every route, marker and sign. Off: only the selected waypoint."),
    ("fx_extras", "Our own blast and hit debris; a bullet hit shows it in place of the original's."),
    ("casings", "Spent casings bounce and lie on the floor. Off: soon gone, as in the original."),
    ("near_miss_whiz", "A terrorist's bullet passing close by you whizzes. Off: no sound, as in the original."),
    ("fog_distance", "Pushes a foggy level's fog further out. 1x: the mission's own fog, as in the original."),
    ("corpse_wounds", "Shots that hit a dead body leave wounds on it. Off: the dead take no more wounds."),
    ("music_mission", "Original: a short track now and then. Soundtrack: the CD's tracks play in missions."),
    ("music", "Plays the menu music, the debriefing's and the sting when you fall. Off: no music."),
    ("music_volume", "How loud the music is."),
    ("menu_music_volume", "How loud the menu, debriefing and soundtrack music is."),
    ("sound_soft_edge", "A sound eases out near the end of its range. Off: it stops at its end."),
    ("sound_doppler", "A sound coming or going rises or falls in pitch. Off: no shift."),
    ("room_reverb_fade", "The echo fades between rooms. Off: it switches at once."),
    ("room_echo_level", "How loud the rooms' echo is. Full: as the game has it. Half or Quarter: a softer echo."),
];

/// The tip of one of our settings
pub fn ours(cvar: &str) -> Option<&'static str> {
    OURS.iter().find(|(c, _)| *c == cvar).map(|(_, t)| *t)
}

/// Whether a tip shows this long after its control was come onto
pub fn shown(since: f32) -> bool {
    since > DELAY && since < LIFE
}

/// The box around a line this wide in a font this high
pub fn size(text_w: f32, font_h: f32) -> [f32; 2] {
    [text_w + INSET * 2.0, font_h + INSET * 2.0]
}

/// A box at `at` moved back onto a `bounds` wide and high screen where it would run off it: the
/// original keeps one pixel clear of the right and lower edges
pub fn keep_on(at: [f32; 2], size: [f32; 2], bounds: [f32; 2]) -> [f32; 2] {
    let x = if at[0] + size[0] >= bounds[0] { bounds[0] - size[0] - 1.0 } else { at[0] };
    let y = if at[1] + size[1] >= bounds[1] { bounds[1] - size[1] - 1.0 } else { at[1] };
    [x, y]
}

/// Where the pointer's tip goes: one pixel past the arrow's art (`cursor`, its width and height),
/// right and down, kept on the screen
pub fn at_pointer(pointer: [f32; 2], cursor: [f32; 2], size: [f32; 2], bounds: [f32; 2]) -> [f32; 2] {
    keep_on([pointer[0] + cursor[0] + 1.0, pointer[1] + cursor[1] + 1.0], size, bounds)
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// Ours: where the tip of a control with the focus goes. It starts a pixel past the control's lower
/// right corner (the original's anchor for a control), kept on the screen, and goes to the nearest
/// height, below or above, where it covers none of `taken` (the window's text and controls, the
/// focused one's too), so that no row is hidden. Where no height is free, a pixel below the control,
/// or above it at the foot of the screen.
pub fn at_focus(rect: [f32; 4], size: [f32; 2], bounds: [f32; 2], taken: &[[f32; 4]]) -> [f32; 2] {
    let [x, y, w, h] = rect;
    let start = keep_on([x + w + 1.0, y + h + 1.0], size, bounds);
    let fits = |ty: f32| ty >= 0.0 && ty + size[1] < bounds[1] && !taken.iter().any(|t| overlaps([start[0], ty, size[0], size[1]], *t));
    // The heights worth trying: just below or above the control, and just below or above each
    // thing taken (the free bands start and end there)
    let mut tries = vec![y + h + 1.0, y - size[1] - 1.0];
    for t in taken {
        tries.push(t[1] + t[3] + 1.0);
        tries.push(t[1] - size[1] - 1.0);
    }
    // How far the tip is from the control, and below before above at the same distance
    let gap = |ty: f32| if ty >= y { (ty - (y + h), 0) } else { (y - (ty + size[1]), 1) };
    tries.into_iter().filter(|ty| fits(*ty)).min_by(|a, b| gap(*a).0.total_cmp(&gap(*b).0).then(gap(*a).1.cmp(&gap(*b).1)))
        .map(|ty| [start[0], ty])
        .unwrap_or_else(|| if start[1] < y + h { [start[0], (y - size[1] - 1.0).max(0.0)] } else { start })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tip_shows_after_half_a_second_and_goes_at_five() {
        assert!(!shown(0.0));
        assert!(!shown(0.5), "not at the delay itself: after it");
        assert!(shown(0.51));
        assert!(shown(4.99));
        assert!(!shown(5.0), "gone at the end of its life");
        assert!(!shown(60.0), "and does not come back by itself");
    }

    #[test]
    fn the_box_is_the_text_and_two_pixels_round_it() {
        assert_eq!(size(100.0, 11.0), [104.0, 15.0]);
    }

    #[test]
    fn the_pointer_tip_sits_past_the_arrow_and_stays_on_the_screen() {
        let screen = [640.0, 480.0];
        // An arrow 32 by 32: the tip starts a pixel past its lower right corner
        assert_eq!(at_pointer([100.0, 50.0], [32.0, 32.0], [80.0, 15.0], screen), [133.0, 83.0]);
        // Near the right edge it moves left so that it ends a pixel clear of the edge
        assert_eq!(at_pointer([600.0, 50.0], [32.0, 32.0], [80.0, 15.0], screen), [559.0, 83.0]);
        // and near the bottom, up
        assert_eq!(at_pointer([100.0, 460.0], [32.0, 32.0], [80.0, 15.0], screen), [133.0, 464.0]);
        // Touching the edge counts as running off (the original's test is >=)
        assert_eq!(at_pointer([100.0, 50.0], [0.0, 0.0], [539.0, 15.0], screen), [100.0, 51.0]);
        assert_eq!(at_pointer([100.0, 50.0], [0.0, 0.0], [540.0, 15.0], screen), [99.0, 51.0]);
    }

    #[test]
    fn a_focused_controls_tip_goes_to_the_nearest_free_height() {
        let screen = [640.0, 480.0];
        // Nothing around: a pixel past the control's lower right corner
        let r = [181.0, 146.0, 13.0, 13.0];
        assert_eq!(at_focus(r, [300.0, 15.0], screen, &[r]), [195.0, 160.0]);
        // A wide tip on a control at the right is pulled left, still below it
        let r = [461.0, 266.0, 142.0, 15.0];
        assert_eq!(at_focus(r, [400.0, 15.0], screen, &[r]), [239.0, 282.0]);
        // At the foot of the screen it goes above the control instead of over it
        let r = [24.0, 455.0, 133.0, 24.0];
        assert_eq!(at_focus(r, [200.0, 15.0], screen, &[r]), [158.0, 439.0]);
        // Rows of 20 with a free one two below: the tip skips the next row (it would hide it) and
        // takes the free one, the nearest height where it covers nothing
        let rows: Vec<[f32; 4]> = [0, 1, 2, 4, 5].iter().map(|k| [181.0, 64.0 + 20.0 * *k as f32, 400.0, 16.0]).collect();
        let at = at_focus(rows[1], [300.0, 15.0], screen, &rows);
        assert!(!rows.iter().any(|t| overlaps([at[0], at[1], 300.0, 15.0], *t)), "{at:?} hides a row");
        assert_eq!(at[1], 64.0 + 20.0 * 2.0 + 16.0 + 1.0, "in the free row's band, just under row 2");
        // A free band above that is nearer wins over one further below
        let rows: Vec<[f32; 4]> = [2, 3, 4, 7].iter().map(|k| [181.0, 64.0 + 20.0 * *k as f32, 400.0, 16.0]).collect();
        let at = at_focus(rows[0], [300.0, 15.0], screen, &rows);
        assert_eq!(at[1], 64.0 + 40.0 - 15.0 - 1.0, "just above row 2");
    }

    #[test]
    fn our_tips_are_short_plain_lines_one_per_setting() {
        for (cvar, tip) in OURS {
            assert!(!tip.is_empty() && tip.chars().count() <= MAX_CHARS, "{cvar}: {} characters", tip.chars().count());
            assert!(tip.chars().next().is_some_and(char::is_uppercase), "{cvar}: starts with a capital");
            assert!(tip.ends_with('.'), "{cvar}: a sentence");
            assert!(!tip.contains("cvar") && !tip.contains('_'), "{cvar}: no setting names in a tip");
            assert_eq!(OURS.iter().filter(|(c, _)| c == cvar).count(), 1, "{cvar} twice");
        }
    }
}
