//! Draws what the kit's gadgets put on the screen: night vision's green and grain, the scope and
//! the binoculars' round view, the heartbeat sensor's panel; and in the world, the charges put down and the objects a kit works on.

use std::sync::OnceLock;

use rogue_reborn::gadget::{self, GadgetView};
use rogue_reborn::reticle;
use rogue_reborn::sim::Sim;

use crate::opengl::*;

const GL_DST_COLOR: u32 = 0x0306;

/// The marker colour of the sniper's reticle, from `reticules.txt` ("sniper sight", 153 0 0), and
/// how long its marker is
fn sniper_style() -> ([f32; 3], f32) {
    static STYLE: OnceLock<([f32; 3], f32)> = OnceLock::new();
    *STYLE.get_or_init(|| {
        let found = reticle::read(std::path::Path::new("data/kit/reticules.txt")).ok()
            .and_then(|all| reticle::find(&all, "sniper sight").map(|r| (r.marker_color, r.marker_length, r.name.clone())));
        match found {
            Some((c, len, name)) if name == "sniper sight" => ([c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0], len),
            _ => ([0.6, 0.0, 0.0], 16.0),
        }
    })
}

fn quad(x: f32, y: f32, w: f32, h: f32) {
    unsafe {
        glBegin(GL_QUADS);
        glVertex3f(x, y, 0.0);
        glVertex3f(x + w, y, 0.0);
        glVertex3f(x + w, y + h, 0.0);
        glVertex3f(x, y + h, 0.0);
        glEnd();
    }
}

fn disc(cx: f32, cy: f32, r: f32) {
    unsafe {
        glBegin(GL_TRIANGLE_FAN);
        glVertex3f(cx, cy, 0.0);
        for i in 0..=24 {
            let a = i as f32 / 24.0 * std::f32::consts::TAU;
            glVertex3f(cx + a.cos() * r, cy + a.sin() * r, 0.0);
        }
        glEnd();
    }
}

fn ring(cx: f32, cy: f32, r: f32) {
    unsafe {
        glBegin(GL_LINE_LOOP);
        for i in 0..48 {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            glVertex3f(cx + a.cos() * r, cy + a.sin() * r, 0.0);
        }
        glEnd();
    }
}

/// Black everywhere outside the circle of radius `r` about (`cx`, `cy`)
fn black_outside(cx: f32, cy: f32, r: f32, far: f32) {
    unsafe {
        glColor4f(0.0, 0.0, 0.0, 1.0);
        glBegin(GL_TRIANGLE_STRIP);
        for i in 0..=64 {
            let a = i as f32 / 64.0 * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            glVertex3f(cx + c * r, cy + s * r, 0.0);
            glVertex3f(cx + c * far, cy + s * far, 0.0);
        }
        glEnd();
    }
}

fn start_2d(w: i32, h: i32) {
    unsafe {
        glMatrixMode(GL_PROJECTION);
        glLoadIdentity();
        ortho_2d(0.0, w.max(1) as f32, h.max(1) as f32, 0.0);
        glMatrixMode(GL_MODELVIEW);
        glLoadIdentity();
        glDisable(GL_DEPTH_TEST);
        glDisable(GL_CULL_FACE);
        glDisable(GL_TEXTURE_2D);
        glEnable(GL_BLEND);
    }
}

fn end_2d() {
    unsafe {
        glDisable(GL_BLEND);
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glEnable(GL_DEPTH_TEST);
    }
}

/// Night vision: the 3D view is multiplied by the colour filter, which leaves its green channel
/// (the level is drawn fullbright and unfogged before this, in the world pass). Nothing else: the
/// original's picture has no grain, no corners and no lift.
fn night(w: f32, h: f32) {
    let t = gadget::night_tint();
    unsafe {
        glBlendFunc(GL_DST_COLOR, GL_ZERO);
        glColor4f(t[0], t[1], t[2], 1.0);
        quad(0.0, 0.0, w, h);
    }
}

/// The scope's or the binoculars' round view, with the reticle
fn scope(w: f32, h: f32, magnification: f32, binoculars: bool) {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let r = h * if binoculars { 0.5 } else { 0.46 };
    let (color, marker) = sniper_style();
    unsafe {
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        black_outside(cx, cy, r, w.max(h) * 2.0);
        // The reticle: a thin cross to the edge with a gap about the middle, the marker's colour
        glColor4f(color[0].max(0.35), color[1], color[2], 0.9);
        let scale = h / 600.0;
        let gap = 24.0 * scale;
        for (dx, dy) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let (x0, y0, x1, y1) = (cx + dx * gap, cy + dy * gap, cx + dx * r, cy + dy * r);
            glBegin(GL_QUADS);
            let t = 0.6 * scale.max(1.0);
            glVertex3f(x0 - dy.abs() * t, y0 - dx.abs() * t, 0.0);
            glVertex3f(x1 - dy.abs() * t, y1 - dx.abs() * t, 0.0);
            glVertex3f(x1 + dy.abs() * t, y1 + dx.abs() * t, 0.0);
            glVertex3f(x0 + dy.abs() * t, y0 + dx.abs() * t, 0.0);
            glEnd();
        }
        // The marker ticks across the arms, and the centre ring
        for k in 1..=4 {
            let d = gap + k as f32 * marker * scale * 2.0;
            quad(cx + d, cy - 3.0 * scale, 1.0, 6.0 * scale);
            quad(cx - d, cy - 3.0 * scale, 1.0, 6.0 * scale);
            quad(cx - 3.0 * scale, cy + d, 6.0 * scale, 1.0);
            quad(cx - 3.0 * scale, cy - d, 6.0 * scale, 1.0);
        }
        glLineWidth(1.0);
        ring(cx, cy, gap);
        let _ = magnification;
    }
}

/// The heartbeat sensor's panel: a round screen, the player at its middle and facing up, a red
/// blip for each terrorist and a green one for each hostage in range
fn sensor(w: f32, h: f32, blips: &[gadget::Blip], time: f32) {
    let scale = h / 600.0;
    let (r, cx, cy) = (68.0 * scale, w - 92.0 * scale, h * 0.68);
    unsafe {
        glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
        glColor4f(0.0, 0.08, 0.02, 0.6);
        disc(cx, cy, r);
        glLineWidth(1.5);
        glColor4f(0.2, 0.9, 0.3, 0.9);
        ring(cx, cy, r);
        glColor4f(0.2, 0.9, 0.3, 0.4);
        ring(cx, cy, r * 0.5);
        glBegin(GL_LINES);
        glVertex3f(cx - r, cy, 0.0);
        glVertex3f(cx + r, cy, 0.0);
        glVertex3f(cx, cy - r, 0.0);
        glVertex3f(cx, cy + r, 0.0);
        glEnd();
        // The player, a small white wedge
        glColor4f(1.0, 1.0, 1.0, 1.0);
        glBegin(GL_TRIANGLES);
        glVertex3f(cx, cy - 5.0 * scale, 0.0);
        glVertex3f(cx - 3.5 * scale, cy + 4.0 * scale, 0.0);
        glVertex3f(cx + 3.5 * scale, cy + 4.0 * scale, 0.0);
        glEnd();
        // A heartbeat swells and shrinks with the pulse
        let beat = 1.0 + 0.35 * (time * 7.0).sin().max(0.0);
        for b in blips {
            let k = r / gadget::SENSOR_RANGE;
            let (x, y) = (cx + b.right * k, cy - b.ahead * k);
            let c = if b.hostile { [1.0, 0.15, 0.1] } else { [0.4, 1.0, 0.5] };
            glColor4f(c[0], c[1], c[2], 0.35);
            disc(x, y, 7.0 * scale * beat);
            glColor4f(c[0], c[1], c[2], 1.0);
            disc(x, y, 3.5 * scale);
        }
    }
}

/// Draws the gadgets' screen effects over the frame, under the HUD's text. `time` is the game's clock.
pub fn draw_screen(w: i32, h: i32, view: &GadgetView, time: f32) {
    let (fw, fh) = (w as f32, h as f32);
    if !view.night && view.magnification <= 1.0 && view.sensor.is_none() {
        return;
    }
    start_2d(w, h);
    if view.night {
        night(fw, fh);
    }
    if view.magnification > 1.0 {
        scope(fw, fh, view.magnification, view.binoculars);
    }
    if let Some(blips) = &view.sensor {
        sensor(fw, fh, blips, time);
    }
    end_2d();
}

fn cube(c: [f32; 3], half: f32) {
    unsafe {
        glBegin(GL_QUADS);
        for (axis, sign) in [(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0), (2, 1.0), (2, -1.0)] {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            for (u, v) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let mut p = c;
                p[axis] += sign * half;
                p[a] += u * half;
                p[b] += v * half;
                glVertex3f(p[0], p[1], p[2]);
            }
        }
        glEnd();
    }
}

/// In the world (map space, with the world's matrices set): the charges and mines put down, and,
/// while a kit is in hand, a marker on each object it can work on
pub fn draw_world(sim: &Sim, me: usize) {
    let g = &sim.gadgets;
    let kit = g.loadout_of(me).and_then(|l| l.kind());
    let show_objects = matches!(kit, Some(rogue_reborn::equipment::ItemKind::DemolitionsKit | rogue_reborn::equipment::ItemKind::ElectronicsKit));
    if g.placed.is_empty() && !show_objects {
        return;
    }
    unsafe {
        glDisable(GL_TEXTURE_2D);
        for c in &g.placed {
            glColor3f(0.85, 0.1, 0.05);
            cube(c.pos, 4.0);
            glColor3f(1.0, 0.9, 0.2);
            cube([c.pos[0], c.pos[1] + 5.0, c.pos[2]], 1.2);
        }
        if show_objects {
            for o in &g.objects {
                let ours = o.needs() == kit;
                match (o.done, ours) {
                    (true, _) => glColor3f(0.2, 0.9, 0.3),
                    (false, true) => glColor3f(1.0, 0.6, 0.1),
                    (false, false) => glColor3f(0.45, 0.45, 0.45),
                }
                cube(o.pos, 6.0);
            }
        }
        glColor3f(1.0, 1.0, 1.0);
    }
}
