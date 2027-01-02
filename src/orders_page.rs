//! The strip's orders page in the game: when it is up, the pointer and the mouse look, and the
//! orders its buttons give. What it shows and takes is `strip::orders`.

use rogue_reborn::hud_modern::HudStyle;
use rogue_reborn::sim::Sim;
use rogue_reborn::sim::squad::object_types;
use rogue_reborn::strip::orders::{command, panel_point, says_unable, Event, Pointing};
use rogue_reborn::strip::page::BarPage;
use rogue_reborn::strip::{layout, PageMode};

use crate::input::{grab_cursor, Controls};
use crate::shell_gl::Fit;

/// The sound a press makes
pub(crate) const PRESS_SOUND: &str = "I_Action.wav";

/// Where the strip of this frame stands and whether the game lets the page be up
pub(crate) struct Around {
    /// The original's video mode, a unit of whose windows the strip is drawn at
    pub mode: [u32; 2],
    /// The mission is still on, with a squad to order, and nothing else is over the screen
    pub playing: bool,
}

/// Work the page for one frame, after the window's input and before the ticks. True when a button
/// went down, which makes its sound.
pub(crate) fn step(c: &mut Controls, sim: &Sim, around: Around) -> bool {
    let original = HudStyle::from_index(c.toggles.hud_style) == HudStyle::Original;
    let replay = c.session.playback.is_some();
    // Typed or left over where the key does nothing: back to the members
    if PageMode::from_setting(c.toggles.action_page) == PageMode::Orders && !BarPage::Orders.allowed(original, replay) {
        c.toggles.action_page = PageMode::Member as usize;
    }
    let level = rogue_reborn::viewport::level_of_setting(c.toggles.view_level);
    let active = around.playing && PageMode::from_setting(c.toggles.action_page) == PageMode::Orders && c.session.net.is_none() && c.toggles.first_person && !c.toggles.map.is_open() && !c.toggles.menu_open && !c.prompt.is_open() && rogue_reborn::viewport::panel_shown(level);
    if !active {
        if c.toggles.orders.input.active {
            c.toggles.orders.input = Default::default();
            (c.toggles.orders.pointing, c.toggles.orders.pointer, c.toggles.orders.arrow) = (Pointing::default(), None, None);
            // The mouse looks again, unless something else has the pointer now
            if !c.toggles.menu_open && !c.prompt.is_open() {
                grab_cursor(c.window, true);
            }
        }
        return false;
    }
    if !c.toggles.orders.input.active {
        c.toggles.orders.input.active = true;
        // What was held does not go on holding: the man stands
        c.console.let_go();
        c.toggles.attack_held.clear();
        c.toggles.run_latch = false;
        c.pressed.hand_off(c.toggles.zoom_hold);
        c.toggles.orders.pointer = None;
    }
    if c.window.get_cursor_mode() != glfw::CursorMode::Hidden {
        c.window.set_cursor_mode(glfw::CursorMode::Hidden);
    }
    let objects = object_types(sim);
    let framebuffer: [i32; 2] = c.window.get_framebuffer_size().into();
    let (width, height) = c.window.get_size();
    let at = c.window.get_cursor_pos();
    // The pointer moves the hover only when it moves, so that it does not take the pad's place
    if c.toggles.orders.pointer != Some(at) {
        c.toggles.orders.pointer = Some(at);
        let pixel = [at.0 as f32 * framebuffer[0] as f32 / width.max(1) as f32, at.1 as f32 * framebuffer[1] as f32 / height.max(1) as f32];
        c.toggles.orders.arrow = Some(pixel);
        let pieces = layout::pieces(Fit::PANEL_UNITS, layout::StripLayout::from_name(c.toggles.hud_strip), framebuffer, around.mode, c.toggles.hud_strip_scale, PageMode::Orders);
        let fit = Fit::panel(framebuffer, around.mode);
        match panel_point(pixel, &pieces, fit.scale, fit.offset, Fit::PANEL_UNITS[1]) {
            Some(point) => c.toggles.orders.pointing.move_to(point, &objects),
            None => c.toggles.orders.pointing.hover = None,
        }
    }
    let mut pressed_a_button = false;
    for event in std::mem::take(&mut c.toggles.orders.input.events) {
        let pointing = &mut c.toggles.orders.pointing;
        match event {
            Event::Press | Event::Confirm => pressed_a_button |= pointing.press(),
            Event::Nav(way) => pointing.nav(way, &objects),
            Event::Leave => {
                pointing.leave();
                c.toggles.action_page = PageMode::Member as usize;
            }
            Event::Release => {
                if let Some(button) = pointing.release() {
                    let order = command(button, &objects);
                    c.toggles.orders.given = says_unable(button).then_some(order);
                    c.pressed.give_order(order);
                }
            }
        }
    }
    pressed_a_button
}
