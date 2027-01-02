//! The PLAN page drawn: the map with its floor, zones, signs and routes, the floors' list, the
//! teams' board, the side column, the foot and what lies over the page. Reads `PlanPage`; changes
//! nothing. The mission's signs and icons are drawn from its level's marker models and pictures.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use eframe::egui_glow;

use super::draw::{Cx, Ink};
use super::facefit;
use super::focus::Action as Act;
use super::ops_gear::OpsGear;
use super::ops_layout::R;
use super::plan_3d::EYE;
use super::plan_3d::Built;
use super::plan_gl::{Colours, Shot};
use super::plan_mesh::CUT;
use super::plan_lanes::{self, Mark};
use super::plan_state::{held_of, spot_throw_of};
use super::plan_layout::Layout;
use super::plan_page::*;
use super::plan_view::{self, View};
use super::prompts::{self, Glyphs};
use super::tokens::{ACCENT, BG, BODY, DIM, EMPTY_EDGE, FOCUS, LINE, MENU_EDGE, ON_ACCENT, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use crate::plan::orders::{PlanPoint, Trigger};
use crate::plan::steps::{RoeMode, RoeSpeed};
use crate::plan::write::Action;
use crate::shell::plan_map::{self, MarkModel, PlanMap, ReconMarker};

/// The design's colours of the map's walls, doorways, windows and lower floor
const WALL: Color32 = Color32::from_rgb(128, 134, 140);
const DOORWAY: Color32 = Color32::from_rgb(226, 229, 233);
const WINDOW: Color32 = Color32::from_rgb(120, 176, 196);
const LOWER: Color32 = Color32::from_rgb(40, 58, 74);
/// Asked before the first edit of a plan that would take the draft's place
const REPLACE_DRAFT: &str = "Replace your unsaved plan?";
/// Text in the game's font: small and large
const SMALL: u32 = 12;
const BIG: u32 = 16;
/// The disc of a point on the map, at u = 1
const DISC: f32 = 11.0;
/// How large the game's marks are drawn on the map and in a list, pixels across at u = 1
const MARK: f32 = 24.0;
const LIST_MARK: f32 = 18.0;

/// Pictures the page reads itself
#[derive(Default)]
pub struct Art {
    icons: HashMap<String, Option<egui::TextureHandle>>,
}

/// Which of the game's colours a team's route has: flat as the game map draws it, tilted or looked
/// from in its brighter one
fn route_key(team: usize, tilted: bool) -> &'static str {
    if tilted { WAY[team.min(3)] } else { plan_map::PATH[team.min(3)] }
}

/// The game's colours of the teams' waypoints, by team
const WAY: [&str; 4] = ["RSC_PMAP_BLUE_WAYPOINT", "RSC_PMAP_RED_WAYPOINT", "RSC_PMAP_GREEN_WAYPOINT", "RSC_PMAP_GOLD_WAYPOINT"];
/// How much wider than a route its dark outline is, at u = 1
const HALO: f32 = 5.0;

/// The team's colour, from the game's table
fn team_colour(og: &OpsGear, team: usize) -> Color32 {
    colour(og, plan_map::PATH[team.min(3)])
}

fn colour(og: &OpsGear, key: &str) -> Color32 {
    let c = og.tables.colour(Some(key));
    Color32::from_rgb(c[0], c[1], c[2])
}

/// `c` 35% towards white, for the routes of the teams not chosen
fn pale(c: Color32) -> Color32 {
    pale_by(c, 0.35)
}

struct Draw<'a> {
    ink: &'a Ink<'a>,
    cx: &'a Cx,
    u: f32,
}

impl Draw<'_> {
    fn at(&self, p: [f32; 2]) -> Pos2 {
        Pos2::new(p[0] + self.cx.origin.x, p[1] + self.cx.origin.y)
    }

    fn text(&self, size: u32, at: Pos2, align: Align, words: &str, colour: Color32) {
        self.ink.say(size, at, align, words, colour);
    }

    fn line_in(&self, size: u32, r: Rect, align: Align, words: &str, colour: Color32) {
        self.ink.say_in(size, r, align, 6.0 * self.u, words, colour);
    }

    fn body(&self, at: Pos2, width: f32, size: f32, words: &str, colour: Color32) -> f32 {
        let galley = self.ink.body_galley(size, words, colour, width);
        let h = galley.size().y;
        self.cx.p.galley(at, galley, colour);
        h
    }

    /// A game mark seen from above, `size` pixels across, its own colours or one `paint`
    fn mark(&self, p: &egui::Painter, model: &MarkModel, centre: Pos2, size: f32, paint: Option<Color32>) {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for v in model.iter().flat_map(|t| t.0) {
            lo = [lo[0].min(v[0]), lo[1].min(v[2])];
            hi = [hi[0].max(v[0]), hi[1].max(v[2])];
        }
        let span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        if !span.is_finite() || span <= 0.0 {
            return;
        }
        let k = size / span;
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        for (tri, c) in model {
            let c = paint.unwrap_or(Color32::from_rgb(c[0], c[1], c[2]));
            let pts = tri.map(|v| Pos2::new(centre.x + (v[0] - mid[0]) * k, centre.y - (v[2] - mid[1]) * k));
            if has_width(pts) {
                p.add(Shape::convex_polygon(pts.to_vec(), c, Stroke::NONE));
            }
        }
    }
}

/// Whether a triangle is more than a line on the screen: the side of a sign seen from straight above is none, and its
/// smoothed edge would be drawn as a spike across the map
fn has_width(t: [Pos2; 3]) -> bool {
    let (a, b) = (t[1] - t[0], t[2] - t[0]);
    let longest = a.length().max(b.length()).max((t[2] - t[1]).length());
    // Twice the area over the longest side is how wide it is
    (a.x * b.y - a.y * b.x).abs() > 0.5 * longest
}

/// The page under the header
#[allow(clippy::too_many_arguments)]
pub fn page(ui: &egui::Ui, ink: &Ink, g: &mut Glyphs, set: prompts::Set, p: &PlanPage, og: &mut OpsGear, art: &mut Art, l: &Layout) {
    let cx = ink.cx;
    let d = Draw { ink, cx, u: l.u };
    let map_rect = cx.rect(&l.map);
    d.cx.p.rect_filled(map_rect, 0.0, colour(og, "RSC_PMAP_BACKGROUND"));
    if let Some((map, view)) = p.map().zip(p.view) {
        match p.solid.built().filter(|_| view.pitch > 0.0) {
            Some(built) => solid_art(&d, p, og, map, built, view),
            None => map_art(&d, p, og, art, map, view),
        }
    }
    floors(&d, p, og, l);
    let views = p.view_boxes(l);
    // The sign of the button that switches flat and 3D, left of the three
    let act = if set == prompts::Set::Keys { Act::Watch } else { Act::Auto };
    let label = super::input::binding(act).label;
    let first = cx.rect(&views[0].0);
    let wide = prompts::width(ink, g, set, act, label);
    if wide > 0.0 {
        let at = Pos2::new(first.left() - wide - 6.0 * d.u, first.center().y - prompts::KEYCAP_H * d.u / 2.0);
        prompts::draw(ink, g, set, at, act, label, false);
    }
    for c in p.controls(l).iter().filter(|c| views.iter().any(|b| b.1 == c.cmd)) {
        control(&d, p, c, false);
    }
    if let Some(words) = p.status() {
        let width = map_rect.width() - 32.0 * d.u;
        let galley = d.ink.body_galley(15.0, &words, TEXT, width);
        let at = Pos2::new(map_rect.left() + 12.0 * d.u, map_rect.bottom() - galley.size().y - 12.0 * d.u);
        d.cx.p.rect_filled(Rect::from_min_size(at, galley.size()).expand(6.0 * d.u), RADIUS * d.u, Color32::from_black_alpha(220));
        d.cx.p.galley(at, galley, TEXT);
    }
    d.cx.p.rect_stroke(map_rect, 0.0, Stroke::new(d.u.max(1.0), colour(og, plan_map::PATH[0])), StrokeKind::Inside);
    board(&d, p, og, l);
    side(&d, p, og, l);
    foot(&d, g, set, p, l);
    // Off the map the pad's cursor goes over the side column and the board
    if p.mouse.is_none() && p.focus.is_none() && !p.modal() && p.off_map(l) {
        cursor_cross(&d, &d.cx.p, p.cursor);
    }
    overlays(&d, ui, p, l);
}

/// The marker model of a sign of a RECON group
fn marker<'a>(map: &'a PlanMap, group: usize, m: &ReconMarker) -> &'a MarkModel {
    let known = usize::from(m.location_known) | usize::from(m.primary) << 1;
    match group {
        0 => &map.marks.recon_hos[known],
        1 => &map.marks.recon_ter[known],
        _ if m.vehicle => &map.marks.vehicle[usize::from(m.primary)],
        _ => &map.marks.recon_lm[usize::from(m.primary)],
    }
}

/// Everything inside the map's box
fn map_art(d: &Draw, p: &PlanPage, og: &mut OpsGear, art: &mut Art, map: &PlanMap, v: View) {
    let clip = d.cx.p.with_clip_rect(d.cx.rect(&v.rect));
    let u = d.u;
    let line = |a: [f32; 2], b: [f32; 2], width: f32, c: Color32| {
        clip.line_segment([d.at(v.to_screen(a)), d.at(v.to_screen(b))], Stroke::new(width, c));
    };
    let screen = |x: f32, z: f32| d.at(v.to_screen([x, z]));
    let Some(level) = map.scene.levels.get(p.ed.floor) else { return };
    let rooms: Vec<_> = level.rooms.iter().map(|&r| &map.scene.rooms[r]).collect();
    // Lower floors, faint
    for m in map.scene.levels[..p.ed.floor].iter().filter(|m| m.key < level.key) {
        for f in rooms.iter().flat_map(|r| &r.floors).filter(|f| f.level == m.key) {
            for s in &f.walls {
                line(s[0], s[1], u.max(1.0), LOWER);
            }
        }
    }
    let floor_colour = colour(og, "RSC_PMAP_NAV_FLOOR");
    let mut mesh = egui::Mesh::default();
    for tri in rooms.iter().flat_map(|r| &r.floors).filter(|f| f.level == level.key).flat_map(|f| &f.tris) {
        let n = mesh.vertices.len() as u32;
        for c in tri {
            mesh.colored_vertex(screen(c[0], c[2]), floor_colour);
        }
        mesh.add_triangle(n, n + 1, n + 2);
    }
    clip.add(Shape::mesh(mesh));
    // Zones, their words under the box
    let zones = map.scene.insertions.iter().map(|z| (z, "RSC_PMAP_INSERTION_AREA", "INSERTION")).chain(map.scene.extraction.iter().map(|z| (z, "RSC_PMAP_EXTRACTION_AREA", "EXTRACTION")));
    for (z, key, _) in zones.filter(|z| z.0.level == Some(p.ed.floor)) {
        let corners = [screen(z.min[0], z.min[1]), screen(z.max[0], z.min[1]), screen(z.max[0], z.max[1]), screen(z.min[0], z.max[1])];
        clip.add(Shape::convex_polygon(corners.to_vec(), colour(og, key).gamma_multiply(0.45), Stroke::new(u.max(1.0), colour(og, key))));
    }
    for f in rooms.iter().flat_map(|r| &r.floors).filter(|f| f.level == level.key) {
        for s in &f.walls {
            line(s[0], s[1], (1.5 * u).max(1.0), WALL);
        }
        for s in &f.windows {
            line(s[0], s[1], (2.0 * u).max(1.0), WINDOW);
        }
        for (s, locked) in &f.doors {
            line(s[0], s[1], (2.0 * u).max(1.0), if *locked { colour(og, "RSC_PMAP_LOCKED_DOOR_COLOR") } else { DOORWAY });
        }
    }
    // Stairs and ladders, the level's own arrows
    for f in rooms.iter().flat_map(|r| &r.floors).filter(|f| f.level == level.key) {
        for icon in &f.icons {
            let model = &map.marks.icons[plan_map::icon_kind(&icon.name)];
            let tex = art.icons.entry(model.texture.clone()).or_insert_with(|| {
                let path = og.dp.find(&format!("texture/{}.rsb", model.texture))?;
                let rsb = crate::rsb::read(&path).ok()?;
                let px = rsb.to_rgba8_keyed_solid(og.tables.transparent());
                (px.len() == rsb.size() * 4).then(|| d.cx.ctx.load_texture(format!("plan:{}", model.texture), egui::ColorImage::from_rgba_unmultiplied([rsb.width as usize, rsb.height as usize], &px), egui::TextureOptions::LINEAR))
            });
            let mut mesh = egui::Mesh::with_texture(tex.as_ref().map_or_else(Default::default, |t| t.id()));
            for (tri, uv) in plan_map::icon_mark(model, icon) {
                if tex.is_none() {
                    continue;
                }
                let n = mesh.vertices.len() as u32;
                for (c, t) in tri.iter().zip(uv) {
                    mesh.vertices.push(egui::epaint::Vertex { pos: screen(c[0], c[2]), uv: Pos2::new(t[0], t[1]), color: Color32::WHITE });
                }
                mesh.add_triangle(n, n + 1, n + 2);
            }
            clip.add(Shape::mesh(mesh));
        }
    }
    // The signs the game's planning map shows
    for (group, list) in map.recon_groups.iter().enumerate() {
        for (i, m) in list.iter().enumerate() {
            let shown_group = if group == 2 && m.vehicle { 3 } else { group };
            if !p.shown_group[shown_group] {
                continue;
            }
            let model = marker(map, group, m);
            if m.vehicle {
                let c = colour(og, plan_map::VEHICLE_LINK_COLOURS[usize::from(m.primary)]);
                for pair in m.points.windows(2) {
                    line([pair[0][0], pair[0][2]], [pair[1][0], pair[1][2]], u.max(1.0), c);
                }
            }
            for &at in &m.points {
                if p.floor_of(at) == Some(p.ed.floor) {
                    d.mark(&clip, model, screen(at[0], at[2]), MARK * u, None);
                }
            }
            let chosen = p.sign.is_some_and(|(g, n)| g == shown_group && p.signs(g).get(n).is_some_and(|s| std::ptr::eq(*s, &map.recon_groups[group][i])));
            if let Some(&at) = m.points.first().filter(|_| chosen) {
                clip.circle_stroke(screen(at[0], at[2]), MARK * u, Stroke::new((2.0 * u).max(1.5), FOCUS));
            }
        }
    }
    routes(d, p, og, map, v, &clip);
    // The stroke being drawn
    if let Some(stroke) = &p.stroke {
        for pair in stroke.windows(2) {
            line([pair[0][0], pair[0][2]], [pair[1][0], pair[1][2]], (2.0 * u).max(1.5), TEXT);
        }
    }
    // The pad's cursor
    if p.mouse.is_none() && p.focus.is_none() && v.rect.contains_point(p.cursor) {
        cursor_cross(d, &clip, p.cursor);
    }
}

/// How long a stretch of a leg is that is seen or hidden as one, units
const STRETCH: f32 = 50.0;

/// A leg on the 3D view: on its floors, a stretch behind a wall or door thin, dashed and paler,
/// never left out; where it goes to another floor, the tag saying which
#[allow(clippy::too_many_arguments)]
fn solid_leg(d: &Draw, p: &PlanPage, map: &PlanMap, v: View, clip: &egui::Painter, from: &PlanPoint, to: &PlanPoint, width: f32, c: Color32) {
    let (a, b) = (p.foot(from.at), p.foot(to.at));
    let floors = (map.level_of(from.at), map.level_of(to.at));
    let shown = Some(p.ed.floor);
    let looking = v.look.is_some();
    if !looking && floors.0 != shown && floors.1 != shown {
        return;
    }
    let long = (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f32>().sqrt();
    let n = (long / STRETCH).ceil().max(1.0) as usize;
    // Just over the floor, where the line is looked for
    let along = |k: f32| [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k + 5.0, a[2] + (b[2] - a[2]) * k];
    let seen: Vec<bool> = (0..n).map(|i| p.seen(&v, along((i as f32 + 0.5) / n as f32))).collect();
    let mut start = 0;
    for i in 1..=n {
        if i < n && seen[i] == seen[start] {
            continue;
        }
        if let Some((x, y)) = v.line_of(along(start as f32 / n as f32), along(i as f32 / n as f32)) {
            let (x, y) = (d.at(x), d.at(y));
            if seen[start] {
                clip.extend(leg_shapes(x, y, from.mode, width, c, HALO * d.u));
            } else if !looking {
                let paler = pale_by(c, 0.45);
                clip.extend(Shape::dashed_line(&[x, y], Stroke::new(width * 0.5, paler), 3.0 * width, 2.0 * width));
            }
        }
        start = i;
    }
    if let Some((x, y)) = v.line_of(a, b).filter(|_| !looking || seen.iter().all(|s| *s)) {
        arrows(clip, d.at(x), d.at(y), from.speed, 9.0 * d.u.max(0.75));
    }
    let away = if floors.0 == shown { floors.1.filter(|f| Some(*f) != shown).map(|f| (f, b)) } else { floors.0.map(|f| (f, a)) };
    if let Some((floor, end)) = away.filter(|_| !looking) {
        let at = d.at(v.screen_of(end));
        let galley = d.ink.body_galley(13.0, &format!("to floor {}", p.floor_number(floor)), TEXT, f32::INFINITY);
        let tag = Rect::from_center_size(at, galley.size() + Vec2::new(10.0, 6.0) * d.u);
        clip.rect_filled(tag, 2.0 * d.u, BG);
        clip.galley(tag.center() - galley.size() / 2.0, galley, TEXT);
    }
}

/// The colour of the level as the 3D view draws it, from the map's own and the launcher's
fn solid_colours(og: &OpsGear) -> Colours {
    let floor = colour(og, "RSC_PMAP_NAV_FLOOR");
    let back = colour(og, "RSC_PMAP_BACKGROUND");
    let towards = |a: Color32, b: [u8; 3], k: f32| [a.r(), a.g(), a.b()].into_iter().zip(b).map(|(x, y)| (f32::from(x) + (f32::from(y) - f32::from(x)) * k).round() as u8).collect::<Vec<_>>();
    let of = |c: Color32| [c.r(), c.g(), c.b()];
    let three = |v: Vec<u8>| [v[0], v[1], v[2]];
    Colours {
        floor: three(towards(floor, [60, 120, 140], 0.16)),
        ground: three(towards(floor, of(back), 0.35)),
        body: of(BODY), text: of(TEXT), empty_edge: of(EMPTY_EDGE), menu_edge: of(MENU_EDGE), selected: of(SELECTED), raised: of(RAISED), edge: of(BG),
    }
}

/// The 3D view in the map's box: the level cut over the shown floor, and on it the zones, signs,
/// routes and points
fn solid_art(d: &Draw, p: &PlanPage, og: &mut OpsGear, map: &PlanMap, built: &Arc<Built>, v: View) {
    let Some(lens) = v.lens() else { return };
    let clip = d.cx.p.with_clip_rect(d.cx.rect(&v.rect));
    let u = d.u;
    let shot = Shot {
        eye: lens.eye, right: lens.right, up: lens.up, forward: lens.forward, half: lens.half,
        floor: p.ed.floor, height: v.ground, cut: v.ground + CUT, rise: p.solid.t, look: v.look.is_some(),
        house: built.house, colours: solid_colours(og),
    };
    let (gl, built) = (p.solid.gl.clone(), built.clone());
    let paint = egui_glow::CallbackFn::new(move |info, painter| {
        let at = info.viewport_in_pixels();
        gl.paint(painter.gl(), &built.model, &built.floors, shot, [at.left_px, at.from_bottom_px, at.width_px, at.height_px], painter.intermediate_fbo());
    });
    clip.add(Shape::Callback(egui::PaintCallback { rect: d.cx.rect(&v.rect), callback: std::sync::Arc::new(paint) }));
    let level = p.heights().get(p.ed.floor).copied().unwrap_or(v.ground);
    // Zones on the floor
    let zones = map.scene.insertions.iter().map(|z| (z, "RSC_PMAP_INSERTION_AREA")).chain(map.scene.extraction.iter().map(|z| (z, "RSC_PMAP_EXTRACTION_AREA")));
    for (z, key) in zones.filter(|z| z.0.level == Some(p.ed.floor) && v.look.is_none()) {
        let corners = [(z.min[0], z.min[1]), (z.max[0], z.min[1]), (z.max[0], z.max[1]), (z.min[0], z.max[1])].map(|(x, z)| [x, level + 2.0, z]);
        for i in 0..4 {
            if let Some((a, b)) = v.line_of(corners[i], corners[(i + 1) % 4]) {
                clip.line_segment([d.at(a), d.at(b)], Stroke::new((2.0 * u).max(1.5), colour(og, key)));
            }
        }
    }
    // The signs the game's planning map shows, each on a stem
    for (group, list) in map.recon_groups.iter().enumerate() {
        for (i, m) in list.iter().enumerate() {
            let shown_group = if group == 2 && m.vehicle { 3 } else { group };
            if !p.shown_group[shown_group] {
                continue;
            }
            let model = marker(map, group, m);
            let chosen = p.sign.is_some_and(|(g, n)| g == shown_group && p.signs(g).get(n).is_some_and(|s| std::ptr::eq(*s, &map.recon_groups[group][i])));
            let there = |at: [f32; 3]| if v.look.is_some() { p.seen(&v, at) } else { p.floor_of(at) == Some(p.ed.floor) };
            for &at in m.points.iter().filter(|&&at| there(at)) {
                let foot = p.foot(at);
                let top = [at[0], at[1].max(foot[1] + SIGN_STEM), at[2]];
                let spot = d.at(v.screen_of(top));
                clip.line_segment([d.at(v.screen_of(foot)), spot], Stroke::new(u.max(1.0), TEXT));
                d.mark(&clip, model, spot, MARK * u, None);
                if chosen {
                    clip.circle_stroke(spot, MARK * u, Stroke::new((2.0 * u).max(1.5), FOCUS));
                }
            }
        }
    }
    routes(d, p, og, map, v, &clip);
    match v.look {
        Some(_) => look_cross(d, p, v, &clip),
        None => cursor_ring(d, p, v, &clip),
    }
}

/// LOOK's cross in the middle of the view, and beside it the order being aimed and how far
fn look_cross(d: &Draw, p: &PlanPage, v: View, clip: &egui::Painter) {
    let u = d.u.max(0.75);
    let c = d.at([v.rect.x + v.rect.w / 2.0, v.rect.y + v.rect.h / 2.0]);
    let (words, can) = p.look_words().map_or((None, true), |(w, can)| (Some(w), can));
    let ink = if can { TEXT } else { TOO_FAR };
    for (width, colour) in [(4.0, BG), (2.0, ink)] {
        let stroke = Stroke::new(width * u, colour);
        clip.circle_stroke(c, 12.0 * u, stroke);
        for k in [Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, -1.0)] {
            clip.line_segment([c + k * 6.0 * u, c + k * 20.0 * u], stroke);
        }
    }
    if let Some(words) = words {
        let galley = d.ink.body_galley(15.0, &words, ink, f32::INFINITY);
        let size = galley.size() + Vec2::new(16.0 * u, 8.0 * u);
        let tag = Rect::from_min_size(c + Vec2::new(34.0 * u, -size.y / 2.0), size);
        clip.rect_filled(tag, 3.0 * u, BG);
        clip.galley(tag.center() - galley.size() / 2.0, galley, ink);
    }
}

/// The pad's cursor: a cross open in the middle
fn cursor_cross(d: &Draw, painter: &egui::Painter, at: [f32; 2]) {
    let (c, u) = (d.at(at), d.u);
    for (a, b) in [([-14.0, 0.0], [-4.0, 0.0]), ([4.0, 0.0], [14.0, 0.0]), ([0.0, -14.0], [0.0, -4.0]), ([0.0, 4.0], [0.0, 14.0])] {
        painter.line_segment([c + Vec2::new(a[0], a[1]) * u, c + Vec2::new(b[0], b[1]) * u], Stroke::new((2.0 * u).max(1.5), TEXT));
    }
}

/// The ring on the floor where a point would go, seen through walls; a small cross off the floor
fn cursor_ring(d: &Draw, p: &PlanPage, v: View, clip: &egui::Painter) {
    if p.focus.is_some() || p.modal() {
        return;
    }
    let at = p.aimed();
    let u = d.u.max(0.75);
    let stroke = Stroke::new((2.0 * u).max(1.5), TEXT);
    match p.spot_under(at) {
        Some(spot) => {
            // As wide as a point's disc at the zoom of the spot looked at
            let r = DISC * u / v.ppu;
            let ring: Vec<Pos2> = (0..24).map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 24.0).sin_cos();
                d.at(v.screen_of([spot[0] + r * c, spot[1] + 2.0, spot[2] + r * s]))
            }).collect();
            clip.add(Shape::closed_line(ring, stroke));
        }
        None => {
            let c = d.at(at);
            for k in [Vec2::new(5.0, 5.0), Vec2::new(5.0, -5.0)] {
                clip.line_segment([c - k * u, c + k * u], stroke);
            }
        }
    }
}

/// An aim out of a throw's reach
const TOO_FAR: Color32 = Color32::from_rgb(255, 96, 80);

/// The least a sign stands over its floor on the 3D view
const SIGN_STEM: f32 = 70.0;

/// `c` this far towards white
fn pale_by(c: Color32, k: f32) -> Color32 {
    let up = |v: u8| v + ((255 - v) as f32 * k) as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

/// A leg in the form of its mode (one line, long dashes, dots, two lines)
fn leg_line(clip: &egui::Painter, a: Pos2, b: Pos2, mode: RoeMode, width: f32, c: Color32) {
    clip.extend(leg_shapes(a, b, mode, width, c, 0.0));
}

/// A leg's lines, `halo` wider in all of dark under them where it is not 0
fn leg_shapes(a: Pos2, b: Pos2, mode: RoeMode, width: f32, c: Color32, halo: f32) -> Vec<Shape> {
    let mut shapes = if halo > 0.0 { leg_strokes(a, b, mode, width, Color32::BLACK, halo) } else { Vec::new() };
    shapes.extend(leg_strokes(a, b, mode, width, c, 0.0));
    shapes
}

/// The lines of `leg_shapes` in one colour, `wider` than the leg's own with its dashes
fn leg_strokes(a: Pos2, b: Pos2, mode: RoeMode, width: f32, c: Color32, wider: f32) -> Vec<Shape> {
    let stroke = Stroke::new(width + wider, c);
    match mode {
        RoeMode::Engage => vec![Shape::line_segment([a, b], stroke)],
        RoeMode::SilentEngage => Shape::dashed_line(&[a, b], stroke, 5.0 * width, 2.5 * width),
        RoeMode::Recon => Shape::dashed_line(&[a, b], stroke, width, 2.0 * width),
        RoeMode::Escort => {
            let off = (b - a).normalized().rot90() * width * 1.2;
            [off, -off].into_iter().map(|o| Shape::line_segment([a + o, b + o], Stroke::new(width * 0.7 + wider, c))).collect()
        }
    }
}

/// The speed's arrow heads in the middle of a leg: one cautious, two normal, three blitz
fn arrows(clip: &egui::Painter, a: Pos2, b: Pos2, speed: RoeSpeed, size: f32) {
    let way = (b - a).normalized();
    let heads = match speed {
        RoeSpeed::Cautious => 1,
        RoeSpeed::Normal => 2,
        RoeSpeed::Blitz => 3,
    };
    if (b - a).length() < size * (heads + 3) as f32 {
        return;
    }
    let mid = a + (b - a) * 0.5;
    for i in 0..heads {
        let tip = mid + way * size * (i as f32 - (heads - 1) as f32 / 2.0);
        let side = way.rot90() * size * 0.55;
        clip.add(Shape::convex_polygon(vec![tip + way * size * 0.5, tip - way * size * 0.5 + side, tip - way * size * 0.5 - side], TEXT, Stroke::new(1.0, BG)));
    }
}

fn routes(d: &Draw, p: &PlanPage, og: &mut OpsGear, map: &PlanMap, v: View, clip: &egui::Painter) {
    let u = d.u;
    let tilted = v.pitch > 0.0;
    // On the flat map a place of the plan; on the 3D view where it is in the level
    let screen = |at: [f32; 3]| d.at(if tilted { v.screen_of(at) } else { v.to_screen([at[0], at[2]]) });
    // Routes lie on the floor
    let ground = |at: [f32; 3]| if tilted { screen(p.foot(at)) } else { screen(at) };
    // The others first, thin and pale; on the 3D view only when all teams' routes are asked for
    for t in (0..4).filter(|&t| t != p.ed.team && p.shown_team[t] && (!tilted || p.solid.all_routes)) {
        let pts: Vec<Pos2> = p.ed.chain(t).iter().map(|q| ground(q.at)).collect();
        clip.add(Shape::line(pts, Stroke::new(u.max(1.0), pale(colour(og, route_key(t, tilted))))));
    }
    let team = p.ed.team;
    let chain = p.ed.chain(team);
    let c = colour(og, route_key(team, tilted));
    if p.shown_team[team] {
        for pair in chain.windows(2) {
            let width = (3.0 * u).max(2.0);
            if tilted {
                solid_leg(d, p, map, v, clip, &pair[0], &pair[1], width, c);
            } else {
                let (a, b) = (screen(pair[0].at), screen(pair[1].at));
                leg_line(clip, a, b, pair[0].mode, width, c);
                arrows(clip, a, b, pair[0].speed, 9.0 * u.max(0.75));
            }
        }
    }
    // The way to where the carried point would go
    for pair in p.held.way.windows(2) {
        clip.extend(Shape::dashed_line(&[ground(pair[0]), ground(pair[1])], Stroke::new((2.0 * u).max(1.5), TEXT), 8.0 * u, 6.0 * u));
    }
    // The leg that is waiting for its way: straight and dashed
    if let Some(change) = p.ed.waiting() {
        use super::plan_state::Change;
        let spot = match change {
            Change::Add { at } | Change::Insert { at, .. } | Change::Move { at, .. } => Some(*at),
            _ => None,
        };
        if let Some((spot, from)) = spot.zip(p.ed.chosen_point().map(|q| q.at)) {
            clip.extend(Shape::dashed_line(&[ground(from), ground(spot)], Stroke::new((2.0 * u).max(1.5), c), 8.0 * u, 6.0 * u));
        }
    }
    if !p.shown_team[team] {
        return;
    }
    let placed = p.ed.placed(team);
    let chosen = p.ed.chosen();
    // Posts' arcs and aims
    for (k, q) in placed.iter().enumerate() {
        let plain = q.plain();
        let model = match plain.action {
            Action::Snipe => 0,
            Action::Cover => 1,
            Action::Defend => 2,
            _ => continue,
        };
        // The 3D view shows the shown floor's points only
        if tilted && (v.look.is_some() || p.floor_of(q.at) != Some(p.ed.floor)) {
            continue;
        }
        let at = ground(q.at);
        if model == 2 {
            d.mark(clip, &map.marks.arcs[2], at, 3.0 * MARK * u, Some(c.gamma_multiply(0.5)));
            continue;
        }
        let aim = match p.carry {
            Some(carry) if carry.aim && Some(carry.k) == chosen && Some(k) == chosen => d.at(p.mouse.unwrap_or(p.cursor)),
            _ => ground(plain.aim),
        };
        let way = (aim - at).normalized();
        let reach = 2.5 * MARK * u;
        let half: f32 = if model == 0 { 0.16 } else { 0.6 };
        let edge = |a: f32| at + egui::emath::Rot2::from_angle(a) * way * reach;
        clip.add(Shape::convex_polygon(vec![at, edge(-half), edge(half)], c.gamma_multiply(0.35), Stroke::new(u.max(1.0), c)));
        let r = 7.0 * u.max(0.75);
        for turn in [Vec2::new(r, r), Vec2::new(r, -r)] {
            clip.line_segment([aim - turn, aim + turn], Stroke::new((2.0 * u).max(1.5), TEXT));
        }
    }
    // Throws at a spot: the flight found, seen from above, and the spot
    for (k, q) in placed.iter().enumerate() {
        let Some((kind, spot)) = spot_throw_of(&q.orders) else { continue };
        let found = p.answers.throw(q.at, spot, kind);
        if let Some(Ok(throw)) = found {
            let path: Vec<Pos2> = throw.path.iter().map(|&at| screen(at)).collect();
            clip.extend(Shape::dashed_line(&path, Stroke::new((2.0 * u).max(1.5), TEXT), 8.0 * u, 6.0 * u));
        }
        let end = ground(spot);
        let icon = if kind == 1 { &map.marks.flash_icon } else { &map.marks.frag_icon };
        clip.circle(end, 12.0 * u.max(0.75), BG, Stroke::new((2.0 * u).max(1.5), if matches!(found, Some(Err(_))) { c } else { TEXT }));
        d.mark(clip, icon, end, MARK * u * 0.8, None);
        if Some(k) == chosen {
            let words = throw_words(kind, (spot[0] - q.at[0]).hypot(spot[2] - q.at[2]), found);
            let galley = d.ink.body_galley(13.0, &words, TEXT, f32::INFINITY);
            let size = galley.size() + Vec2::new(10.0 * u, 6.0 * u);
            let tag = Rect::from_min_size(end + Vec2::new(16.0 * u, -size.y / 2.0), size);
            clip.rect_filled(tag, 2.0 * u, BG);
            clip.rect_stroke(tag, 2.0 * u, Stroke::new(u.max(1.0), TEXT), StrokeKind::Outside);
            clip.galley(tag.min + Vec2::new(5.0 * u, 3.0 * u), galley, TEXT);
        }
    }
    // Points: whole where there is room, dots where they would cover each other
    let mouse = p.mouse.unwrap_or(p.cursor);
    let places: Vec<Pos2> = placed.iter().enumerate().map(|(k, q)| match p.carry {
        Some(carry) if !carry.aim && carry.k == k => d.at(mouse),
        _ => screen(q.at),
    }).collect();
    // On the 3D view the carried point's old place stays, hollow, with a dashed line to the new one
    if let Some(k) = p.carry.filter(|c| tilted && !c.aim).map(|c| c.k).filter(|&k| k < placed.len()) {
        let old = screen(placed[k].at);
        clip.extend(Shape::dashed_line(&[old, places[k]], Stroke::new((2.0 * u).max(1.5), TEXT), 8.0 * u, 6.0 * u));
        clip.circle(old, DISC * u.max(0.75), BG, Stroke::new((2.0 * u).max(1.5), c));
        clip.text(old, egui::Align2::CENTER_CENTER, k + 1, egui::FontId::proportional(12.0 * u.max(0.8)), Color32::WHITE);
    }
    let spots: Vec<plan_view::Spot> = places.iter().zip(&placed).enumerate().map(|(k, (at, q))| plan_view::Spot {
        at: [at.x, at.y], radius: DISC * u, chosen: Some(k) == chosen, marked: !q.orders.is_empty(), number: k as u32 + 1,
    }).collect();
    let whole = plan_view::whole(&spots);
    // The chosen point last, over the others
    let order = (0..placed.len()).filter(|&k| Some(k) != chosen).chain(chosen);
    let mut order: Vec<usize> = order.collect();
    if let Some(eye) = v.eye() {
        // The nearer disc is drawn over the farther one
        let far = |k: usize| (0..3).map(|i| (placed[k].at[i] - eye[i]).powi(2)).sum::<f32>();
        order.sort_by(|&a, &b| far(b).total_cmp(&far(a)));
    }
    for k in order {
        let (q, at): (&PlanPoint, Pos2) = (placed[k], places[k]);
        if tilted {
            // In LOOK the marks a man there could see, not the one he stands at
            let there = if v.look.is_some() { Some(k) != chosen && p.seen(&v, q.at) } else { p.floor_of(q.at) == Some(p.ed.floor) };
            if !there {
                continue;
            }
            if !p.carry.is_some_and(|c| !c.aim && c.k == k) {
                let foot = ground(q.at);
                clip.line_segment([foot, at], Stroke::new((2.0 * u).max(1.5), c));
                clip.circle(foot, 3.5 * u.max(0.75), c, Stroke::new(u.max(1.0), BG));
            }
        }
        let on = Some(k) == chosen;
        let r = DISC * u.max(0.75) * if on { 1.35 } else { 1.0 };
        let fill = if on { Color32::WHITE } else { c };
        if !whole[k] {
            clip.circle_filled(at, 4.0 * u.max(0.75), fill);
            continue;
        }
        let here = p.floor_of(q.at) == Some(p.ed.floor);
        if here {
            clip.circle(at, r, fill, Stroke::new(u.max(1.0), BG));
        } else {
            clip.circle(at, r, BG, Stroke::new((2.0 * u).max(1.5), fill));
        }
        let font = egui::FontId::proportional(12.0 * u.max(0.8));
        clip.text(at, egui::Align2::CENTER_CENTER, k + 1, font.clone(), if here && on { ON_ACCENT } else { Color32::WHITE });
        let plain = q.plain();
        // What the point waits for: the go code's letter, else the meeting point's number or the seconds
        let code = u8::try_from(plain.code).ok().and_then(|c| p.words.codes.get(c as usize)).map(|w| w.chars().take(1).collect());
        if let Some(word) = code.or_else(|| wait_tag(q)) {
            let side = 15.0 * u.max(0.8);
            let wide = side.max(d.ink.body_galley(12.0, &word, ON_ACCENT, f32::INFINITY).size().x + 6.0 * u);
            let tag = Rect::from_center_size(at + Vec2::new(r + 4.0 * u + (wide - side) / 2.0, -r - 2.0 * u), Vec2::new(wide, side));
            clip.rect_filled(tag, 2.0 * u, TEXT);
            clip.text(tag.center(), egui::Align2::CENTER_CENTER, word, font, ON_ACCENT);
        }
        let icon = match spot_throw_of(&q.orders).map_or_else(|| plain.action.clone(), |(kind, _)| Action::Grenade(if kind == 1 { crate::plan::steps::Grenade::Flashbang } else { crate::plan::steps::Grenade::FragGrenade })) {
            Action::BreachDoor => Some(&map.marks.breach_icon),
            Action::Grenade(crate::plan::steps::Grenade::Flashbang) => Some(&map.marks.flash_icon),
            Action::Grenade(crate::plan::steps::Grenade::FragGrenade) => Some(&map.marks.frag_icon),
            _ => None,
        };
        if let Some(model) = icon {
            d.mark(clip, model, at + Vec2::new(-r - 8.0 * u, -r - 2.0 * u), MARK * u * 0.8, None);
        }
    }
    // The man walking the route on the 3D view, a stalk to his feet
    if let Some(feet) = p.walker().filter(|_| tilted && v.look.is_none()) {
        let (foot, head) = (screen(feet), screen([feet[0], feet[1] + EYE, feet[2]]));
        clip.line_segment([foot, head], Stroke::new((2.0 * u).max(1.5), c));
        clip.circle(foot, 3.5 * u.max(0.75), c, Stroke::new(u.max(1.0), BG));
        clip.circle(head, DISC * u.max(0.75), c, Stroke::new((2.0 * u).max(1.5), Color32::WHITE));
    }
}

fn floors(d: &Draw, p: &PlanPage, og: &OpsGear, l: &Layout) {
    let boxes = p.floor_boxes(l);
    let (Some(first), Some(last)) = (boxes.first(), boxes.last()) else { return };
    let u = l.u.max(0.75);
    let around = Rect::from_min_max(d.cx.rect(&first.0).min - Vec2::new(0.0, 30.0 * u), d.cx.rect(&last.0).max).expand(2.0 * u);
    d.cx.p.rect_filled(around, RADIUS * u, Color32::from_black_alpha(215));
    d.text(SMALL, around.min + Vec2::new(10.0, 9.0) * u, Align::Min, "Floor", DIM);
    for (r, floor) in boxes {
        let rect = d.cx.rect(&r);
        let on = floor == p.ed.floor;
        if on {
            d.cx.p.rect_filled(rect, 0.0, SELECTED);
            d.cx.p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0 * u, rect.height())), 0.0, ACCENT);
        }
        d.line_in(SMALL, rect, Align::Min, &format!("  {}", p.floor_number(floor)), if on { TEXT } else { BODY });
        // A dot for each team with points there
        let teams = (0..4).filter(|&t| p.ed.placed(t).iter().any(|q| p.floor_of(q.at) == Some(floor)));
        for (n, t) in teams.collect::<Vec<_>>().into_iter().rev().enumerate() {
            d.cx.p.circle_filled(Pos2::new(rect.right() - 10.0 * u - n as f32 * 14.0 * u, rect.center().y), 4.0 * u, team_colour(og, t));
        }
    }
}

/// A button, a tab or a row, as its look says
fn control(d: &Draw, p: &PlanPage, c: &Control, focused: bool) {
    let u = d.u;
    let r = d.cx.rect(&c.r);
    let words_colour = if c.enabled { TEXT } else { DIM };
    // Room at the left for the sign a button is drawn with
    let after_sign = Rect::from_min_max(Pos2::new(r.left() + 28.0 * u.max(0.75), r.top()), r.max);
    match c.look {
        Look::Tab | Look::Button => {
            d.cx.p.rect_filled(r, RADIUS * u, if c.lit { SELECTED } else { RAISED });
            if c.lit {
                d.cx.p.rect_filled(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - 3.0 * u), r.max), 0.0, ACCENT);
            }
            if matches!(c.cmd, Cmd::Side(_)) && !c.right.is_empty() {
                // The number of problems, over the tab's corner
                let w = d.ink.text_w(SMALL, &c.right) + 8.0 * u;
                let badge = Rect::from_min_max(Pos2::new(r.right() - w, r.top()), Pos2::new(r.right(), r.top() + 16.0 * u));
                d.line_in(SMALL, badge, Align::Center, &c.right, ACCENT);
            }
            if matches!(c.cmd, Cmd::Act(_) | Cmd::Mode(_) | Cmd::Speed(_)) {
                let count = if c.right.is_empty() { 0.0 } else { d.ink.text_w(SMALL, &c.right) + 12.0 * u };
                let words = super::ops_layout::shorten(&c.words, after_sign.width() - count - 12.0 * u, |t| d.ink.text_w(SMALL, t));
                d.line_in(SMALL, after_sign, Align::Min, &words, words_colour);
                d.line_in(SMALL, r, Align::Max, &c.right, DIM);
            } else {
                d.line_in(SMALL, r, Align::Center, &c.words, words_colour);
            }
        }
        Look::Row => {
            if !c.words.is_empty() {
                d.cx.p.rect_filled(r, RADIUS * u, if c.lit { SELECTED } else { PANEL });
                let kept = if matches!(c.cmd, Cmd::Sign(..)) { 100.0 * u.max(0.75) } else { 0.0 };
                let words = super::ops_layout::shorten(&c.words, r.width() - kept - 12.0 * u, |t| d.ink.text_w(SMALL, t));
                d.line_in(SMALL, r, Align::Min, &words, words_colour);
                d.line_in(SMALL, r, Align::Max, &c.right, DIM);
            }
        }
        Look::Field => {
            d.cx.p.rect_filled(r, RADIUS * u, BG);
            d.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), ACCENT), StrokeKind::Inside);
            name_field(d, p, r, u);
        }
        Look::Check | Look::Note => {
            let pressed = c.look == Look::Check;
            if pressed {
                d.cx.p.rect_filled(r, RADIUS * u, PANEL);
            }
            let inner = r.shrink2(egui::vec2(6.0 * u, 2.0 * u));
            d.body(inner.min, inner.width(), 12.0, &c.words, if pressed { TEXT } else { BODY });
        }
        Look::Eye => {
            let eye = Pos2::new(r.left() + 10.0 * u, r.center().y);
            let ink = if c.lit { TEXT } else { DIM };
            d.cx.p.add(egui::epaint::EllipseShape::stroke(eye, Vec2::new(8.0, 5.0) * u.max(0.75), Stroke::new(u.max(1.0), ink)));
            d.cx.p.circle_filled(eye, 2.5 * u.max(0.75), ink);
            if !c.lit {
                d.cx.p.line_segment([eye + Vec2::new(-8.0, 6.0) * u, eye + Vec2::new(8.0, -6.0) * u], Stroke::new(u.max(1.0), ink));
            }
            if !c.words.is_empty() {
                d.line_in(SMALL, Rect::from_min_max(Pos2::new(r.left() + 20.0 * u, r.top()), r.max), Align::Min, &c.words, DIM);
                d.line_in(SMALL, r, Align::Max, &c.right, DIM);
            }
        }
        Look::Arrow => {
            let way = if c.words == "<" { -1.0 } else { 1.0 };
            let m = r.center();
            let s = 6.0 * u.max(0.75);
            d.cx.p.add(Shape::convex_polygon(vec![m + Vec2::new(way * s, 0.0), m + Vec2::new(-way * s, -s), m + Vec2::new(-way * s, s)], TEXT, Stroke::NONE));
        }
        Look::Key => {
            if c.lit {
                d.cx.p.rect_filled(r, RADIUS * u, SELECTED);
            }
            let m = r.center();
            let s = 6.0 * u.max(0.75);
            let tri = |x: f32, way: f32| {
                let at = m + Vec2::new(x, 0.0);
                d.cx.p.add(Shape::convex_polygon(vec![at + Vec2::new(way * s, 0.0), at + Vec2::new(-way * s * 0.7, -s), at + Vec2::new(-way * s * 0.7, s)], TEXT, Stroke::NONE));
            };
            let bar = |x: f32| {
                d.cx.p.line_segment([m + Vec2::new(x, -s), m + Vec2::new(x, s)], Stroke::new((2.0 * u).max(1.5), TEXT));
            };
            match c.cmd {
                Cmd::First => {
                    bar(-s);
                    tri(s * 0.4, -1.0);
                }
                Cmd::Back => tri(0.0, -1.0),
                Cmd::Play => tri(0.0, 1.0),
                Cmd::Next => tri(0.0, 1.0),
                Cmd::Last => {
                    tri(-s * 0.4, 1.0);
                    bar(s);
                }
                _ => {}
            }
            if c.cmd == Cmd::Play {
                d.cx.p.rect_stroke(r.shrink(3.0 * u), RADIUS * u, Stroke::new(u.max(1.0), DIM), StrokeKind::Inside);
            }
        }
    }
    if focused {
        d.ink.ring(r);
    }
}

/// Where a meeting point's column is named among the board's go codes: its number after the four
const MEET_COLUMN: u8 = 3;

/// The board's column of a point: its go code, else its meeting point
fn column_code(q: &PlanPoint) -> Option<u8> {
    u8::try_from(q.plain().code).ok().or_else(|| match held_of(&q.orders) {
        Some(Trigger::Meet(n)) => Some(MEET_COLUMN + n),
        _ => None,
    })
}

/// The short words by a point for a meeting point (M2), a time (20s) or quiet (Q5)
fn wait_tag(q: &PlanPoint) -> Option<String> {
    match held_of(&q.orders)? {
        Trigger::Meet(n) => Some(format!("M{n}")),
        Trigger::Seconds(s) => Some(format!("{s}s")),
        Trigger::Clear { seconds } => Some(format!("Q{seconds}")),
        _ => None,
    }
}

/// The name being typed, its caret and selection, the caret kept in view, and where a click can put it
fn name_field(d: &Draw, p: &PlanPage, r: Rect, u: f32) {
    let Some(super::plan_page::Dialog::SaveAs { name, caret, all }) = &p.dialog else { return };
    let c: Vec<char> = name.chars().collect();
    let caret = (*caret).min(c.len());
    let width = |from: usize, to: usize| d.ink.text_w(SMALL, &c[from..to].iter().collect::<String>());
    let room = r.width() - 20.0 * u;
    let from = (0..caret).find(|&i| width(i, caret) <= room).unwrap_or(caret);
    let mut to = c.len();
    while to > caret && width(from, to) > room {
        to -= 1;
    }
    let left = r.left() + 6.0 * u;
    let x = |i: usize| if i < from { left - width(i, from) } else { left + width(from, i) };
    p.name_edges.replace((0..=c.len()).map(|i| x(i) - d.cx.origin.x).collect());
    // The colours of the launcher's other text fields
    let visuals = d.cx.ctx.global_style().visuals.clone();
    let (top, bottom) = (r.center().y - 9.0 * u, r.center().y + 9.0 * u);
    if *all {
        d.cx.p.rect_filled(Rect::from_min_max(Pos2::new(x(from), top), Pos2::new(x(to), bottom)), 0.0, visuals.selection.bg_fill);
    }
    d.line_in(SMALL, r, Align::Min, &c[from..to].iter().collect::<String>(), TEXT);
    let at = x(caret);
    d.cx.p.line_segment([Pos2::new(at, top), Pos2::new(at, bottom)], Stroke::new(u.max(1.0), visuals.text_cursor.stroke.color));
}

/// Where each go code's words start, from left to right, and whether they are the short ones: `codes` holds each column's
/// place and the widths of its whole and its short words. Whole words that would run into the next code's are cut short,
/// and the last code's end where the board does (`right`)
fn code_places(codes: &[(f32, [f32; 2])], right: f32, gap: f32) -> Vec<(f32, bool)> {
    let mut end = right;
    let mut places: Vec<(f32, bool)> = codes.iter().rev().enumerate().map(|(i, &(x, [whole, short]))| {
        let cut = i > 0 && x + whole > end;
        let at = x.min(end - if cut { short } else { whole });
        end = at - gap;
        (at, cut)
    }).collect();
    places.reverse();
    places
}

fn board(d: &Draw, p: &PlanPage, og: &mut OpsGear, l: &Layout) {
    let u = l.u;
    let controls = p.controls(l);
    let head = d.cx.rect(&l.line);
    d.line_in(SMALL, head, Align::Min, &format!("Team   {} men", p.men.len()), BODY);
    // The lines of all teams, lined up at their go codes
    let marks: Vec<Vec<Mark>> = (0..4).map(|t| p.ed.placed(t).iter().map(|q| Mark { id: u64::from(q.id), code: column_code(q), waits: None }).collect()).collect();
    let route = l.rows.first().map_or(l.board, |r| r.route);
    let lanes = plan_lanes::lanes(&marks, route.w);
    // Lines longer than the box scroll together, the chosen point kept in it
    let at = p.ed.chosen().and_then(|k| lanes.x[p.ed.team].get(k).copied()).unwrap_or(0.0);
    let scroll = (at - route.w / 2.0).clamp(0.0, (lanes.width - route.w).max(0.0));
    let x_of = |x: f32| d.at([route.x + x - scroll, 0.0]).x;
    d.line_in(SMALL, Rect::from_min_max(Pos2::new(x_of(0.0), head.top()), Pos2::new(x_of(0.0) + 80.0 * u, head.bottom())), Align::Min, "Points", BODY);
    let mut words_end = x_of(0.0);
    let mut codes: Vec<(f32, [String; 2])> = Vec::new();
    for col in &lanes.columns {
        let x = x_of(col.x);
        if col.x < scroll || col.x - scroll > route.w {
            continue;
        }
        let bottom = l.rows.last().map_or(head.bottom(), |r| d.cx.rect(&r.rect).bottom());
        d.cx.p.line_segment([Pos2::new(x, head.bottom() - 6.0 * u), Pos2::new(x, bottom)], Stroke::new(1.0, LINE));
        if let Some(word) = col.code.map(|c| p.words.codes.get(c as usize).cloned().unwrap_or_else(|| format!("MEET {}", c - MEET_COLUMN))) {
            let waiting = col.teams.len();
            let whole = format!("{}  {waiting} {}", word, if waiting == 1 { "team waits" } else { "teams wait" });
            codes.push((x, [whole, format!("{word}  {waiting}")]));
        }
    }
    let widths: Vec<(f32, [f32; 2])> = codes.iter().map(|(x, t)| (*x, [d.ink.text_w(SMALL, &t[0]), d.ink.text_w(SMALL, &t[1])])).collect();
    for ((_, texts), (at, short)) in codes.iter().zip(code_places(&widths, head.right(), 12.0 * u)) {
        let text = &texts[usize::from(short)];
        d.line_in(SMALL, Rect::from_min_max(Pos2::new(at, head.top()), Pos2::new(head.right(), head.bottom())), Align::Min, text, TEXT);
        words_end = words_end.max(at + 6.0 * u + d.ink.text_w(SMALL, text));
    }
    let note = "In order, not to a time scale";
    if words_end + 24.0 * u < head.right() - d.ink.text_w(SMALL, note) {
        d.line_in(SMALL, head, Align::Max, note, DIM);
    }
    for (t, row) in l.rows.iter().enumerate() {
        let rect = d.cx.rect(&row.rect);
        let on = t == p.ed.team;
        let c = team_colour(og, t);
        d.cx.p.rect_filled(rect, 0.0, if on { SELECTED } else { PANEL });
        d.cx.p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(4.0 * u.max(0.75), rect.height())), 0.0, c);
        let name = d.cx.rect(&row.name);
        let men = p.team_men(t);
        let count = format!("{} / {}", men.len(), p.team_size);
        if on {
            d.text(SMALL, name.min + Vec2::new(8.0, 14.0) * u, Align::Min, &TEAM_NAMES[t].to_uppercase(), TEXT);
            d.text(SMALL, name.min + Vec2::new(8.0 * u, name.height() - 24.0 * u.max(0.75)), Align::Min, &count, BODY);
        } else {
            d.line_in(SMALL, name, Align::Min, &format!(" {}", TEAM_NAMES[t].to_uppercase()), TEXT);
            d.line_in(SMALL, name, Align::Max, &count, BODY);
        }
        if men.is_empty() {
            let words = if p.ed.placed(t).is_empty() { "No men" } else { "Route, no men" };
            let area = Rect::from_min_max(d.cx.rect(&row.places[0]).min, d.cx.rect(&row.carried[3]).max);
            d.line_in(SMALL, area, Align::Min, words, BODY);
        } else {
            for (i, place) in row.places.iter().enumerate() {
                let r = d.cx.rect(place);
                match men.get(i) {
                    Some(m) => {
                        face(d, og, &m.headshot, r);
                        if i == 0 {
                            d.cx.p.line_segment([r.left_top(), r.right_top()], Stroke::new((2.0 * u).max(1.5), Color32::WHITE));
                        }
                        let under = d.cx.rect(&row.surnames[i]);
                        if under.height() > 0.0 {
                            let wide = |t: &str| d.ink.body_galley(10.0, t, BODY, f32::INFINITY).size().x;
                            let galley = d.ink.body_galley(10.0, &super::ops_layout::shorten(&m.surname.to_uppercase(), under.width(), wide), BODY, f32::INFINITY);
                            d.cx.p.with_clip_rect(under).galley(Pos2::new(under.center().x - (galley.size().x / 2.0).min(under.width() / 2.0), under.top()), galley, BODY);
                        }
                    }
                    None => {
                        d.cx.p.rect_stroke(r, 0.0, Stroke::new(u.max(1.0), Color32::from_rgb(104, 112, 122)), StrokeKind::Inside);
                    }
                }
            }
            let carried: [u32; 4] = men.iter().fold([0; 4], |a, m| std::array::from_fn(|i| a[i] + m.carried[i]));
            for (i, sign) in row.carried.iter().enumerate() {
                let r = d.cx.rect(sign);
                let at = Pos2::new(r.left() + 8.0 * u.max(0.75), r.center().y);
                if let Some(map) = p.map() {
                    let model = [&map.marks.flash_icon, &map.marks.frag_icon, &map.marks.breach_icon, &map.marks.arcs[0]][i];
                    d.mark(&d.cx.p, model, at, LIST_MARK * u.max(0.75) * 0.8, None);
                }
                let words = Rect::from_min_max(Pos2::new(at.x + 6.0 * u, r.top()), r.max);
                d.line_in(SMALL, words, Align::Min, &carried[i].to_string(), if carried[i] == 0 { DIM } else { BODY });
            }
        }
        // The route: one point each, filled on the floor shown
        let box_ = d.cx.rect(&row.route);
        let y = if on { box_.center().y - 8.0 * u.max(0.75) } else { box_.center().y };
        let clip = d.cx.p.with_clip_rect(box_.expand2(Vec2::new(12.0 * u, 0.0)));
        let xs: Vec<f32> = lanes.x[t].iter().map(|&x| x_of(x)).collect();
        if let (Some(first), Some(last)) = (xs.first(), xs.last()) {
            clip.line_segment([Pos2::new(*first, y), Pos2::new(*last, y)], Stroke::new(if on { (3.0 * u).max(2.0) } else { u.max(1.0) }, c));
        }
        let numbered = on && plan_lanes::numbered(&lanes.x[t]);
        for (k, (&x, q)) in xs.iter().zip(p.ed.placed(t)).enumerate() {
            let chosen = on && p.ed.chosen() == Some(k);
            let here = p.floor_of(q.at).is_none_or(|f| f == p.ed.floor);
            let fill = if chosen { Color32::WHITE } else { c };
            let r = if numbered { 9.0 * u.max(0.75) } else { 4.0 * u.max(0.75) } * if chosen { 1.25 } else { 1.0 };
            let at = Pos2::new(x, y);
            if here {
                clip.circle_filled(at, r, fill);
            } else {
                clip.circle(at, r, BG, Stroke::new(u.max(1.0), fill));
            }
            // A time or quiet has no column: it is told over its point
            if on && matches!(held_of(&q.orders), Some(Trigger::Seconds(_) | Trigger::Clear { .. })) {
                if let Some(word) = wait_tag(q) {
                    clip.text(at - Vec2::new(0.0, r + 2.0 * u), egui::Align2::CENTER_BOTTOM, word, egui::FontId::proportional(10.0 * u.max(0.85)), TEXT);
                }
            }
            if numbered {
                clip.text(at, egui::Align2::CENTER_CENTER, k + 1, egui::FontId::proportional(10.0 * u.max(0.85)), if chosen { ON_ACCENT } else { Color32::WHITE });
            }
        }
        if on {
            if let Some(q) = p.ed.plain() {
                let mode = MODES.iter().position(|m| *m == q.mode).unwrap_or(0);
                let speed = SPEEDS.iter().position(|s| *s == q.speed).unwrap_or(1);
                let title = |w: &str| w.chars().take(1).collect::<String>() + &w.chars().skip(1).collect::<String>().to_lowercase();
                let floor = p.ed.chosen_point().and_then(|q| p.floor_of(q.at)).map_or(String::new(), |f| format!(", floor {}", p.floor_number(f)));
                let waits = match p.ed.held() {
                    Some(Trigger::Meet(n)) => format!(", meeting point {n}"),
                    Some(Trigger::Seconds(s)) => format!(", {s} s"),
                    Some(Trigger::Clear { seconds }) => format!(", until quiet for {seconds} s"),
                    _ => String::new(),
                };
                let words = format!("{}, {}{floor}{waits}", title(&p.words.modes[mode]), title(&p.words.speeds[speed]));
                d.body(Pos2::new(box_.left(), y + 12.0 * u.max(0.75)), box_.width(), 12.0, &words, BODY);
            }
        }
    }
    for c in controls.iter().filter(|c| matches!(c.look, Look::Key | Look::Eye) && l.board.contains(&c.r)) {
        control(d, p, c, false);
    }
}

/// A man's face cut to the square, as the roster strip cuts it
fn face(d: &Draw, og: &mut OpsGear, headshot: &str, r: Rect) {
    let tex = og.tex(&d.cx.ctx, headshot, false);
    d.cx.p.rect_filled(r, 0.0, RAISED);
    if let (Some(t), Some((b, w, h))) = (&tex, og.head_of(headshot)) {
        if let Some((dest, uv)) = facefit::clip(facefit::square_uv(b, w, h), r) {
            d.cx.p.image(t.id(), dest, uv, Color32::WHITE);
        }
    }
}

fn side(d: &Draw, p: &PlanPage, og: &mut OpsGear, l: &Layout) {
    let u = l.u;
    let s = d.cx.rect(&l.side);
    let controls = p.controls(l);
    let of_side: Vec<&Control> = controls.iter().filter(|c| l.side.contains(&c.r)).collect();
    for c in &of_side {
        control(d, p, c, false);
    }
    let top = of_side.first().map_or(s.top(), |c| d.cx.rect(&c.r).bottom()) + 16.0 * u;
    let heading = |y: f32, words: &str| d.text(SMALL, Pos2::new(s.left(), y - 18.0 * u.max(0.8)), Align::Min, words, DIM);
    let rect_of = |want: fn(Cmd) -> bool| of_side.iter().find(|c| want(c.cmd)).map(|c| d.cx.rect(&c.r));
    match p.side {
        Side::Point => match p.ed.chosen() {
            None => {
                d.body(Pos2::new(s.left(), top), s.width(), 14.0, &format!("{} has no points yet.", TEAM_NAMES[p.ed.team]), BODY);
            }
            Some(k) => {
                let c = team_colour(og, p.ed.team);
                let disc = Pos2::new(s.left() + 14.0 * u, top + 10.0 * u);
                d.cx.p.circle_filled(disc, 13.0 * u.max(0.75), c);
                d.cx.p.text(disc, egui::Align2::CENTER_CENTER, k + 1, egui::FontId::proportional(12.0 * u.max(0.8)), Color32::WHITE);
                d.text(BIG, Pos2::new(s.left() + 36.0 * u, top), Align::Min, &format!("{} {}", TEAM_NAMES[p.ed.team].to_uppercase(), k + 1), TEXT);
                let placed = p.ed.placed(p.ed.team);
                let mut from = p.floor_of(placed[k].at).map_or_else(String::new, |f| format!("Floor {}", p.floor_number(f)));
                if k > 0 {
                    // The walk from the point before, along its route
                    let chain = p.ed.chain(p.ed.team);
                    let ids = (placed[k - 1].id, placed[k].id);
                    let i = chain.iter().position(|q| q.id == ids.0 && !q.route);
                    let j = chain.iter().position(|q| q.id == ids.1 && !q.route);
                    if let (Some(i), Some(j)) = (i, j) {
                        let walk: f32 = chain[i..=j].windows(2).map(|w| (0..3).map(|a| (w[0].at[a] - w[1].at[a]).powi(2)).sum::<f32>().sqrt()).sum();
                        from = format!("{from}, {:.0} m from {k}", walk / crate::grenade::UNITS_PER_METER);
                    }
                }
                let galley = d.ink.body_galley(13.0, &from, BODY, f32::INFINITY);
                d.cx.p.galley(Pos2::new(s.right() - galley.size().x, top + 2.0 * u), galley, BODY);
                if let Some(r) = rect_of(|c| matches!(c, Cmd::Mode(_))) {
                    heading(r.top(), "ROE");
                }
                if let Some(r) = rect_of(|c| matches!(c, Cmd::SetFor(_))) {
                    d.line_in(SMALL, Rect::from_min_size(Pos2::new(s.left(), r.top()), Vec2::new(90.0 * u, r.height())), Align::Min, "Set for", DIM);
                    let words = Rect::from_min_max(Pos2::new(r.right(), r.top()), Pos2::new(s.right() - r.width(), r.bottom()));
                    d.line_in(SMALL, words, Align::Center, &p.set_for_words(), BODY);
                }
                if let Some(r) = rect_of(|c| matches!(c, Cmd::HoldBy(_))) {
                    let arrow = r.width();
                    let left = of_side.iter().find(|c| c.cmd == Cmd::HoldBy(-1)).map_or(r, |c| d.cx.rect(&c.r));
                    let words = Rect::from_min_max(Pos2::new(left.right(), left.top()), Pos2::new(s.right() - arrow, left.bottom()));
                    d.line_in(SMALL, words, Align::Center, &p.hold_words(), BODY);
                }
                if let Some(r) = rect_of(|c| matches!(c, Cmd::Act(_))) {
                    heading(r.top(), "ACTIONS");
                }
                // Each mode's line and each speed's arrow heads, as the routes show them
                let sign = |r: Rect| Pos2::new(r.left() + 16.0 * u.max(0.75), r.center().y);
                for c in &of_side {
                    let at = sign(d.cx.rect(&c.r));
                    let half = Vec2::new(9.0 * u.max(0.75), 0.0);
                    match c.cmd {
                        Cmd::Mode(i) => leg_line(&d.cx.p, at - half, at + half, MODES[i], (2.0 * u).max(1.5), TEXT),
                        Cmd::Speed(i) => {
                            let heads = 3 - i;
                            for n in 0..heads {
                                let s = 3.5 * u.max(0.75);
                                let tip = at + Vec2::new((n as f32 - (heads - 1) as f32 / 2.0) * 2.0 * s, 0.0);
                                d.cx.p.add(Shape::convex_polygon(vec![tip + Vec2::new(s, 0.0), tip + Vec2::new(-s, -s), tip + Vec2::new(-s, s)], TEXT, Stroke::NONE));
                            }
                        }
                        _ => {}
                    }
                }
                // The level's marker models on the action buttons
                if let Some(map) = p.map() {
                    for c in &of_side {
                        let Cmd::Act(kind) = c.cmd else { continue };
                        let model = match kind {
                            1 => &map.marks.flash_icon,
                            2 => &map.marks.frag_icon,
                            3 => &map.marks.breach_icon,
                            4..=6 => &map.marks.arcs[kind as usize - 4],
                            _ => continue,
                        };
                        let r = d.cx.rect(&c.r);
                        d.mark(&d.cx.p, model, sign(r), LIST_MARK * u.max(0.75) * 0.8, None);
                    }
                }
                if let Some(r) = rect_of(|c| matches!(c, Cmd::Code(_))) {
                    heading(r.top(), "WAIT FOR");
                    // Under the row of the meeting point, the time and quiet
                    let mut y = rect_of(|c| matches!(c, Cmd::Hold(_))).map_or(r.bottom(), |h| h.bottom()) + 12.0 * u;
                    let h = d.ink.body_galley(14.0, &p.sentence(), TEXT, s.width()).size().y;
                    if y + h <= s.bottom() {
                        y += d.body(Pos2::new(s.left(), y), s.width(), 14.0, &p.sentence(), TEXT);
                        d.cx.p.hline(s.x_range(), y + 10.0 * u, Stroke::new(1.0, LINE));
                    }
                }
            }
        },
        Side::Team => {
            let men = p.team_men(p.ed.team);
            d.cx.p.hline(s.x_range(), top - 6.0 * u, Stroke::new(3.0 * u.max(0.75), team_colour(og, p.ed.team)));
            d.text(BIG, Pos2::new(s.left(), top + 4.0 * u), Align::Min, &TEAM_NAMES[p.ed.team].to_uppercase(), TEXT);
            let codes: std::collections::BTreeSet<i32> = p.ed.placed(p.ed.team).iter().map(|q| q.plain().code).filter(|c| *c >= 0).collect();
            let words = format!("{} points, {} go {}", p.ed.placed(p.ed.team).len(), codes.len(), if codes.len() == 1 { "code" } else { "codes" });
            let galley = d.ink.body_galley(13.0, &words, BODY, f32::INFINITY);
            d.cx.p.galley(Pos2::new(s.right() - galley.size().x, top + 4.0 * u), galley, BODY);
            for (i, c) in of_side.iter().filter(|c| matches!(c.cmd, Cmd::Man(_))).enumerate() {
                let Some(m) = men.get(i) else { continue };
                let r = d.cx.rect(&c.r);
                d.cx.p.rect_filled(r, RADIUS * u, PANEL);
                let clip = d.cx.p.with_clip_rect(r);
                let side = (r.height() - 10.0 * u).min(84.0 * u);
                face(d, og, &m.headshot, Rect::from_min_size(r.min + Vec2::splat(5.0 * u), Vec2::splat(side)));
                let x = r.left() + side + 16.0 * u;
                let row = |n: f32| r.top() + 6.0 * u + n * (r.height() - 10.0 * u) / 4.0;
                let put = |at: Pos2, words: &str, colour: Color32| {
                    let galley = d.ink.body_galley(12.0, words, colour, f32::INFINITY);
                    clip.galley(at, galley, colour);
                };
                let right = |y: f32, words: &str| {
                    let galley = d.ink.body_galley(12.0, words, DIM, f32::INFINITY);
                    clip.galley(Pos2::new(r.right() - 8.0 * u - galley.size().x, y), galley, DIM);
                };
                put(Pos2::new(x, row(0.0)), &m.surname.to_uppercase(), TEXT);
                right(row(0.0), if i == 0 { "Leader" } else { &m.specialty });
                if let Some((gun, mags)) = m.guns.first() {
                    put(Pos2::new(x, row(1.0)), &format!("{gun}  x{mags}"), TEXT);
                }
                if let Some((gun, _)) = m.guns.get(1) {
                    right(row(1.0), gun);
                }
                let items = m.items.iter().map(|(name, n)| format!("{n} {name}")).collect::<Vec<_>>().join(", ");
                // The items end where the gun's picture begins
                let room = Rect::from_min_max(Pos2::new(r.right() - 120.0 * u, row(2.0)), r.max - Vec2::splat(6.0 * u));
                let items = super::ops_layout::shorten(&items, room.left() - x - 6.0 * u, |t| d.ink.body_galley(12.0, t, BODY, f32::INFINITY).size().x);
                put(Pos2::new(x, row(2.0)), &items, BODY);
                put(Pos2::new(x, row(3.0)), &m.uniform, DIM);
                if let Some(t) = og.tex_clear(&d.cx.ctx, &m.picture) {
                    // No scale: fitted to the room
                    og.picture_in(d.cx, &t, room, 0.0);
                }
            }
        }
        Side::Recon => {
            let card = Rect::from_min_size(Pos2::new(s.left(), top), Vec2::new(s.width(), (132.0 * u).round().max(84.0) - 4.0 * u));
            d.cx.p.rect_filled(card, RADIUS * u, PANEL);
            let text = match (p.legend, p.sign) {
                (Some(n), _) => p.words.legend.get(n).map(|w| (w.0.clone(), w.1.clone())),
                (None, Some((g, i))) => p.signs(g).get(i).map(|m| (m.title.clone(), m.desc.clone())),
                _ => None,
            };
            if let Some((title, desc)) = text {
                let clip = d.cx.p.with_clip_rect(card);
                let w = card.width() - 20.0 * u;
                let head = d.ink.body_galley(14.0, &title.to_uppercase(), TEXT, w);
                let h = head.size().y;
                clip.galley(card.min + Vec2::splat(10.0 * u), head, TEXT);
                let body = d.ink.body_galley(13.0, &desc, BODY, w);
                clip.galley(card.min + Vec2::new(10.0 * u, 18.0 * u + h), body, BODY);
            }
            // Each row's sign
            if let Some(map) = p.map() {
                for c in &of_side {
                    let r = d.cx.rect(&c.r);
                    let Cmd::Sign(g, i) = c.cmd else { continue };
                    if let Some(m) = p.signs(g).get(i) {
                        d.mark(&d.cx.p, marker(map, g, m), Pos2::new(r.right() - 72.0 * u.max(0.75), r.center().y), LIST_MARK * u.max(0.75), None);
                    }
                }
            }
        }
        Side::Checks => {
            let note = 40.0 * u;
            d.body(Pos2::new(s.left(), s.bottom() - note + 6.0 * u), s.width(), 12.0, super::plan_checks::NOTE, DIM);
        }
        Side::Plan => {
            let (head, under) = match &p.dialog {
                None => p.current().map_or((String::new(), ""), |c| (c.name.clone(), if p.unsaved() { "Unsaved changes" } else { "Saved" })),
                Some(Dialog::SaveAs { .. }) => (if p.current().is_some() { "Save as new" } else { "Save as" }.to_string(), ""),
                Some(Dialog::Replace { name }) => (super::launch_plan::replace_question(name), "The saved plan of that name is written over."),
                Some(Dialog::Open { .. }) => ("Open a saved plan".to_string(), ""),
            };
            if !head.is_empty() {
                let h = d.body(Pos2::new(s.left(), top), s.width(), 14.0, &head, TEXT);
                if !under.is_empty() {
                    d.body(Pos2::new(s.left(), top + h + 6.0 * u), s.width(), 12.0, under, BODY);
                }
            }
        }
    }
    if let Some(c) = p.focus.and_then(|i| of_side.get(i)) {
        d.ink.ring(d.cx.rect(&c.r));
    }
}

/// The foot's prompts: what the buttons do now, and undo and redo at the right
/// On a pad LT stands for both triggers, and Help is Y held
pub fn prompts_of(p: &PlanPage, l: &Layout, pad: bool) -> Vec<(Act, &'static str)> {
    let a = Act::Confirm;
    let b = Act::Back;
    if p.asking {
        return vec![(a, "Choose"), (b, "Cancel")];
    }
    if p.menu.is_some() {
        return vec![(a, "Choose"), (b, "Close")];
    }
    if p.solid.look.is_some() {
        let mut out = vec![(b, "Back to 3D")];
        if p.carry.is_some() {
            out.insert(0, (a, "Set the aim"));
        }
        return out;
    }
    if p.carry.is_some() {
        return vec![(a, if p.carry.is_some_and(|c| c.aim) { "Set the aim" } else { "Put down" }), (b, "Put back")];
    }
    if p.focus.is_some() {
        if matches!(p.dialog, Some(super::plan_page::Dialog::Open { .. })) {
            return vec![(a, "Open"), (Act::X, "Delete"), (b, "Cancel")];
        }
        let turn = if pad { (Act::LT, "Page") } else { (Act::Y, "Next page") };
        return match p.side {
            Side::Team => vec![(a, "Open in GEAR"), (b, "Back to the map"), turn],
            Side::Recon => vec![(a, "Go to it"), (Act::X, "Show or hide"), (b, "Back to the map"), turn],
            _ => vec![(a, "Choose"), (b, "Back to the map"), turn],
        };
    }
    if pad && p.off_map(l) {
        let triggers = if super::plan_input::inside(l.side, p.cursor) { "Page" } else { "Team" };
        return vec![(a, "Choose"), (Act::Y, "Orders"), (Act::LT, triggers), (Act::Help, "Controls")];
    }
    let word = match p.hover() {
        Some(super::plan_input::Under::Point(_)) => "Pick up",
        Some(super::plan_input::Under::Aim(_)) => "Pick up",
        Some(super::plan_input::Under::Leg(_)) => "Insert",
        _ => "Add",
    };
    let view = if p.solid.want { "Flat map, hold to tilt" } else { "3D view" };
    if !pad {
        return vec![(a, word), (Act::X, "Delete"), (Act::Y, "Orders"), (Act::Auto, view), (Act::Help, "Controls")];
    }
    vec![
        (a, word), (Act::Menu, "Menu"), (Act::X, "Delete"), (Act::Y, "Orders"), (Act::LT, "Team"), (Act::RT, "Draw (hold)"),
        (Act::Move(super::focus::Dir::Up), "Floor, point"), (Act::Auto, view), (Act::Help, "Controls"),
    ]
}

fn foot(d: &Draw, g: &mut Glyphs, set: prompts::Set, p: &PlanPage, l: &Layout) {
    let u = l.u;
    let foot = d.cx.rect(&l.foot);
    let top = foot.center().y - prompts::KEYCAP_H * u / 2.0;
    let mut x = foot.left();
    let pad = set != prompts::Set::Keys;
    for (act, words) in prompts_of(p, l, pad) {
        // Flat or 3D is View on a pad and V on the keys
        let act = if act == Act::Auto && !pad { Act::Watch } else { act };
        let (act, words) = if act == Act::Help && pad { (Act::Y, format!("{words} {}", prompts::HOLD_NOTE)) } else { (act, prompts::held_words(set, act, words)) };
        let label = super::input::binding(act).label;
        x += prompts::draw(d.ink, g, set, Pos2::new(x, top), act, label, false) + 8.0 * u;
        if act == Act::LT {
            x += prompts::draw(d.ink, g, set, Pos2::new(x, top), Act::RT, super::input::binding(Act::RT).label, false) + 8.0 * u;
        }
        let galley = d.ink.body_galley(14.0, &words, BODY, f32::INFINITY);
        let w = galley.size().x;
        d.cx.p.galley(Pos2::new(x, foot.center().y - galley.size().y / 2.0), galley, BODY);
        x += w + 28.0 * u;
    }
    let mut right = foot.right();
    for (act, words, key) in [(Act::L3, "Redo", "Ctrl+Y"), (Act::R3, "Undo", "Ctrl+Z")] {
        let galley = d.ink.body_galley(14.0, words, BODY, f32::INFINITY);
        right -= galley.size().x;
        d.cx.p.galley(Pos2::new(right, foot.center().y - galley.size().y / 2.0), galley, BODY);
        if pad {
            right -= prompts::width(d.ink, g, set, act, super::input::binding(act).label) + 8.0 * u;
            prompts::draw(d.ink, g, set, Pos2::new(right, top), act, super::input::binding(act).label, false);
        } else {
            let cap = d.ink.body_galley(12.0, key, TEXT, f32::INFINITY);
            right -= cap.size().x + 20.0 * u;
            let r = Rect::from_min_size(Pos2::new(right, top), Vec2::new(cap.size().x + 12.0 * u, prompts::KEYCAP_H * u));
            d.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), DIM), StrokeKind::Inside);
            d.cx.p.galley(r.center() - cap.size() / 2.0, cap, TEXT);
        }
        right -= 28.0 * u;
    }
}

/// The boxes of the point menu's rows, the menu beside its point and kept on the map
pub fn menu_boxes(p: &PlanPage, l: &Layout) -> Vec<R> {
    let Some((at, _)) = p.menu else { return Vec::new() };
    let u = l.u.max(0.75);
    let (w, h) = ((240.0 * u).round(), (30.0 * u).round());
    let n = p.menu_rows().len() as f32;
    let beside = if at[0] + 24.0 * u + w > l.map.right() { at[0] - 24.0 * u - w } else { at[0] + 24.0 * u };
    // MORE's list stands at the map's edge, beside its button
    let x = if p.more { l.map.right() - w - 8.0 * u } else { beside }.round();
    let y = if p.more { l.map.y + 8.0 * u } else { at[1].min(l.map.bottom() - n * h - 8.0 * u).max(l.map.y + 8.0 * u) }.round();
    (0..p.menu_rows().len()).map(|i| R::new(x, y + i as f32 * h, w, h)).collect()
}

/// The two answers to the question before the first edit
pub fn ask_boxes(l: &Layout) -> [R; 2] {
    let u = l.u.max(0.75);
    let (w, h) = ((200.0 * u).round(), (40.0 * u).round());
    let (cx, cy) = ((l.map.x + l.map.w / 2.0).round(), (l.map.y + l.map.h / 2.0).round());
    [R::new(cx - w - 8.0, cy + 8.0, w, h), R::new(cx + 8.0, cy + 8.0, w, h)]
}

/// The F1 card: every button and key of the page
pub const HELP_ROWS: [(&str, &str, &str); 18] = [
    ("Add, insert, pick up, put down", "A", "Enter, click"),
    ("Point menu", "Hold A", "M, right click"),
    ("Delete the point under the cursor", "X", "R, Delete"),
    ("Orders", "Y", "T"),
    ("Previous or next team, or side page there", "LT, RT", "1 to 4"),
    ("Previous or next point, hold to play", "D-pad left, right", "Arrows, Space"),
    ("Floor up or down", "D-pad up, down", "Arrows, Ctrl+wheel"),
    ("Cursor, map, side column and teams", "Left stick", "W A S D, drag"),
    ("Zoom", "Right stick up, down", "Wheel, PgUp, PgDn"),
    ("Turn the map", "Right stick left, right", ", . Shift+drag"),
    ("Draw a route", "A, then hold RT and move", "Ctrl+drag, Shift+Enter"),
    ("Undo, redo", "R3, L3", "Ctrl+Z, Ctrl+Y"),
    ("Fit the route, centre the point", "", "Home, End"),
    ("First or last point", "", "Shift+Left, Shift+Right"),
    ("Flat map or 3D view", "View", "V"),
    ("Tilt the 3D view", "Hold View, right stick up, down", "[ ], middle or Shift+drag"),
    ("Look from the point", "Point menu", "L"),
    ("This card", "Hold Y", "F1"),
];

fn overlays(d: &Draw, _ui: &egui::Ui, p: &PlanPage, l: &Layout) {
    let u = l.u.max(0.75);
    if let Some((_, sel)) = p.menu {
        for (i, (r, (_, words))) in menu_boxes(p, l).iter().zip(p.menu_rows()).enumerate() {
            let rect = d.cx.rect(r);
            d.cx.p.rect_filled(rect, 0.0, if i == sel { SELECTED } else { PANEL });
            d.line_in(SMALL, rect, Align::Min, words, TEXT);
        }
    }
    if p.asking {
        let [yes, no] = ask_boxes(l).map(|r| d.cx.rect(&r));
        let card = Rect::from_min_max(yes.min - Vec2::new(24.0, 96.0) * u, no.max + Vec2::splat(24.0 * u));
        d.cx.p.rect_filled(card, RADIUS * u, PANEL);
        d.cx.p.rect_stroke(card, RADIUS * u, Stroke::new(u.max(1.0), DIM), StrokeKind::Outside);
        let n = p.ed.doc.odd;
        let (words, agree) = if p.ed.replaces {
            (REPLACE_DRAFT.to_string(), "Replace")
        } else {
            (format!("This plan has {n} {} this page cannot edit. Editing here drops them.", if n == 1 { "order" } else { "orders" }), "Edit a copy")
        };
        d.ink.body_centred(Rect::from_min_max(card.min, Pos2::new(card.right(), yes.top())), 16.0 * u, 15.0, 3, &words, TEXT);
        d.cx.p.rect_filled(yes, RADIUS * u, ACCENT);
        d.line_in(SMALL, yes, Align::Center, agree, ON_ACCENT);
        d.cx.p.rect_filled(no, RADIUS * u, RAISED);
        d.line_in(SMALL, no, Align::Center, "Cancel", TEXT);
        d.ink.ring(if p.held.ask_no { no } else { yes }.expand(3.0 * u));
    }
    if p.help {
        let h = (26.0 * u).round();
        let size = Vec2::new(720.0 * u, h * (HELP_ROWS.len() as f32 + 2.0));
        let card = Rect::from_center_size(d.cx.rect(&l.map).center(), size);
        d.cx.p.rect_filled(card, RADIUS * u, PANEL);
        d.cx.p.rect_stroke(card, RADIUS * u, Stroke::new(u.max(1.0), DIM), StrokeKind::Outside);
        for (i, (what, pad, keys)) in [("", "Controller", "Mouse and keyboard")].into_iter().chain(HELP_ROWS).enumerate() {
            let y = card.top() + h * (i as f32 + 0.6);
            let put = |x: f32, words: &str, colour: Color32| {
                d.body(Pos2::new(card.left() + x * u, y), f32::INFINITY, 13.0, words, colour);
            };
            put(16.0, what, TEXT);
            put(300.0, pad, if i == 0 { DIM } else { BODY });
            put(500.0, keys, if i == 0 { DIM } else { BODY });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_go_codes_words_never_run_into_the_next_ones() {
        // Far apart: whole, at their columns
        assert_eq!(code_places(&[(100.0, [80.0, 30.0]), (300.0, [80.0, 30.0])], 500.0, 10.0), [(100.0, false), (300.0, false)]);
        // Close: the first is cut short; the last ends with the board
        assert_eq!(code_places(&[(390.0, [80.0, 30.0]), (440.0, [80.0, 30.0])], 500.0, 10.0), [(380.0, true), (420.0, false)]);
        assert!(code_places(&[], 500.0, 10.0).is_empty());
    }

    #[test]
    fn the_foot_names_the_pads_triggers_directions_and_held_buttons() {
        let mut p = super::super::plan_3d::tests::walled();
        let l = super::super::plan_layout::layout(1920.0, 1080.0, 4, 0, 4);
        p.view_over(&l);
        let words = |p: &PlanPage, pad: bool| prompts_of(p, &l, pad).into_iter().map(|w| w.1).collect::<Vec<_>>();
        p.cursor = [l.map.x + l.map.w / 2.0, l.map.y + l.map.h / 2.0];
        for w in ["Menu", "Team", "Draw (hold)", "Floor, point", "Controls"] {
            assert!(words(&p, true).contains(&w), "{w}");
        }
        assert!(!words(&p, false).contains(&"Team"));
        p.cursor = [l.side.x + 5.0, l.side.y + 5.0];
        assert!(words(&p, true).contains(&"Page"));
        p.focus = Some(super::super::plan_page::Side::ALL.len());
        assert!(words(&p, true).contains(&"Page"));
    }

    #[test]
    fn a_signs_side_seen_edge_on_is_not_drawn() {
        let at = |p: [[f32; 2]; 3]| p.map(|q| Pos2::new(q[0], q[1]));
        assert!(has_width(at([[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]])));
        assert!(!has_width(at([[0.0, 0.0], [10.0, 0.0], [20.0, 0.001]])), "a line");
        assert!(!has_width(at([[3.0, 3.0]; 3])), "a point");
    }

    #[test]
    fn tilted_and_looked_from_a_route_has_the_games_brighter_colour() {
        for team in 0..4 {
            assert_eq!(route_key(team, false), plan_map::PATH[team]);
            assert!(route_key(team, true).ends_with("_WAYPOINT"));
            assert_eq!(route_key(team, true).replace("WAYPOINT", "PATH"), plan_map::PATH[team]);
        }
    }

    #[test]
    fn a_leg_with_a_halo_is_dark_under_and_wider_in_every_mode() {
        let (a, b) = (Pos2::ZERO, Pos2::new(200.0, 0.0));
        let strokes = |shapes: Vec<Shape>| shapes.into_iter().map(|s| match s {
            Shape::LineSegment { stroke, .. } => (stroke.width, stroke.color),
            other => panic!("{other:?}"),
        }).collect::<Vec<_>>();
        for mode in [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort] {
            let bare = strokes(leg_shapes(a, b, mode, 3.0, Color32::RED, 0.0));
            let ringed = strokes(leg_shapes(a, b, mode, 3.0, Color32::RED, 5.0));
            assert!(bare.iter().all(|s| s.1 == Color32::RED), "{mode:?}");
            let (under, over) = ringed.split_at(ringed.len() - bare.len());
            assert_eq!(over, &bare[..], "{mode:?}");
            assert_eq!(under.len(), bare.len(), "{mode:?}");
            assert!(under.iter().zip(&bare).all(|(u, o)| u.1 == Color32::BLACK && u.0 == o.0 + 5.0), "{mode:?}");
        }
    }
}
