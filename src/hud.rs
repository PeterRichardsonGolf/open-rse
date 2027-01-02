//! The heads-up display: status text, crosshair, and the dot font that stands in for the game's
//! fonts when they are not there.

use std::cell::RefCell;
use std::collections::HashMap;

use rogue_reborn::concussion;
use rogue_reborn::ui::font::{Font, InGameText};
use rogue_reborn::hud_layout::{HudLayout, TEXT};
use rogue_reborn::net::meter::{FIX, Meter, WINDOW};
use rogue_reborn::reticle::Layout;
use rogue_reborn::sim::TICK;

use crate::opengl::*;

/// What a flashbang leaves on the view (see flash.rs): the dark over the scene, the white wash of
/// one not looked at, and the afterimage with its picture
pub struct FlashLook {
    /// The whole view white (the original's, right after a flash)
    pub white: bool,
    pub wash: f32,
    /// Its middle and half sizes as fractions of the view from the top left, its color and its picture
    pub image: Option<([f32; 2], [f32; 2], [f32; 4], u32)>,
}

/// `view` is the 3D view's rectangle in the window (x, y, width, height, y down): the look is over it and
/// nowhere else.
pub fn draw_flash_look(win_w: i32, win_h: i32, view: [i32; 4], look: &FlashLook) {
    if !look.white && look.wash <= 0.003 && look.image.is_none() {
        return;
    }
    let (w, h) = (win_w.max(1) as f32, win_h.max(1) as f32);
    // The view's edges, up from the window's bottom
    let (left, right, bottom, top) = (view[0] as f32, (view[0] + view[2]) as f32, h - (view[1] + view[3]) as f32, h - view[1] as f32);
    let cover = |r: f32, g: f32, b: f32, a: f32| unsafe {
        glColor4f(r, g, b, a);
        glBegin(GL_QUADS);
        for (x, y) in [(left, bottom), (right, bottom), (right, top), (left, top)] {
            glVertex3f(x, y, 0.0);
        }
        glEnd();
    };
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, w, 0.0, h);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        if look.white {
            cover(1.0, 1.0, 1.0, 1.0);
        }
        if look.wash > 0.003 {
            cover(1.0, 1.0, 1.0, look.wash);
        }
        if let Some((at, half, [r, g, b, a], tex)) = look.image {
            glColor4f(r, g, b, a);
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, tex);
            // From the top: the picture's first row is its top
            glBegin(GL_QUADS);
            for (x, y, u, v) in [(-1.0, -1.0, 0.0, 0.0), (1.0, -1.0, 1.0, 0.0), (1.0, 1.0, 1.0, 1.0), (-1.0, 1.0, 0.0, 1.0)] {
                glTexCoord2f(u, v);
                let [px, py] = rogue_reborn::viewport::fraction_to_window(view, [at[0] + x * half[0], at[1] + y * half[1]]);
                glVertex3f(px, h - py, 0.0);
            }
            glEnd();
            glDisable(GL_TEXTURE_2D);
        }
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// The side of each corner's picture in the original's observer frame, in pixels: drawn at that
/// size, not scaled with the view
const OBSERVER_CORNER: f32 = 32.0;

/// Where the original's observer frame and caption are, as it shows them at 1920x1080 with the 3D
/// view 0 to 955 down: the frame's rectangle runs 370
/// to 1550 across and 175 to 778 down, and the caption's middle is at (960, 790). Each is kept at
/// the same fraction of another view. Returns the four corners' top left in the window (pixels
/// across and down: top left, bottom left, top right, bottom right, as the picture has them) and
/// the caption's middle and its baseline.
pub fn observer_places(view: [i32; 4]) -> ([[f32; 2]; 4], [f32; 2]) {
    let (w, h) = (view[2] as f32, view[3] as f32);
    let across = |x: f32| view[0] as f32 + x / 1920.0 * w;
    let down = |y: f32| view[1] as f32 + y / 955.0 * h;
    let (left, right, top, bottom) = (across(370.0), across(1550.0), down(175.0), down(778.0));
    let corners = [[left, top], [left, bottom - OBSERVER_CORNER], [right - OBSERVER_CORNER, top], [right - OBSERVER_CORNER, bottom - OBSERVER_CORNER]];
    // 790 is the middle of the small letters: the baseline is half their height lower
    (corners, [across(960.0), down(790.0) + TEXT / 2.0])
}

/// The original's observer frame and caption over the view while the player watches: the four
/// corners of its picture (32 pixels square each, top to bottom in it: top left, bottom left, top
/// right, bottom right) and the caption in the message font, white. Both at the pictures' and the
/// font's own size, where the original's shot has them (see `observer_places`).
pub fn draw_observer(win_w: i32, win_h: i32, view: [i32; 4], frame: Option<u32>, caption: &str) {
    let h = win_h.max(1) as f32;
    let (corners, [cx, baseline]) = observer_places(view);
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, win_w.max(1) as f32, 0.0, h);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(1.0, 1.0, 1.0, 1.0);
        if let Some(tex) = frame {
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, tex);
            glBegin(GL_QUADS);
            for (k, [left, top]) in corners.into_iter().enumerate() {
                let (v0, v1) = (k as f32 / 4.0, (k + 1) as f32 / 4.0);
                for (dx, dy, u, v) in [(0.0, OBSERVER_CORNER, 0.0, v1), (OBSERVER_CORNER, OBSERVER_CORNER, 1.0, v1), (OBSERVER_CORNER, 0.0, 1.0, v0), (0.0, 0.0, 0.0, v0)] {
                    glTexCoord2f(u, v);
                    glVertex3f(left + dx, h - (top + dy), 0.0);
                }
            }
            glEnd();
            glDisable(GL_TEXTURE_2D);
        }
        glPushMatrix();
        glTranslatef(cx, h - baseline, 0.0);
        write(InGameText::Message, true, caption, -text_width(InGameText::Message, true, caption, TEXT) / 2.0, 0.0, TEXT);
        glPopMatrix();
        glDisable(GL_BLEND);
        glColor4f(1.0, 1.0, 1.0, 1.0);
    }
}

// Heads-up display: the weapon's reticle at the center (see `ReticleDraw`), status lines bottom-left, the latest kills top-left
// (each with its color, under the lag meter if it is shown, with the time now) and a message
// under the reticle. Leaves the 2D projection set; the
// debug text that follows re-enables depth testing. The text's size and place come from the
// layout (see hud_layout.rs), which holds them to the corners of the picture at the size of the
// original's, and so do the reticle's. With the HUD in the original's style (`original`) the
// text is in the game's fonts; under the modern HUD the lag meter keeps the dot font, and the kill
// feed is not drawn here: its lines are among the modern HUD's messages at the top centre.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud(win_w: i32, win_h: i32, layout: &HudLayout, status: &[String], message: &str, hit_marker: bool, veil: f32, daze: f32, feed: &[(String, [f32; 3])], reticle: Option<&ReticleDraw>, meter: Option<(&Meter, f64)>, original: bool, view: [i32; 4], reticle_shift: [f32; 2]) {
    // The middle of the 3D view, in pixels up from the window's bottom
    let view_centre = [view[0] as f32 + view[2] as f32 / 2.0, win_h as f32 - view[1] as f32 - view[3] as f32 / 2.0];
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, win_w.max(1) as f32, 0.0, win_h.max(1) as f32);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_TEXTURE_2D);

        // The eyes squinting shut against a blast, to a dark slit
        if daze > 0.01 {
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            // Rings of dark from the edge of the clear middle out past the corners, coming on
            // quickly at first so the tunnel has a wall and not just a dim edge
            let (cx, cy) = (view_centre[0], view_centre[1]);
            let corner = (view[2] as f32 / 2.0).hypot(view[3] as f32 / 2.0);
            // The edge of the eye, scaled so that it reaches past every corner of the screen
            let corner_angle = (view[3] as f32 / 2.0).atan2(view[2] as f32 / 2.0);
            let outer = corner * 1.05 / concussion::eye(corner_angle);
            let inner = outer * concussion::clear_radius(daze);
            let edge = concussion::edge_darkness(daze);
            const SEGMENTS: usize = 64;
            const RINGS: usize = 8;
            let ring = |k: usize| {
                let t = k as f32 / RINGS as f32;
                (inner + (outer - inner) * t, edge * (t / 0.5).min(1.0).powf(0.6))
            };
            for k in 0..RINGS {
                glBegin(GL_TRIANGLE_STRIP);
                for i in 0..=SEGMENTS {
                    let a = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
                    let (s, c) = a.sin_cos();
                    let reach = concussion::eye(a);
                    for (radius, alpha) in [ring(k), ring(k + 1)] {
                        glColor4f(0.0, 0.0, 0.0, alpha);
                        glVertex3f(cx + c * radius * reach, cy + s * radius * reach, 0.0);
                    }
                }
                glEnd();
            }
            glDisable(GL_BLEND);
        }

        // The white-out from a blast close by
        if veil > 0.01 {
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glColor4f(1.0, 0.97, 0.92, veil.min(1.0) * 0.9);
            glBegin(GL_QUADS);
            let (left, right, bottom, top) = (view[0] as f32, (view[0] + view[2]) as f32, win_h as f32 - (view[1] + view[3]) as f32, win_h as f32 - view[1] as f32);
            for (x, y) in [(left, bottom), (right, bottom), (right, top), (left, top)] {
                glVertex3f(x, y, 0.0);
            }
            glEnd();
            glDisable(GL_BLEND);
        }

        // The reticle is at the middle of the view, or where the operative watched aims
        let (cx, cy) = (view_centre[0] + reticle_shift[0], view_centre[1] + reticle_shift[1]);
        if let Some(r) = reticle {
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            // The centre's picture (or the pieces it came apart in), then the four arms in the marker's
            if let Some((t, rect)) = r.center_tex.zip(r.layout.center) {
                let [red, green, blue] = r.center_color;
                glColor4f(red, green, blue, 1.0);
                reticle_quad(Some(t), rect, cx, cy);
            }
            for (t, rect) in r.piece_tex.iter().zip(&r.layout.pieces) {
                let [red, green, blue] = r.center_color;
                glColor4f(red, green, blue, 1.0);
                reticle_quad(Some(*t), *rect, cx, cy);
            }
            // A range finder's figure, in the game's font at its own size, its left edge and top
            // placed from the middle of the view
            if let Some((text, offset, [red, green, blue])) = &r.text {
                let [right, down] = rogue_reborn::reticle::text_place([view[2] as f32, view[3] as f32], *offset);
                let top = view_centre[1] - down;
                glColor4f(*red, *green, *blue, 1.0);
                let height = with_font(InGameText::Range, true, |font, tex| if tex.is_some() { font.height() } else { TEXT });
                write(InGameText::Range, true, text, (view_centre[0] + right).round(), (top - height).round(), TEXT);
                glEnable(GL_BLEND);
                glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            }
            // The black round the arms, as clear as they are: their own picture
            for rim in r.layout.rims.iter().flatten().filter(|a| a[2] > a[0] && a[3] > a[1]) {
                glColor4f(0.0, 0.0, 0.0, 1.0);
                reticle_quad(r.marker_tex, *rim, cx, cy);
            }
            let [red, green, blue] = if hit_marker { [1.0, 0.25, 0.25] } else { r.marker_color };
            glColor4f(red, green, blue, 1.0);
            for arm in r.layout.arms.iter().filter(|a| a[2] > a[0] && a[3] > a[1]) {
                reticle_quad(r.marker_tex, *arm, cx, cy);
            }
            glDisable(GL_TEXTURE_2D);
            glDisable(GL_BLEND);
        }

        // The text is laid out in the original's units, from the area's left edge
        glPushMatrix();
        glTranslatef(layout.left, 0.0, 0.0);
        glScalef(layout.scale, layout.scale, 1.0);
        glColor3f(1.0, 1.0, 1.0);
        let [status_x, status_y] = layout.status();
        for (i, line) in status.iter().enumerate() {
            write(InGameText::Status, original, line, status_x, status_y - i as f32 * TEXT * 1.5, TEXT);
        }
        // The kill feed and the lag meter stand under the status block, which is at the top left
        let [feed_x, feed_y] = layout.feed();
        let feed_y = feed_y - layout.status_clearance(status.len());
        let feed_top = match meter {
            Some((meter, now)) => draw_lag_meter(feed_y, meter, now, original) - TEXT - 8.0,
            None => feed_y,
        };
        for (i, (line, color)) in feed.iter().enumerate() {
            glColor3f(color[0], color[1], color[2]);
            write(InGameText::Feed, original, line, feed_x, feed_top - i as f32 * TEXT * 1.5, TEXT);
        }
        if !message.is_empty() {
            glColor3f(1.0, 0.85, 0.3);
            let [middle, mut y] = layout.message();
            // The message is below the middle of the view
            y += (view_centre[1] - win_h as f32 / 2.0) / layout.scale;
            write(InGameText::Message, original, message, middle - text_width(InGameText::Message, original, message, TEXT) / 2.0, y, TEXT);
        }
        glPopMatrix();
        glColor3f(1.0, 1.0, 1.0);
    }
}

/// What the reticle is drawn from: where its parts go, in pixels from the middle of the view,
/// the pictures of its arms and its centre (a picture's black is clear), and their colours
pub struct ReticleDraw {
    pub layout: Layout,
    pub marker_tex: Option<u32>,
    pub center_tex: Option<u32>,
    /// The pictures of the layout's pieces, in their order
    pub piece_tex: Vec<u32>,
    pub marker_color: [f32; 3],
    pub center_color: [f32; 3],
    /// A range finder's text, where it starts (pixels right and up from the middle) and its colour
    pub text: Option<(String, [f32; 2], [f32; 3])>,
    /// Whether it blinks as the spread closes (`reticle::blinks`)
    pub blinks: bool,
}

impl ReticleDraw {
    /// As one picture of its blink shows it (`Blink::step` with the view's own `blink`): none while it is hidden. One
    /// that does not blink is left as it is, and so is the blink
    pub fn blink(mut self, blink: &std::cell::Cell<rogue_reborn::reticle::Blink>, left: f32, dt: f32) -> Option<ReticleDraw> {
        use rogue_reborn::reticle::Flicker;
        if !self.blinks {
            return Some(self);
        }
        let mut state = blink.get();
        let look = state.step(left, dt);
        blink.set(state);
        match look {
            Flicker::Hidden => return None,
            Flicker::Bright => [self.marker_color, self.center_color] = [self.marker_color, self.center_color].map(rogue_reborn::reticle::bright),
            Flicker::Plain => {}
        }
        Some(self)
    }
}

/// A rectangle `[left, bottom, right, top]` in pixels from the point (`cx`, `cy`), with the
/// whole of `tex` on it, or plain without one
unsafe fn reticle_quad(tex: Option<u32>, rect: [f32; 4], cx: f32, cy: f32) {
    unsafe {
        match tex {
            Some(t) => {
                glEnable(GL_TEXTURE_2D);
                glBindTexture(GL_TEXTURE_2D, t);
            }
            None => glDisable(GL_TEXTURE_2D),
        }
        glBegin(GL_QUADS);
        for (x, y, u, v) in [(rect[0], rect[1], 0.0, 1.0), (rect[2], rect[1], 1.0, 1.0), (rect[2], rect[3], 1.0, 0.0), (rect[0], rect[3], 0.0, 0.0)] {
            glTexCoord2f(u, v);
            glVertex3f(cx + x, cy + y, 0.0);
        }
        glEnd();
    }
}

/// The lag meter, its first line's foot at `top`: two lines of figures, then a graph of the last
/// few seconds, newest on the right. The upper band has a column a frame, for how much the view of
/// the other players has in hand: blue up while there is a later snapshot to move toward, yellow
/// down when there is none and they stall. The lower band has a column a snapshot: green up to its
/// ping (the top is 200 ms, or the next 100 above the worst, and is written beside it), red the
/// whole height for one that never came, and yellow down from the top for a fix of the player's
/// position (20 units the whole height). Returns where it ends.
fn draw_lag_meter(top: f32, meter: &Meter, now: f64, original: bool) -> f32 {
    let f = meter.figures();
    let ms = |s: f32| (s * 1000.0).round();
    let scale = 14.0f32;
    let line = scale * 1.5;
    let ping_color = if f.ping < 0.06 { [0.4, 1.0, 0.4] } else if f.ping < 0.12 { [1.0, 0.85, 0.3] } else { [1.0, 0.3, 0.3] };
    let figures = [
        (format!("PING {} MS  JITTER {} MS  LOSS {:.0}%", ms(f.ping), ms(f.jitter), f.loss * 100.0), ping_color),
        (format!("VIEW {} MS  FIXES {} MAX {:.0}  IN {:.1} KB/S  OUT {:.1} KB/S", ms(f.view), f.fixes, f.worst_fix, f.bytes_in / 1000.0, f.bytes_out / 1000.0), [1.0, 1.0, 1.0]),
    ];
    for (i, (text, color)) in figures.iter().enumerate() {
        unsafe { glColor3f(color[0], color[1], color[2]) };
        write(InGameText::Dev, original, text, 12.0, top - i as f32 * line, scale);
    }

    let (left, width) = (12.0f32, 280.0f32);
    let (shown_h, ping_h) = (30.0f32, 50.0f32);
    let graph_top = top - line - 8.0;
    let middle = graph_top - shown_h / 2.0;
    let bottom = graph_top - shown_h - ping_h;
    let x = |at: f64| left + width * (1.0 - ((now - at) / WINDOW) as f32).clamp(0.0, 1.0);
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32| unsafe {
        glVertex3f(x0, y0, 0.0);
        glVertex3f(x1, y0, 0.0);
        glVertex3f(x1, y1, 0.0);
        glVertex3f(x0, y1, 0.0);
    };
    unsafe {
        glEnable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(0.0, 0.0, 0.0, 0.5);
        glBegin(GL_QUADS);
        quad(left, bottom, left + width, graph_top);
        glEnd();
        glDisable(GL_BLEND);

        // The view: blue up to 100 ms in hand, yellow down when it has run dry
        glBegin(GL_LINES);
        for s in &meter.shown {
            let x = x(s.at);
            if s.ahead < TICK / 2.0 {
                glColor3f(1.0, 0.85, 0.2);
                glVertex3f(x, middle, 0.0);
                glVertex3f(x, middle - shown_h / 2.0, 0.0);
            } else {
                glColor3f(0.3, 0.5, 1.0);
                glVertex3f(x, middle, 0.0);
                glVertex3f(x, middle + (s.ahead / 0.1).min(1.0) * shown_h / 2.0, 0.0);
            }
        }
        // The line between the bands, and halfway up the lower one
        glColor3f(0.5, 0.5, 0.5);
        glVertex3f(left, bottom + ping_h, 0.0);
        glVertex3f(left + width, bottom + ping_h, 0.0);
        glColor3f(0.3, 0.3, 0.3);
        glVertex3f(left, bottom + ping_h / 2.0, 0.0);
        glVertex3f(left + width, bottom + ping_h / 2.0, 0.0);
        glEnd();

        let worst = meter.columns.iter().filter_map(|c| c.ping).fold(0.0f32, f32::max);
        let full = (worst * 10.0).ceil().max(2.0) / 10.0;
        glColor3f(0.6, 0.6, 0.6);
        write(InGameText::Dev, original, &format!("{} MS", (full * 1000.0).round()), left + width + 6.0, bottom + ping_h - 10.0, 10.0);
        write(InGameText::Dev, original, &format!("{} MS", (full * 500.0).round()), left + width + 6.0, bottom + ping_h / 2.0 - 5.0, 10.0);

        let column = (width * meter.interval().unwrap_or(2.0 * TICK) / WINDOW as f32).max(1.0);
        glBegin(GL_QUADS);
        for c in &meter.columns {
            let x = x(c.at);
            if c.lost {
                glColor3f(1.0, 0.2, 0.2);
                quad(x - column, bottom, x, bottom + ping_h);
                continue;
            }
            if let Some(ping) = c.ping {
                glColor3f(0.3, 0.9, 0.3);
                quad(x - column, bottom, x, bottom + (ping / full).min(1.0) * ping_h);
            }
            if c.fix >= FIX {
                glColor3f(1.0, 0.85, 0.2);
                quad(x - column, bottom + ping_h * (1.0 - (c.fix / 20.0).min(1.0)), x, bottom + ping_h);
            }
        }
        glEnd();
        glColor3f(1.0, 1.0, 1.0);
    }
    bottom
}

/// A tag over each selected teammate: where its middle is, in pixels from the window's bottom left,
/// and what it says. Drawn after `draw_hud`, which leaves the 2D projection set.
pub fn draw_tags(win_w: i32, win_h: i32, layout: &HudLayout, tags: &[([f32; 2], String)]) {
    unsafe {
        // Pixels up from the bottom: the modern HUD before this leaves the top as zero
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, win_w.max(1) as f32, 0.0, win_h.max(1) as f32);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_TEXTURE_2D);
        glColor3f(0.45, 1.0, 0.45);
    }
    // In the HUD's units, a font's pixel to a unit, as the rest of its text
    for ([x, y], text) in tags {
        unsafe {
            glPushMatrix();
            glTranslatef(*x, *y, 0.0);
            glScalef(layout.scale, layout.scale, 1.0);
        }
        write(InGameText::Tag, true, text, -text_width(InGameText::Tag, true, text, TEXT) / 2.0, 0.0, TEXT);
        unsafe {
            glPopMatrix();
        }
    }
    unsafe {
        glColor3f(1.0, 1.0, 1.0);
    }
}

// The original's fonts for the HUD's text, by name, and their textures (None without the game's
// fonts: the dot font then), loaded by the first frame that writes in them, when GL is ready
thread_local! {
    static FONTS: RefCell<HashMap<&'static str, (Font, Option<u32>)>> = RefCell::new(HashMap::new());
    // The gamedata::changes count the fonts were read at: a language chosen since reads them again
    static FONTS_READ: std::cell::Cell<u64> = std::cell::Cell::new(0);
}

// The font for `kind` with the HUD in the original's style or not (see `InGameText::font_for`),
// and its texture: no texture is the dot font
fn with_font<R>(kind: InGameText, original: bool, f: impl FnOnce(&Font, Option<u32>) -> R) -> R {
    let Some(name) = kind.font_for(original) else { return f(&Font::dots(TEXT as usize), None) };
    FONTS.with(|fonts| {
        let mut fonts = fonts.borrow_mut();
        let changes = rogue_reborn::gamedata::changes();
        if FONTS_READ.replace(changes) != changes {
            fonts.clear();
        }
        let (font, tex) = fonts.entry(name).or_insert_with(|| {
            let font = Font::original_or_dots(name, TEXT as usize);
            let tex = crate::ui_gl::upload_font(&font);
            (font, tex)
        });
        f(font, *tex)
    })
}

/// How wide `write` makes the line, in the units it is drawn in
fn text_width(kind: InGameText, original: bool, text: &str, dots: f32) -> f32 {
    with_font(kind, original, |font, tex| match tex {
        Some(_) => font.width(text),
        None => dots * 0.8 * text.chars().count() as f32,
    })
}

/// A line in the original's font for `kind`, its cells' foot at `y`, a pixel of the font to a
/// unit, in the colour set before. Under the modern HUD (`original` false), or without the game's
/// fonts, the dot font `dots` units tall, as it always was.
fn write(kind: InGameText, original: bool, text: &str, x: f32, y: f32, dots: f32) {
    with_font(kind, original, |font, tex| {
        let Some(id) = tex else { return draw_text(text, x, y, dots) };
        let [cw, ch] = [font.cell[0] as f32, font.height()];
        let total = (font.coverage.len() / font.cell[0].max(1)) as f32;
        unsafe {
            glEnable(GL_TEXTURE_2D);
            glBindTexture(GL_TEXTURE_2D, id);
            glEnable(GL_BLEND);
            glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            glBegin(GL_QUADS);
            for (cell, left, width, at) in font.layout(text) {
                if width == 0 {
                    continue;
                }
                let (u0, u1) = (left as f32 / cw, (left + width) as f32 / cw);
                // Half a pixel in, so that the glyphs above and below do not bleed in; the cell's
                // top row is at the top
                let (v0, v1) = ((cell as f32 * ch + 0.5) / total, ((cell as f32 + 1.0) * ch - 0.5) / total);
                let (x0, x1) = (x + at, x + at + width as f32);
                glTexCoord2f(u0, v1);
                glVertex3f(x0, y, 0.0);
                glTexCoord2f(u1, v1);
                glVertex3f(x1, y, 0.0);
                glTexCoord2f(u1, v0);
                glVertex3f(x1, y + ch, 0.0);
                glTexCoord2f(u0, v0);
                glVertex3f(x0, y + ch, 0.0);
            }
            glEnd();
            glDisable(GL_TEXTURE_2D);
            glDisable(GL_BLEND);
        }
    })
}

/// A hunt played together: the terrorists still up, at the top of the view, large in the middle once none are
pub fn draw_count(win_w: i32, win_h: i32, left: usize) {
    let (w, h) = (win_w.max(1) as f32, win_h.max(1) as f32);
    let text = if left == 0 { "HUNT WON".to_string() } else { format!("TERRORISTS LEFT {left}") };
    // Parts of the view's height, so it reads the same in any window
    let size = h / if left == 0 { 12.0 } else { 36.0 };
    let x = (w - text.len() as f32 * size * 0.8) / 2.0;
    // Below the message lines at the top
    let y = h * if left == 0 { 0.5 } else { 0.22 };
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, w, 0.0, h);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_TEXTURE_2D);
        glColor3f(1.0, 0.85, 0.3);
    }
    draw_text(&text, x, y, size);
    unsafe {
        glColor3f(1.0, 1.0, 1.0);
        glEnable(GL_DEPTH_TEST);
    }
}

/// The dot font's line, for when the game's fonts are not there
fn draw_text(text: &str, x: f32, y: f32, scale: f32) {
    for (i, ch) in text.chars().enumerate() {
        draw_glyph(ch, x + i as f32 * scale * 0.8, y, scale);
    }
}

/// A Latin-1 letter without its accent, as the dot font draws it (é is E): players' names may
/// have them. Anything else is as it was.
fn plain(ch: char) -> char {
    match ch {
        'À'..='Æ' | 'à'..='æ' => 'A',
        'Ç' | 'ç' => 'C',
        'È'..='Ë' | 'è'..='ë' => 'E',
        'Ì'..='Ï' | 'ì'..='ï' => 'I',
        'Ñ' | 'ñ' => 'N',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' => 'O',
        'Ù'..='Ü' | 'ù'..='ü' => 'U',
        'Ý' | 'ý' | 'ÿ' => 'Y',
        'ß' => 'S',
        c => c,
    }
}

// Returns a 5x7 bitmap for supported glyphs (top row first, bit 4 = leftmost)
fn glyph_bitmap(c: char) -> Option<[u8; 7]> {
    match c {
        // Digits 0-9
        '0' => Some([0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
        '1' => Some([0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        '2' => Some([0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F]),
        '3' => Some([0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E]),
        '4' => Some([0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
        '5' => Some([0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
        '6' => Some([0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
        '7' => Some([0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
        '8' => Some([0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
        '9' => Some([0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
        // Letters we commonly render
        'L' => Some([0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
        'E' => Some([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
        'V' => Some([0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
        'F' => Some([0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
        'P' => Some([0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
        'S' => Some([0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
        'R' => Some([0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
        'N' => Some([0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11]),
        'D' => Some([0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E]),
        'M' => Some([0x11, 0x1B, 0x15, 0x11, 0x11, 0x11, 0x11]),
        'A' => Some([0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'B' => Some([0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
        'C' => Some([0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
        'G' => Some([0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
        'H' => Some([0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        'I' => Some([0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        'J' => Some([0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C]),
        'K' => Some([0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
        'O' => Some([0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'Q' => Some([0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
        'T' => Some([0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        'U' => Some([0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        'W' => Some([0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11]),
        'X' => Some([0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
        'Y' => Some([0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04]),
        'Z' => Some([0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
        '%' => Some([0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03]),
        '/' => Some([0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10]),
        '-' => Some([0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00]),
        ':' => Some([0x00, 0x04, 0x00, 0x00, 0x04, 0x00, 0x00]),
        '.' => Some([0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00]),
        ' ' => Some([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]),
        ',' => Some([0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08]),
        ';' => Some([0x00, 0x04, 0x00, 0x00, 0x04, 0x04, 0x08]),
        '\'' => Some([0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00]),
        '!' => Some([0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04]),
        '?' => Some([0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04]),
        '(' => Some([0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02]),
        ')' => Some([0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08]),
        '+' => Some([0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00]),
        '=' => Some([0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00]),
        '_' => Some([0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F]),
        '<' => Some([0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02]),
        '>' => Some([0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08]),
        '[' => Some([0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E]),
        ']' => Some([0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E]),
        _ => None,
    }
}

/// Whether the font draws the character (an accent is drawn without it)
#[cfg(test)]
pub fn has_glyph(ch: char) -> bool {
    glyph_bitmap(plain(ch).to_ascii_uppercase()).is_some()
}

pub fn draw_glyph(ch: char, x: f32, y: f32, scale: f32) {
    let cu = plain(ch).to_ascii_uppercase();
    if let Some(rows) = glyph_bitmap(cu) {
        let px = scale / 7.0; // pixel size based on 7 rows
        let py = px;
        unsafe {
            glBegin(GL_QUADS);
            for (row_idx, row_bits) in rows.iter().enumerate() {
                for col in 0..5 {
                    if ((row_bits >> (4 - col)) & 1) != 0 {
                        let vx = x + (col as f32) * px;
                        let vy = y + ((6 - row_idx) as f32) * py;
                        glVertex3f(vx, vy, 0.0);
                        glVertex3f(vx + px, vy, 0.0);
                        glVertex3f(vx + px, vy + py, 0.0);
                        glVertex3f(vx, vy + py, 0.0);
                    }
                }
            }
            glEnd();
        }
    } else {
        // Fallback: outline box to visualize unsupported chars
        unsafe {
            glBegin(GL_LINES);
            glVertex3f(x, y, 0.0);                 glVertex3f(x + scale, y, 0.0);
            glVertex3f(x + scale, y, 0.0);         glVertex3f(x + scale, y + scale, 0.0);
            glVertex3f(x + scale, y + scale, 0.0); glVertex3f(x, y + scale, 0.0);
            glVertex3f(x, y + scale, 0.0);         glVertex3f(x, y, 0.0);
            glEnd();
        }
    }
}

// Texture utilities

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_draws_letters_digits_and_its_punctuation() {
        // The test card's last fallback draws these (card_font::caps_has)
        for ch in ('a'..='z').chain('A'..='Z').chain('0'..='9').chain(rogue_reborn::card_font::CAPS_PUNCTUATION.chars()) {
            assert!(has_glyph(ch), "no glyph for {ch:?}");
        }
        assert!(!has_glyph('*') && !has_glyph('"'));
    }

    #[test]
    fn the_observer_frame_is_where_the_owners_shot_has_it_at_its_own_size() {
        // The 3D view of the 1920x1080 shot: 0 to 955 down
        let (corners, caption) = observer_places([0, 0, 1920, 955]);
        assert_eq!(corners[0], [370.0, 175.0]);
        assert_eq!(corners[1], [370.0, 778.0 - OBSERVER_CORNER]);
        assert_eq!(corners[2], [1550.0 - OBSERVER_CORNER, 175.0]);
        assert_eq!(corners[3], [1550.0 - OBSERVER_CORNER, 778.0 - OBSERVER_CORNER]);
        assert_eq!(caption[0], 960.0);
        assert!((caption[1] - 790.0).abs() < TEXT, "{caption:?}");
        // The pictures keep their own size in a bigger view, and the places keep their fractions
        let (big, _) = observer_places([0, 0, 3840, 1910]);
        assert_eq!(big[0], [740.0, 350.0]);
        assert_eq!(big[2][0] - big[0][0], 1180.0 * 2.0 - OBSERVER_CORNER);
    }
}

#[cfg(test)]
mod blink_tests {
    use super::ReticleDraw;
    use rogue_reborn::reticle::{Blink, Layout};
    use std::cell::Cell;

    fn cross(blinks: bool) -> ReticleDraw {
        let red = |v: f32| [v / 255.0, 0.0, 0.0];
        ReticleDraw { layout: Layout { center: None, pieces: Vec::new(), arms: [[0.0; 4]; 4], rims: None }, marker_tex: None, center_tex: None, piece_tex: Vec::new(), marker_color: red(153.0), center_color: red(73.0), text: None, blinks }
    }

    #[test]
    fn a_blinking_crosshair_is_gone_or_twice_as_bright() {
        let blink = Cell::new(Blink::default());
        let red = |r: &ReticleDraw| [r.marker_color[0], r.center_color[0]].map(|v| (v * 255.0).round() as u8);
        let seen: Vec<Option<[u8; 2]>> = (0..14).map(|_| cross(true).blink(&blink, 0.0, 0.1).map(|r| red(&r))).collect();
        assert_eq!(seen[..4], [Some([153, 73]), None, Some([255, 146]), None]);
        assert_eq!(seen[12..], [Some([153, 73]); 2]);
    }

    #[test]
    fn one_that_does_not_blink_is_not_stepped() {
        let blink = Cell::new(Blink::default());
        for _ in 0..3 {
            assert_eq!(cross(false).blink(&blink, 0.0, 0.1).unwrap().marker_color[0], 153.0 / 255.0);
        }
        assert_eq!(blink.get(), Blink::default());
    }

    // The blink's colours go in before the blocked crosshair's, which stays as it is, and only a crosshair that is
    // drawn steps it
    #[test]
    fn the_frame_blinks_the_crosshair_it_draws() {
        let frame = include_str!("overlay.rs");
        let at = |what: &str| frame.find(what).unwrap_or_else(|| panic!("{what}"));
        let (made, blink, blocked) = (at("assets.reticle_draw("), at(".and_then(|r| r.blink(&pview.blink, rogue_reborn::reticle::left_seen(sim.spread_left(me), sim.spread_closing(me),"), at("r.marker_color = BLOCKED_RETICLE"));
        assert!(made < blink && blink < blocked);
    }
}
