//! The launcher's shared widgets: the small drawn marks (star, chevron, cross), the scroll bar, a tab, a filter
//! button, the hover button, the tooltip, the menu, a fitted name, the action row, the picture well, and the help
//! overlay. Every page builds from these. Sizes are at u = 1 and scale with the frame's unit; rectangles are in the
//! window's points. Widgets that take input read the frame's actions (pad and keys, as the page gathers them) and
//! the mouse, so each works by pad, keyboard and mouse alike.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{self, Align, Color32, CursorIcon, Id, LayerId, Order, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2};

use super::draw::{Cx, Ink};
use super::focus::{Action, Dir};
use super::input::binding;
use super::ops_layout::page_grid;
use super::prompts::{self, Glyphs, Set};
use super::tokens::{ACCENT, BODY, DIM, HOVER, LINE, MENU_EDGE, ON_ACCENT, PANEL, RADIUS, RAISED, SELECTED, SPACE, TEXT};
use crate::datapath::DataPath;
use crate::shell::tables::Tables;

/// A star's inner points, as a share of its radius
const STAR_INNER: f32 = 0.45;
/// A chevron: its half width, its top above the point given, its tip below it
const CHEVRON_HALF: f32 = 4.0;
const CHEVRON_TOP: f32 = 2.0;
const CHEVRON_TIP: f32 = 3.0;
/// The scroll bar: its track's corners and the thumb's least height (the track is 6u wide, beside the list)
const TRACK_RADIUS: f32 = 3.0;
const THUMB_MIN: f32 = 12.0;
/// What one unit of the right stick (or one Page key) scrolls, in units: the pages' step
const SCROLL_STEP: f32 = 30.0;
/// A tab: its label's and count's margin, its lit foot, its label's and count's listed sizes
const TAB_PAD: f32 = 16.0;
const TAB_FOOT: f32 = 4.0;
const TAB_LABEL: u32 = 16;
const TAB_COUNT: u32 = 12;
/// A filter button: the star's centre and radius, the label after it and its size, a menu's text margin and size,
/// the chevron's distance from the right end
const FILTER_STAR_X: f32 = 18.0;
const FILTER_STAR_R: f32 = 7.0;
const FILTER_STAR_LABEL: f32 = 32.0;
const FILTER_STAR_TEXT: u32 = 12;
const FILTER_TEXT_X: f32 = 12.0;
const FILTER_TEXT: f32 = 14.0;
const FILTER_CHEVRON: f32 = 16.0;
/// The hover button: its height, its inset from the tile's sides and foot, the prompt's place, the gap to the label
/// and the label's size
const HOVER_H: f32 = 34.0;
const HOVER_INSET: f32 = 6.0;
const HOVER_FOOT: f32 = 4.0;
const HOVER_KEY_X: f32 = 8.0;
const HOVER_KEY_Y: f32 = 6.0;
const HOVER_GAP: f32 = 10.0;
const HOVER_TEXT: u32 = 12;
/// The tooltip: its fill, padding, row height and text size
const TIP_FILL: Color32 = Color32::from_rgb(10, 12, 14);
const TIP_PAD: f32 = 10.0;
const TIP_ROW: f32 = 20.0;
const TIP_TEXT: f32 = 13.0;
/// The menu: its padding top and foot, its rows, the highlight's inset, the label's margin and size, the prompt's
/// place
const MENU_PAD: f32 = 4.0;
const MENU_ROW: f32 = 30.0;
const MENU_HI_INSET: f32 = 3.0;
const MENU_TEXT_X: f32 = 14.0;
const MENU_TEXT: f32 = 14.0;
const MENU_KEY_Y: f32 = 4.0;
/// A fitted name's listed size
const NAME_TEXT: u32 = 10;
/// The action row: the primary's side margins, the gap from its prompt to its words, its words' size, the prompts'
/// place; a secondary's prompt-to-label gap, the space after it, the gap beside the primary, its label's size
const PRIMARY_PAD: f32 = 24.0;
const PRIMARY_GAP: f32 = 12.0;
const PRIMARY_TEXT: u32 = 16;
const SECONDARY_GAP: f32 = 8.0;
const SECONDARY_SPACE: f32 = 32.0;
const BESIDE_PRIMARY: f32 = 8.0;
const SECONDARY_TEXT: f32 = 15.0;
/// The help overlay: its title's and lines' sizes
const HELP_TITLE: u32 = 18;
const HELP_TEXT: f32 = 16.0;
/// The weights of red, green and blue in a grey of the same lightness
const LUMA: [f32; 3] = [0.299, 0.587, 0.114];

/// A frame's drawing on a layer of its own over the page (a menu, a tooltip, the help)
fn over(ink: &Ink, order: Order, id: Id) -> Cx {
    let cx = ink.cx;
    Cx { ctx: cx.ctx.clone(), p: cx.ctx.layer_painter(LayerId::new(order, id)), u: cx.u, origin: cx.origin }
}

/// Runs `f` on an area of its own over the page at `rect` (a menu, the help): `rect` takes the pointer first, so
/// the page's widgets under it are neither lit nor clicked, whichever was registered first. `f` draws with the
/// area's Ink and registers its own widgets on the area's Ui. The area is told its place and size before it shows,
/// so it is drawn, and takes the pointer from the next frame, the first time it shows; it does not fade in
pub fn overlay<R>(ink: &Ink, ui: &egui::Ui, id: Id, rect: Rect, f: impl FnOnce(&mut egui::Ui, &Ink) -> R) -> R {
    let ctx = ui.ctx();
    if egui::AreaState::load(ctx, id).and_then(|s| s.size) != Some(rect.size()) {
        let state = egui::AreaState { pivot_pos: Some(rect.min), pivot: egui::Align2::LEFT_TOP, size: Some(rect.size()), interactable: true, last_became_visible_at: None };
        ctx.memory_mut(|m| m.areas_mut().set_state(LayerId::new(Order::Foreground, id), state));
    }
    egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .constrain(false)
        .fade_in(false)
        .show(ui.ctx(), |aui| {
            aui.set_min_size(rect.size());
            let _ = aui.interact(rect, id.with("block"), Sense::click_and_drag());
            let cx = Cx { ctx: ink.cx.ctx.clone(), p: aui.painter().clone(), u: ink.cx.u, origin: ink.cx.origin };
            let ink = Ink { cx: &cx, face: ink.face };
            f(aui, &ink)
        })
        .inner
}

/// The wheel's movement this frame, up and down, taken so no other list or page scrolls with it
fn take_wheel(ui: &egui::Ui) -> f32 {
    ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
}

/// A rounded 1u outline
fn edge(ink: &Ink, r: Rect, colour: Color32) {
    let u = ink.cx.u;
    ink.cx.p.rect_stroke(r, RADIUS * u, Stroke::new(u.max(1.0), colour), StrokeKind::Inside);
}

// ---------------------------------------------------------------------------- marks

/// A drawn five-point star: filled ACCENT when on, a DIM outline when off. `r` in units
pub fn star(ink: &Ink, centre: Pos2, r: f32, on: bool) {
    let r = r * ink.cx.u;
    let pts: Vec<Pos2> = (0..10)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
            let rr = if i % 2 == 0 { r } else { r * STAR_INNER };
            Pos2::new(centre.x + rr * a.cos(), centre.y + rr * a.sin())
        })
        .collect();
    if on {
        // A star is not convex: a fan of triangles from its centre
        for i in 0..pts.len() {
            ink.cx.p.add(egui::Shape::convex_polygon(vec![centre, pts[i], pts[(i + 1) % pts.len()]], ACCENT, Stroke::NONE));
        }
    } else {
        ink.cx.p.add(egui::Shape::closed_line(pts, Stroke::new(ink.cx.u.max(1.0), DIM)));
    }
}

/// A small DIM chevron at `at`, pointing down (a menu that opens) or up
pub fn chevron(ink: &Ink, at: Pos2, down: bool) {
    let u = ink.cx.u;
    let (top, tip) = if down { (-CHEVRON_TOP, CHEVRON_TIP) } else { (CHEVRON_TOP, -CHEVRON_TIP) };
    let pts = vec![Pos2::new(at.x - CHEVRON_HALF * u, at.y + top * u), Pos2::new(at.x + CHEVRON_HALF * u, at.y + top * u), Pos2::new(at.x, at.y + tip * u)];
    ink.cx.p.add(egui::Shape::convex_polygon(pts, DIM, Stroke::NONE));
}

/// A drawn cross of two 2u TEXT lines, `size` units across
pub fn cross(ink: &Ink, centre: Pos2, size: f32) {
    let u = ink.cx.u;
    let h = size * u / 2.0;
    let s = Stroke::new((2.0 * u).max(1.0), TEXT);
    ink.cx.p.line_segment([centre + Vec2::new(-h, -h), centre + Vec2::new(h, h)], s);
    ink.cx.p.line_segment([centre + Vec2::new(-h, h), centre + Vec2::new(h, -h)], s);
}

// ---------------------------------------------------------------------------- the scroll bar

/// The thumb of a scroll bar on `track`: `shown` of `total` rows' height seen, `top` of them past the list's top
pub fn thumb_rect(track: Rect, shown: f32, total: f32, top: f32, u: f32) -> Rect {
    let h = track.height();
    let th = (h * (shown / total.max(1.0)).min(1.0)).max(THUMB_MIN * u).min(h);
    let max = (total - shown).max(0.0);
    let at = if max > 0.0 { (h - th) * (top / max).clamp(0.0, 1.0) } else { 0.0 };
    Rect::from_min_size(Pos2::new(track.left(), track.top() + at), Vec2::new(track.width(), th))
}

/// A list's scroll bar on `track` (6u wide, beside the list's right edge): `top` (how far the list is scrolled, in
/// points) moves with the wheel over the list, a drag of the thumb, and the right stick or the Page keys (`acts`).
/// Hidden, and `top` 0, when the rows fit (`total <= shown`). Whether it shows
#[allow(clippy::too_many_arguments)]
pub fn scrollbar(ink: &Ink, ui: &egui::Ui, id: Id, list: Rect, track: Rect, shown: f32, total: f32, top: &mut f32, acts: &[Action]) -> bool {
    let max = (total - shown).max(0.0);
    if max <= 0.0 {
        *top = 0.0;
        return false;
    }
    let u = ink.cx.u;
    for a in acts {
        if let Action::Scroll(v) = a {
            *top += v * SCROLL_STEP * u;
        }
    }
    // The wheel over the list (not over something drawn on top of it), used up so nothing else scrolls with it
    if ui.rect_contains_pointer(list) || ui.rect_contains_pointer(track) {
        *top -= take_wheel(ui);
    }
    *top = top.clamp(0.0, max);
    crate::launcher::mouse::scrolls(ui.ctx(), list, *top > 0.0, *top < max);
    // The thumb follows the pointer from where it was taken: its travel is the track less the thumb
    let thumb = thumb_rect(track, shown, total, *top, u);
    let resp = ui.interact(thumb, id.with("thumb"), Sense::drag());
    let start = id.with("drag-from");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(start, *top));
    }
    if resp.dragged() {
        let from: f32 = ui.data(|d| d.get_temp(start)).unwrap_or(*top);
        let (origin, now) = ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
        if let (Some(o), Some(p)) = (origin, now) {
            let travel = (track.height() - thumb.height()).max(1.0);
            *top = (from + (p.y - o.y) * max / travel).clamp(0.0, max);
        }
    }
    ink.round(track, TRACK_RADIUS, LINE);
    ink.round(thumb_rect(track, shown, total, *top, u), TRACK_RADIUS, BODY);
    true
}

// ---------------------------------------------------------------------------- tabs and buttons

/// How wide a tab must be to hold its words and its count between its margins
pub fn tab_need(ink: &Ink, label: &str, count: Option<usize>) -> f32 {
    let count = count.map_or(0.0, |n| ink.text_w(TAB_COUNT, &n.to_string()) + TAB_PAD * ink.cx.u);
    ink.text_w(TAB_LABEL, label) + count + 2.0 * TAB_PAD * ink.cx.u
}

/// A tab (48u in the pages' form): SELECTED when on with a 4u ACCENT foot, PANEL off; its label at the left, a DIM
/// count at the right. The pages switch tabs with LB / RB; a click reports here
pub fn tab(ink: &Ink, ui: &egui::Ui, id: Id, r: Rect, label: &str, count: Option<usize>, on: bool) -> Response {
    let u = ink.cx.u;
    let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ink.round(r, RADIUS, if on { SELECTED } else { PANEL });
    if on {
        ink.fill(Rect::from_min_max(Pos2::new(r.left(), r.bottom() - TAB_FOOT * u), r.max), ACCENT);
    } else if resp.hovered() {
        edge(ink, r, HOVER);
    }
    ink.say_in(TAB_LABEL, r, Align::Min, TAB_PAD * u, label, if on { TEXT } else { BODY });
    if let Some(n) = count {
        ink.say_in(TAB_COUNT, r, Align::Max, TAB_PAD * u, &n.to_string(), DIM);
    }
    resp
}

/// A filter-row control (32u): a label and a chevron when it opens a menu; the favourites chip carries a star
pub fn filter_btn(ink: &Ink, ui: &egui::Ui, id: Id, r: Rect, label: &str, star_chip: bool, menu: bool) -> Response {
    let u = ink.cx.u;
    let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ink.round(r, RADIUS, if star_chip { PANEL } else { RAISED });
    if star_chip {
        star(ink, Pos2::new(r.left() + FILTER_STAR_X * u, r.center().y), FILTER_STAR_R, true);
        // The label fits before the chip's end, its count kept
        let label = star_chip_label(label, r.width() - (FILTER_STAR_LABEL + FILTER_TEXT_X) * u, |t| ink.text_w(FILTER_STAR_TEXT, t));
        ink.say_in(FILTER_STAR_TEXT, r, Align::Min, FILTER_STAR_LABEL * u, &label, BODY);
    } else {
        // The label fits before the chevron (and its room) and ends in two dots when cut
        let end = if menu { (FILTER_CHEVRON + 2.0 * CHEVRON_HALF) * u } else { FILTER_TEXT_X * u };
        let label = body_fit(ink, FILTER_TEXT, label, r.width() - FILTER_TEXT_X * u - end);
        let g = ink.body_galley(FILTER_TEXT, &label, BODY, f32::INFINITY);
        let h = g.size().y;
        ink.cx.p.galley(Pos2::new(r.left() + FILTER_TEXT_X * u, r.center().y - h / 2.0), g, BODY);
        if menu {
            chevron(ink, Pos2::new(r.right() - FILTER_CHEVRON * u, r.center().y), true);
        }
    }
    if resp.hovered() {
        edge(ink, r, HOVER);
    }
    resp
}

/// The one hover button, at the foot of `tile` inside it: a RAISED 34u bar with the action's prompt and a label.
/// The page shows it on the tile under the mouse or the focus; the action's own button does the same
#[allow(clippy::too_many_arguments)]
pub fn hover_button(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, id: Id, tile: Rect, label: &str, act: Action) -> Response {
    let u = ink.cx.u;
    let bar = Rect::from_min_size(
        Pos2::new(tile.left() + HOVER_INSET * u, tile.bottom() - (HOVER_H + HOVER_FOOT) * u),
        Vec2::new(tile.width() - 2.0 * HOVER_INSET * u, HOVER_H * u),
    );
    let resp = ui.interact(bar, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ink.round(bar, RADIUS, RAISED);
    let kw = prompts::draw(ink, g, set, Pos2::new(bar.left() + HOVER_KEY_X * u, bar.top() + HOVER_KEY_Y * u), act, binding(act).label, false);
    let gap = if kw > 0.0 { HOVER_GAP * u } else { 0.0 };
    ink.say_in(HOVER_TEXT, bar, Align::Min, HOVER_KEY_X * u + kw + gap, label, TEXT);
    resp
}

// ---------------------------------------------------------------------------- tooltips and names

/// The one tooltip at `at` (its top left), moved to stay inside the window: data lines (a label and its value) in
/// TEXT, then body lines in BODY, last the DIM line of what the mouse does. A line wider than the window wraps; the box
/// is measured on the wrapped rows. Its rectangle
pub fn tooltip(ink: &Ink, at: Pos2, lines: &[(String, String)], body: &[String], mouse: Option<&str>) -> Rect {
    let cx = over(ink, Order::Tooltip, Id::unique("launcher-tooltip"));
    let ink = Ink { cx: &cx, face: ink.face };
    let u = cx.u;
    let screen = cx.ctx.content_rect();
    // No wider than the window: a line longer than that wraps, and the box is measured on the wrapped rows
    let inner = (screen.width() - 2.0 * TIP_PAD * u).max(1.0);
    let galley = |t: &str, colour: Color32, wrap: f32| ink.body_galley(TIP_TEXT, t, colour, wrap);
    // Each entry: its left text wrapped to the room its right value leaves, the right value, the left's colour
    let mut rows: Vec<(std::sync::Arc<egui::Galley>, Option<std::sync::Arc<egui::Galley>>)> = Vec::new();
    for (a, b) in lines {
        let right = (!b.is_empty()).then(|| galley(b, TEXT, f32::INFINITY));
        let room = right.as_ref().map_or(inner, |g| (inner - TIP_PAD * u - g.size().x).max(1.0));
        rows.push((galley(a, TEXT, room), right));
    }
    for t in body {
        rows.push((galley(t, BODY, inner), None));
    }
    if let Some(m) = mouse {
        rows.push((galley(m, DIM, inner), None));
    }
    let w = rows.iter().map(|(l, r)| l.size().x + r.as_ref().map_or(0.0, |g| TIP_PAD * u + g.size().x)).fold(0.0, f32::max) + 2.0 * TIP_PAD * u;
    let count: usize = rows.iter().map(|(l, _)| l.rows.len().max(1)).sum();
    let h = (2.0 * TIP_PAD + TIP_ROW * count as f32) * u;
    let x = at.x.min(screen.right() - w).max(screen.left());
    let y = at.y.min(screen.bottom() - h).max(screen.top());
    let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
    cx.p.rect_filled(r, RADIUS * u, TIP_FILL);
    edge(&ink, r, MENU_EDGE);
    let mut row = 0.0;
    for (left, right) in rows {
        let top = r.top() + (TIP_PAD + row) * u;
        let n = left.rows.len().max(1);
        cx.p.galley(Pos2::new(r.left() + TIP_PAD * u, top), left, TEXT);
        if let Some(g) = right {
            cx.p.galley(Pos2::new(r.right() - TIP_PAD * u - g.size().x, top), g, TEXT);
        }
        row += TIP_ROW * n as f32;
    }
    r
}

/// A line of body text at `size` fitted to `w`: whole while it fits, else cut and ended with two dots
/// A star chip's label (`FAVORITES  12`) fitted to `room` by `w`: whole while it fits, else its word cut and ended in
/// two dots before the count, the count alone when the word has no room
pub fn star_chip_label(label: &str, room: f32, w: impl Fn(&str) -> f32) -> String {
    if w(label) <= room {
        return label.to_string();
    }
    let (word, count) = match label.rsplit_once("  ") {
        Some((word, count)) => (word, format!("  {count}")),
        None => (label, String::new()),
    };
    let cut = super::ops_layout::fit(word, room - w(&format!("..{count}")), &w);
    if cut.is_empty() {
        return count.trim_start().to_string();
    }
    format!("{cut}..{count}")
}

pub fn body_fit(ink: &Ink, size: f32, text: &str, w: f32) -> String {
    let width = |t: &str| ink.body_galley(size, t, BODY, f32::INFINITY).size().x;
    if width(text) <= w {
        return text.to_string();
    }
    format!("{}..", super::ops_layout::fit(text, w, |t| width(&format!("{t}.."))))
}

/// A name fitted to `w` in the 10-size label font: whole while it fits, else cut and ended with two dots. The text
/// and whether it was cut (a cut name shows its whole text as a tip: `name_tip`)
pub fn name_fit(ink: &Ink, name: &str, w: f32) -> (String, bool) {
    if ink.text_w(NAME_TEXT, name) <= w {
        return (name.to_string(), false);
    }
    let cut = super::ops_layout::fit(name, w, |t| ink.text_w(NAME_TEXT, &format!("{t}..")));
    (format!("{cut}.."), true)
}

/// The whole text of a cut name as a tooltip, just below its place, while the mouse is over it or it has the focus
pub fn name_tip(ink: &Ink, resp: &Response, focused: bool, full: &str) {
    if resp.hovered() || focused {
        tooltip(ink, Pos2::new(resp.rect.left(), resp.rect.bottom() + ink.cx.u), &[(full.to_string(), String::new())], &[], None);
    }
}

// ---------------------------------------------------------------------------- the menu

/// A menu's line: its words, the action whose prompt it shows at the right (its button picks it), and whether it
/// can be picked
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub act: Option<Action>,
    pub enabled: bool,
}

/// The rectangle of a menu's row `n`
pub fn menu_row(at: Pos2, w: f32, n: usize, u: f32) -> Rect {
    Rect::from_min_size(Pos2::new(at.x, at.y + (MENU_PAD + MENU_ROW * n as f32) * u), Vec2::new(w, MENU_ROW * u))
}

/// The next row that can be picked from `from`, down or up; `from` when there is none
fn next_enabled(items: &[MenuItem], from: usize, down: bool) -> usize {
    let mut n = from;
    loop {
        n = if down {
            n + 1
        } else {
            match n.checked_sub(1) {
                Some(m) => m,
                None => return from,
            }
        };
        match items.get(n) {
            Some(it) if it.enabled => return n,
            Some(_) => {}
            None => return from,
        }
    }
}

/// The one menu at `at`, `w` wide: RAISED with a MENU_EDGE outline, 30u rows, the highlight SELECTED, each row's
/// prompt at the right. The pad and the arrows move the highlight over the rows that can be picked, A (Enter) picks,
/// an item's own button picks it, B (Esc) or a press outside closes it; the mouse lights and picks a row. The row
/// picked, if any; `open` turns false when it closes, by a pick or not
#[allow(clippy::too_many_arguments)]
pub fn menu(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, id: Id, at: Pos2, w: f32, items: &[MenuItem], acts: &[Action], open: &mut bool) -> Option<usize> {
    let u = ink.cx.u;
    let hi_id = id.with("highlight");
    let first = items.iter().position(|it| it.enabled).unwrap_or(0);
    let mut hi: usize = ui.data(|d| d.get_temp(hi_id)).unwrap_or(first).min(items.len().saturating_sub(1));
    let rect = Rect::from_min_size(at, Vec2::new(w, (2.0 * MENU_PAD + MENU_ROW * items.len() as f32) * u));
    let mut picked = None;
    let mut closed = false;
    for a in acts {
        match a {
            Action::Move(Dir::Up) => hi = next_enabled(items, hi, false),
            Action::Move(Dir::Down) => hi = next_enabled(items, hi, true),
            Action::Confirm => {
                if items.get(hi).is_some_and(|it| it.enabled) {
                    picked = Some(hi);
                    break;
                }
            }
            Action::Back => {
                closed = true;
                break;
            }
            other => {
                if let Some(n) = items.iter().position(|it| it.enabled && it.act == Some(*other)) {
                    picked = Some(n);
                    break;
                }
            }
        }
    }
    let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !rect.contains(p)));
    // Closed by the pad, the keys or a press outside: no layer this frame, so it takes nothing from the page next
    if picked.is_some() || closed || outside {
        *open = false;
        ui.data_mut(|d| d.remove::<usize>(hi_id));
        return picked;
    }
    // The mouse takes the highlight only when it moves: a pointer left parked over a row does not undo the pad's or the
    // arrows' move
    let pointer_moved = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_))));
    let picked = overlay(ink, ui, id, rect, |aui, ink| {
        for (n, it) in items.iter().enumerate() {
            let resp = aui.interact(menu_row(at, w, n, u), id.with(("row", n)), Sense::click());
            if it.enabled && resp.hovered() && pointer_moved {
                hi = n;
            }
            if it.enabled && resp.clicked() && picked.is_none() {
                picked = Some(n);
            }
        }
        // Closed by a pick, B or a press outside: not drawn
        if picked.is_some() || closed || outside {
            return picked;
        }
        let cx = ink.cx;
        cx.p.rect_filled(rect, RADIUS * u, RAISED);
        edge(ink, rect, MENU_EDGE);
        for (n, it) in items.iter().enumerate() {
            let row = menu_row(at, w, n, u);
            if n == hi && it.enabled {
                cx.p.rect_filled(row.shrink2(Vec2::new(MENU_HI_INSET * u, 0.0)), RADIUS * u, SELECTED);
            }
            let colour = if it.enabled { TEXT } else { DIM };
            // The words fit the row, left of the row's prompt
            let kw = it.act.map_or(0.0, |a| prompts::width(ink, g, set, a, binding(a).label) + MENU_TEXT_X * u);
            // A note after a tab: DIM at the row's right (a row with a prompt has no note)
            let (word, note) = it.label.split_once('\t').filter(|_| it.act.is_none()).unwrap_or((&it.label, ""));
            let nw = if note.is_empty() { 0.0 } else {
                let ng = ink.body_galley(MENU_TEXT, note, DIM, f32::INFINITY);
                let nh = ng.size().y;
                let nw = ng.size().x;
                cx.p.galley(Pos2::new(row.right() - MENU_TEXT_X * u - nw, row.center().y - nh / 2.0), ng, DIM);
                nw + MENU_TEXT_X * u
            };
            let word = &it.act.map_or_else(|| word.to_string(), |a| prompts::held_words(set, a, word));
            let label = body_fit(ink, MENU_TEXT, word, row.width() - 2.0 * MENU_TEXT_X * u - kw - nw);
            let gl = ink.body_galley(MENU_TEXT, &label, colour, f32::INFINITY);
            let h = gl.size().y;
            cx.p.galley(Pos2::new(row.left() + MENU_TEXT_X * u, row.center().y - h / 2.0), gl, colour);
            if let Some(a) = it.act {
                let label = binding(a).label;
                let kw = prompts::width(ink, g, set, a, label);
                prompts::draw(ink, g, set, Pos2::new(row.right() - MENU_TEXT_X * u - kw, row.top() + MENU_KEY_Y * u), a, label, false);
            }
        }
        None
    });
    if picked.is_some() || closed || outside {
        *open = false;
        ui.data_mut(|d| d.remove::<usize>(hi_id));
        return picked;
    }
    ui.data_mut(|d| d.insert_temp(hi_id, hi));
    None
}

// ---------------------------------------------------------------------------- the action row

/// One item of an action row as laid out: its action, its words, where it is, whether it is the primary and whether
/// it can be used
#[derive(Clone, Debug, PartialEq)]
pub struct RowItem {
    pub act: Action,
    pub label: String,
    pub rect: Rect,
    pub primary: bool,
    pub on: bool,
}

/// The items of an action row in `row`, left to right: the tertiary at the left end, the secondaries (prompt and
/// label, no slab) grouped beside the primary, the one primary at the right end sized to its words
pub fn row_items(ink: &Ink, g: &mut Glyphs, set: Set, row: Rect, tertiary: Option<(Action, &str)>, secondaries: &[(Action, &str)], primary: Option<(Action, &str, bool)>) -> Vec<RowItem> {
    let u = ink.cx.u;
    let key_w = |g: &mut Glyphs, a: Action| row_keys(ink, g, set, Pos2::ZERO, a, false, false);
    let small = |g: &mut Glyphs, a: Action, t: &str| {
        let kw = key_w(g, a);
        kw + if kw > 0.0 { SECONDARY_GAP * u } else { 0.0 } + ink.body_galley(SECONDARY_TEXT, &prompts::held_words(set, a, t), BODY, f32::INFINITY).size().x
    };
    let item = |act: Action, label: &str, x: f32, w: f32, primary: bool, on: bool| RowItem {
        act,
        label: prompts::held_words(set, act, label),
        rect: Rect::from_min_size(Pos2::new(x, row.top()), Vec2::new(w, row.height())),
        primary,
        on,
    };
    let mut out = Vec::new();
    if let Some((a, t)) = tertiary {
        let w = small(g, a, t);
        out.push(item(a, t, row.left(), w, false, true));
    }
    let pw = primary.map(|(a, t, _)| (2.0 * PRIMARY_PAD + PRIMARY_GAP) * u + key_w(g, a) + ink.text_w(PRIMARY_TEXT, t)).unwrap_or(0.0);
    let widths: Vec<f32> = secondaries.iter().map(|&(a, t)| small(g, a, t)).collect();
    let total: f32 = widths.iter().map(|w| w + SECONDARY_SPACE * u).sum();
    let mut x = row.right() - pw - BESIDE_PRIMARY * u - total;
    for (&(a, t), w) in secondaries.iter().zip(widths) {
        out.push(item(a, t, x, w, false, true));
        x += w + SECONDARY_SPACE * u;
    }
    if let Some((a, t, on)) = primary {
        out.push(item(a, t, row.right() - pw, pw, true, on));
    }
    out
}

/// The page's action row in `row`: draws the items and gives the action of the one used. The pad and the arrows
/// move `focus` (an item, None when the row has no focus) left and right, A (Enter) uses it, B (Esc) and Up leave the
/// row (`focus` None); a click uses an item. A greyed primary does nothing. The page puts the focus into the row, and
/// handles the items' own buttons itself
#[allow(clippy::too_many_arguments)]
pub fn action_row(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, id: Id, row: Rect, tertiary: Option<(Action, &str)>, secondaries: &[(Action, &str)], primary: Option<(Action, &str, bool)>, acts: &[Action], focus: &mut Option<usize>) -> Option<Action> {
    action_row_keyed(ink, g, set, ui, id, row, tertiary, secondaries, primary, acts, focus, true)
}

/// As `action_row`; with `primary_key` off the primary shows no key, for when its button does something else
#[allow(clippy::too_many_arguments)]
pub fn action_row_keyed(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, id: Id, row: Rect, tertiary: Option<(Action, &str)>, secondaries: &[(Action, &str)], primary: Option<(Action, &str, bool)>, acts: &[Action], focus: &mut Option<usize>, primary_key: bool) -> Option<Action> {
    let u = ink.cx.u;
    let items = row_items(ink, g, set, row, tertiary, secondaries, primary);
    if items.is_empty() {
        *focus = None;
        return None;
    }
    let mut out = None;
    for a in acts {
        let Some(f) = focus.as_mut() else { break };
        *f = (*f).min(items.len() - 1);
        match a {
            Action::Move(Dir::Left) => *f = f.saturating_sub(1),
            Action::Move(Dir::Right) => *f = (*f + 1).min(items.len() - 1),
            Action::Confirm if items[*f].on => out = Some(items[*f].act),
            // B and Up leave the row: the page's ring is back where it was
            Action::Back | Action::Move(Dir::Up) => *focus = None,
            _ => {}
        }
    }
    for (k, it) in items.iter().enumerate() {
        let resp = ui.interact(it.rect, row_item_id(id, k), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() && it.on {
            out = Some(it.act);
        }
        if it.primary {
            ink.round(it.rect, RADIUS, if it.on { ACCENT } else { RAISED });
            let kw = if primary_key { row_keys(ink, g, set, Pos2::new(it.rect.left() + PRIMARY_PAD * u, key_top(it.rect, u)), it.act, it.on, true) + PRIMARY_GAP * u } else { 0.0 };
            ink.say_in(PRIMARY_TEXT, it.rect, Align::Min, PRIMARY_PAD * u + kw, &it.label, if it.on { ON_ACCENT } else { DIM });
        } else {
            let kw = row_keys(ink, g, set, Pos2::new(it.rect.left(), key_top(it.rect, u)), it.act, false, true);
            let x = it.rect.left() + kw + if kw > 0.0 { SECONDARY_GAP * u } else { 0.0 };
            let gl = ink.body_galley(SECONDARY_TEXT, &it.label, BODY, f32::INFINITY);
            let h = gl.size().y;
            ink.cx.p.galley(Pos2::new(x, it.rect.center().y - h / 2.0), gl, BODY);
        }
        if resp.hovered() && it.on {
            edge(ink, it.rect, HOVER);
        }
    }
    if let Some(f) = *focus {
        ink.ring(items[f].rect);
    }
    out
}

/// The room between the two keys of a switch's prompt (LT RT), in units (prompts-sets.png [M])
const KEY_PAIR_GAP: f32 = 4.0;

/// An action row item's keys at `at`: its own, and RT after LT (the row's LT is the switch both triggers make); the
/// width used
fn row_keys(ink: &Ink, g: &mut Glyphs, set: Set, at: Pos2, act: Action, on_accent: bool, paint: bool) -> f32 {
    let u = ink.cx.u;
    let acts: &[Action] = if act == Action::LT { &[Action::LT, Action::RT] } else { std::slice::from_ref(&act) };
    let mut x = at.x;
    for (i, a) in acts.iter().enumerate() {
        if i > 0 {
            x += KEY_PAIR_GAP * u;
        }
        let at = Pos2::new(x, at.y);
        x += if paint { prompts::draw(ink, g, set, at, *a, binding(*a).label, on_accent) } else { prompts::width(ink, g, set, *a, binding(*a).label) };
    }
    x - at.x
}

/// The top of a prompt's key band in an action row's item: its key centred on the item, whatever the row's height
pub fn key_top(item: Rect, u: f32) -> f32 {
    item.center().y - prompts::KEYCAP_H * u / 2.0
}

/// The id of an action row's item `k`
pub fn row_item_id(id: Id, k: usize) -> Id {
    id.with(k)
}

// ---------------------------------------------------------------------------- the picture well

/// How a well's picture is filtered
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Linear,
}

/// Where a picture of `size` pixels goes in the well `r` at `ppp` screen pixels a point: the largest whole multiple
/// of its pixels that fits, nearest, from 2x up; below that it fills the well, linear. Centred
pub fn well_fit(size: Vec2, r: Rect, ppp: f32) -> (Rect, Filter) {
    let fit = (r.width() * ppp / size.x).min(r.height() * ppp / size.y);
    let whole = fit.floor();
    let (scale, filter) = if whole >= 2.0 { (whole, Filter::Nearest) } else { (fit, Filter::Linear) };
    (Rect::from_center_size(r.center(), size * scale / ppp), filter)
}

/// A picture for wells: its pixels, and its textures as they are first asked for (by filter and grey strength)
pub struct WellPicture {
    name: String,
    image: Arc<egui::ColorImage>,
    made: RefCell<HashMap<(Filter, u8), egui::TextureHandle>>,
}

impl WellPicture {
    pub fn new(name: &str, image: egui::ColorImage) -> WellPicture {
        WellPicture { name: name.to_string(), image: Arc::new(image), made: RefCell::default() }
    }

    /// Its size in pixels
    pub fn size(&self) -> Vec2 {
        let [w, h] = self.image.resolution();
        Vec2::new(w as f32, h as f32)
    }

    /// Its pixels, greyed at `grey`'s strength (1: all grey)
    pub fn image_for(&self, grey: Option<f32>) -> egui::ColorImage {
        let mut img = (*self.image).clone();
        if let Some(s) = grey {
            let s = s.clamp(0.0, 1.0);
            for p in img.pixels_mut() {
                let [r, g, b, a] = p.to_array();
                let l = LUMA[0] * r as f32 + LUMA[1] * g as f32 + LUMA[2] * b as f32;
                let mix = |c: u8| (c as f32 + (l - c as f32) * s).round().clamp(0.0, 255.0) as u8;
                *p = Color32::from_rgba_premultiplied(mix(r), mix(g), mix(b), a);
            }
        }
        img
    }

    fn texture(&self, ctx: &egui::Context, filter: Filter, grey: Option<f32>) -> egui::TextureHandle {
        let strength = grey.map_or(0, |s| (s.clamp(0.0, 1.0) * 255.0).round() as u8);
        let key = (filter, strength);
        if let Some(t) = self.made.borrow().get(&key) {
            return t.clone();
        }
        let options = match filter {
            Filter::Nearest => egui::TextureOptions::NEAREST,
            Filter::Linear => egui::TextureOptions::LINEAR,
        };
        let tex = ctx.load_texture(format!("well:{}:{filter:?}:{strength}", self.name), self.image_for(grey.filter(|_| strength > 0)), options);
        self.made.borrow_mut().insert(key, tex.clone());
        tex
    }
}

/// The game's picture in a black well: at the largest whole multiple that fits, nearest, linear only below 2x,
/// centred, the rest black. `grey` draws it greyed at that strength (a locked level)
pub fn well(ink: &Ink, pic: &WellPicture, r: Rect, grey: Option<f32>) {
    ink.fill(r, Color32::BLACK);
    well_faded(ink, pic, r, grey, 1.0);
}

/// `well`'s picture alone, `alpha` of it over what the well holds already (a picture fading in over the one before)
pub fn well_faded(ink: &Ink, pic: &WellPicture, r: Rect, grey: Option<f32>, alpha: f32) {
    let cx = ink.cx;
    let (at, filter) = well_fit(pic.size(), r, cx.ctx.pixels_per_point());
    let tex = pic.texture(&cx.ctx, filter, grey);
    let tint = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    cx.p.with_clip_rect(r).image(tex.id(), at, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
}

// ---------------------------------------------------------------------------- the help overlay

/// A page's help: its help file's lines, word-wrapped into rows, over the page; scrolled a row at a time by the pad,
/// the arrows, the wheel and the Page keys; closed by B, Esc or its EXIT
pub struct HelpOverlay {
    /// The page's name over the text (the page sets it; none by default)
    pub title: String,
    pub lines: Vec<String>,
    /// The first row shown (a row of the lines as they wrap)
    pub top: usize,
    /// The EXIT button's words, from the string table
    pub exit: String,
    /// Scrolling not yet a whole row
    part: f32,
    /// The rows the lines wrapped into, and how many lines the last frame drew
    rows: usize,
    drawn: usize,
}

/// The letters of bytes 0x80 to 0x9F in the Windows-1252 code page the game's text files are written in (the five
/// it leaves unused stay their own control code); every other byte is the letter of its own number
const CP1252_HIGH: &str = "\u{20AC}\u{81}\u{201A}\u{192}\u{201E}\u{2026}\u{2020}\u{2021}\u{2C6}\u{2030}\u{160}\u{2039}\u{152}\u{8D}\u{17D}\u{8F}\u{90}\u{2018}\u{2019}\u{201C}\u{201D}\u{2022}\u{2013}\u{2014}\u{2DC}\u{2122}\u{161}\u{203A}\u{153}\u{9D}\u{17E}\u{178}";

/// A Windows-1252 text as letters
fn cp1252(bytes: &[u8]) -> String {
    let high: Vec<char> = CP1252_HIGH.chars().collect();
    bytes.iter().map(|&b| (b as usize).checked_sub(0x80).and_then(|i| high.get(i).copied()).unwrap_or(b as char)).collect()
}

impl HelpOverlay {
    /// The help file `file` of a page: found in the language's interface text folder, else as a plain path (in the
    /// data folders, then in the install's own folder, as a mod's `mods\<name>\ModsContents.txt`). A file that is
    /// not there gives the string table's no-help line
    pub fn open(dp: &DataPath, file: &str) -> HelpOverlay {
        let tables = Tables::load_filled(dp);
        let localized = format!("text/interface/{}/{file}", crate::langpath::folder());
        let found = dp.find(&localized).or_else(|| dp.find(file)).or_else(|| crate::util::find_path(&dp.root, file).filter(|p| p.is_file())).and_then(|p| std::fs::read(p).ok());
        let lines = match found {
            Some(bytes) => cp1252(&bytes).lines().map(str::to_string).collect(),
            None => vec![tables.text("HELP_NO_HELP_AVAILABLE")],
        };
        HelpOverlay { title: String::new(), lines, top: 0, exit: tables.text("HELP_EXIT"), part: 0.0, rows: 0, drawn: 0 }
    }

    /// The panel it is drawn in: the pages' content band
    fn panel(ink: &Ink) -> Rect {
        let size = ink.cx.ctx.content_rect().size();
        ink.cx.rect(&page_grid([size.x, size.y]).content)
    }

    /// Where its EXIT button is: at the panel's foot, right, sized to B's prompt and its words
    pub fn exit_rect(&self, ink: &Ink, g: &mut Glyphs, set: Set) -> Rect {
        let u = ink.cx.u;
        let panel = Self::panel(ink);
        let kw = prompts::width(ink, g, set, Action::Back, binding(Action::Back).label);
        let gap = if kw > 0.0 { PRIMARY_GAP * u } else { 0.0 };
        let w = kw + gap + ink.text_w(PRIMARY_TEXT, &self.exit) + 2.0 * PRIMARY_PAD * u;
        let h = SPACE[4] * u;
        Rect::from_min_size(Pos2::new(panel.right() - SPACE[2] * u - w, panel.bottom() - SPACE[2] * u - h), Vec2::new(w, h))
    }

    /// Draws it over the page, on a layer of its own that keeps the page's widgets from the mouse and the wheel, and
    /// takes the frame's actions. False when it closes
    pub fn show(&mut self, ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, acts: &[Action]) -> bool {
        let u = ink.cx.u;
        let id = Id::unique("launcher-help");
        let row_h = ink.body_galley(HELP_TEXT, "A", TEXT, f32::INFINITY).size().y.max(1.0);
        let mut moves: isize = 0;
        for a in acts {
            match a {
                Action::Back => return false,
                Action::Move(Dir::Up) => moves -= 1,
                Action::Move(Dir::Down) => moves += 1,
                Action::Scroll(v) => self.part += v * SCROLL_STEP * u / row_h,
                _ => {}
            }
        }
        let panel = Self::panel(ink);
        let exit = self.exit_rect(ink, g, set);
        overlay(ink, ui, id, panel, |aui, ink| {
            if aui.interact(exit, id.with("exit"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                return false;
            }
            if aui.rect_contains_pointer(panel) {
                self.part -= take_wheel(aui) / row_h;
            }
            let cx = ink.cx;
            let pad = SPACE[2] * u;
            let y = panel.top() + pad;
            let title_h = if self.title.is_empty() { 0.0 } else { ink.face.height(&cx.ctx, HELP_TITLE, u) + SPACE[1] * u };
            // The text's room, and every line wrapped to it: each row's place down the whole text
            let room = Rect::from_min_max(Pos2::new(panel.left() + pad, y + title_h), Pos2::new(panel.right() - pad, exit.top() - SPACE[1] * u));
            let galleys: Vec<_> = self.lines.iter().map(|l| ink.body_galley(HELP_TEXT, l, BODY, room.width())).collect();
            let mut tops = Vec::with_capacity(galleys.len());
            let mut rows: Vec<f32> = Vec::new();
            let mut at = 0.0;
            for gl in &galleys {
                tops.push(at);
                if gl.rows.is_empty() {
                    rows.push(at);
                }
                rows.extend(gl.rows.iter().map(|r| at + r.rect().top()));
                at += gl.size().y.max(row_h);
            }
            self.rows = rows.len();
            let whole = self.part.trunc();
            self.part -= whole;
            let last = rows.len().saturating_sub(1) as isize;
            self.top = (self.top as isize + moves + whole as isize).clamp(0, last) as usize;
            crate::launcher::mouse::scrolls(&cx.ctx, panel, self.top > 0, (self.top as isize) < last);
            // Drawn: the panel, the title, the text from the top row (a line taller than the room is cut), EXIT
            cx.p.rect_filled(panel, RADIUS * u, PANEL);
            edge(ink, panel, MENU_EDGE);
            if !self.title.is_empty() {
                ink.say(HELP_TITLE, Pos2::new(panel.left() + pad, y), Align::Min, &self.title, TEXT);
            }
            let shift = room.top() - rows.get(self.top).copied().unwrap_or(0.0);
            let clip = cx.p.with_clip_rect(room);
            self.drawn = 0;
            for (gl, top) in galleys.into_iter().zip(tops) {
                let r = Rect::from_min_size(Pos2::new(room.left(), top + shift), gl.size());
                if r.bottom() <= room.top() || r.top() >= room.bottom() {
                    continue;
                }
                clip.galley(r.min, gl, BODY);
                self.drawn += 1;
            }
            ink.round(exit, RADIUS, RAISED);
            let kw = prompts::draw(ink, g, set, Pos2::new(exit.left() + PRIMARY_PAD * u, key_top(exit, u)), Action::Back, binding(Action::Back).label, false);
            let gap = if kw > 0.0 { PRIMARY_GAP * u } else { 0.0 };
            ink.say_in(PRIMARY_TEXT, exit, Align::Min, PRIMARY_PAD * u + kw + gap, &self.exit, TEXT);
            true
        })
    }
}

// ---------------------------------------------------------------------------- the yes / no question

/// The size of a button of a panel's foot: its prompt and its word
pub fn button_size(ink: &Ink, g: &mut Glyphs, set: Set, act: Action, word: &str) -> Vec2 {
    let u = ink.cx.u;
    let kw = prompts::width(ink, g, set, act, binding(act).label);
    let gap = if kw > 0.0 { PRIMARY_GAP * u } else { 0.0 };
    Vec2::new(kw + gap + ink.text_w(PRIMARY_TEXT, word) + 2.0 * PRIMARY_PAD * u, SPACE[4] * u)
}

/// A button of a panel's foot at `r`: ACCENT when `primary`, else RAISED, outlined under the mouse
#[allow(clippy::too_many_arguments)]
pub fn draw_button(ink: &Ink, g: &mut Glyphs, set: Set, r: Rect, act: Action, word: &str, primary: bool, hovered: bool) {
    let u = ink.cx.u;
    ink.round(r, RADIUS, if primary { ACCENT } else { RAISED });
    let kw = prompts::draw(ink, g, set, Pos2::new(r.left() + PRIMARY_PAD * u, key_top(r, u)), act, binding(act).label, primary);
    let gap = if kw > 0.0 { PRIMARY_GAP * u } else { 0.0 };
    ink.say_in(PRIMARY_TEXT, r, Align::Min, PRIMARY_PAD * u + kw + gap, word, if primary { ON_ACCENT } else { TEXT });
    if hovered {
        edge(ink, r, HOVER);
    }
}

/// Where a yes / no question is drawn: its panel centred in the window, its words wrapped to the pages' content band, and
/// its YES and NO buttons at the panel's foot, right, sized to their prompts and words
pub fn yes_no_rects(ink: &Ink, g: &mut Glyphs, set: Set, text: &str, words: [&str; 2], no_by: Action) -> (Rect, Rect, Rect) {
    let u = ink.cx.u;
    let window = ink.cx.ctx.content_rect();
    let band = ink.cx.rect(&page_grid([window.width(), window.height()]).content);
    let pad = SPACE[2] * u;
    let (yes, no) = (button_size(ink, g, set, Action::Confirm, words[0]), button_size(ink, g, set, no_by, words[1]));
    let text = ink.body_galley(HELP_TEXT, text, TEXT, (band.width() - 2.0 * pad).max(u)).size();
    let w = text.x.max(yes.x + SPACE[1] * u + no.x) + 2.0 * pad;
    let panel = Rect::from_center_size(window.center(), Vec2::new(w, pad + text.y + pad + yes.y + pad));
    let no_r = Rect::from_min_size(Pos2::new(panel.right() - pad - no.x, panel.bottom() - pad - no.y), no);
    let yes_r = Rect::from_min_size(Pos2::new(no_r.left() - SPACE[1] * u - yes.x, no_r.top()), yes);
    (panel, yes_r, no_r)
}

/// A question over the page, answered yes or no: A (Enter) or a click on YES is yes, B (Esc) or a click on NO is no.
/// `words` are YES's and NO's words; `no_by` is NO's button, Back as a rule. Drawn on a layer of its own that keeps the mouse from the page under it. None while
/// it is unanswered
#[allow(clippy::too_many_arguments)]
pub fn yes_no(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, text: &str, words: [&str; 2], no_by: Action, acts: &[Action]) -> Option<bool> {
    yes_no_keyed(ink, g, set, ui, text, words, [Action::Confirm, no_by], None, acts)
}

/// As `yes_no`, with `by` the buttons' own keys; `lit` a ring on the button A presses (true: YES's), for a question
/// whose ring starts on NO
#[allow(clippy::too_many_arguments)]
pub fn yes_no_keyed(ink: &Ink, g: &mut Glyphs, set: Set, ui: &egui::Ui, text: &str, words: [&str; 2], by: [Action; 2], lit: Option<bool>, acts: &[Action]) -> Option<bool> {
    let [yes_by, no_by] = by;
    for a in acts {
        match a {
            a if *a == yes_by => return Some(true),
            a if *a == no_by => return Some(false),
            _ => {}
        }
    }
    let u = ink.cx.u;
    let (panel, yes, no) = yes_no_rects(ink, g, set, text, words, no_by);
    let id = Id::new("launcher-yes-no");
    overlay(ink, ui, id, panel, |aui, ink| {
        let y = aui.interact(yes, id.with("yes"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let n = aui.interact(no, id.with("no"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if y.clicked() {
            return Some(true);
        }
        if n.clicked() {
            return Some(false);
        }
        let pad = SPACE[2] * u;
        ink.cx.p.rect_filled(panel, RADIUS * u, PANEL);
        edge(ink, panel, MENU_EDGE);
        let gl = ink.body_galley(HELP_TEXT, text, TEXT, panel.width() - 2.0 * pad);
        ink.cx.p.galley(Pos2::new(panel.left() + pad, panel.top() + pad), gl, TEXT);
        for (r, act, word, primary, resp) in [(yes, yes_by, words[0], lit != Some(false), &y), (no, no_by, words[1], lit == Some(false), &n)] {
            draw_button(ink, g, set, r, act, word, primary, resp.hovered());
        }
        if let Some(lit) = lit {
            ink.ring(if lit { yes } else { no });
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datapath::DataPath;
    use crate::launcher::bitmap_text::Typeface;
    use crate::launcher::draw::Cx;
    use crate::launcher::focus::Dir;
    use crate::launcher::input::key_actions;
    use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton};

    const SCREEN: Vec2 = vec2(1920.0, 1080.0);

    /// One frame over `events`: `f` gets an Ink (no game font: egui's own) at u = 1 and the frame's Ui. Returns what
    /// `f` gave and how many shapes the frame painted
    fn frame<R>(ctx: &egui::Context, events: Vec<Event>, f: impl FnOnce(&Ink, &mut egui::Ui) -> R) -> (R, usize) {
        frame_at(ctx, SCREEN, events, f)
    }

    /// The same in a window of `size`
    fn frame_at<R>(ctx: &egui::Context, size: Vec2, events: Vec<Event>, f: impl FnOnce(&Ink, &mut egui::Ui) -> R) -> (R, usize) {
        let (out, shapes) = frame_shapes(ctx, size, events, f);
        (out, shapes.len())
    }

    /// Whether a frame painted a filled rectangle of `colour` over `r`
    fn painted(shapes: &[egui::epaint::ClippedShape], r: Rect, colour: Color32) -> bool {
        shapes.iter().any(|c| matches!(&c.shape, egui::Shape::Rect(s) if s.fill == colour && (s.rect.min - r.min).length() < 0.5 && (s.rect.max - r.max).length() < 0.5))
    }

    /// A frame's result and every shape it painted
    fn frame_shapes<R>(ctx: &egui::Context, size: Vec2, events: Vec<Event>, f: impl FnOnce(&Ink, &mut egui::Ui) -> R) -> (R, Vec<egui::epaint::ClippedShape>) {
        let dir = tempfile::tempdir().unwrap();
        let face = Typeface::new(DataPath::plain(dir.path()));
        let mut f = Some(f);
        let mut out = None;
        let input = egui::RawInput { events, focused: true, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
        let full = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            let cx = Cx { p: ctx.layer_painter(egui::LayerId::background()), ctx, u: 1.0, origin: Vec2::ZERO };
            let ink = Ink { cx: &cx, face: &face };
            out = Some((f.take().unwrap())(&ink, ui));
        });
        (out.unwrap(), full.shapes)
    }

    fn moved(p: Pos2) -> Event {
        Event::PointerMoved(p)
    }

    fn button(p: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    fn key(k: Key) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    /// A click at `p` over three frames (over it, down, up): what each frame's `f` gave
    fn click<R>(ctx: &egui::Context, p: Pos2, mut f: impl FnMut(&Ink, &mut egui::Ui) -> R) -> Vec<R> {
        [vec![moved(p)], vec![button(p, true)], vec![button(p, false)]].into_iter().map(|ev| frame(ctx, ev, |ink, ui| f(ink, ui)).0).collect()
    }

    /// Prompts with no pictures: every prompt is its text keycap
    fn glyphs() -> (tempfile::TempDir, Glyphs) {
        let dir = tempfile::tempdir().unwrap();
        let g = Glyphs::new(dir.path());
        (dir, g)
    }

    // ---------------------------------------------------------------- the well

    #[test]
    fn well_uses_the_largest_whole_multiple_and_nearest() {
        let pic = vec2(216.0, 162.0);
        let exact = Rect::from_min_size(pos2(10.0, 20.0), vec2(1512.0, 1134.0));
        assert_eq!(well_fit(pic, exact, 1.0), (exact, Filter::Nearest));
        // Room to spare: still 7x, centred, the rest black
        let roomy = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1200.0));
        let (r, f) = well_fit(pic, roomy, 1.0);
        assert_eq!(f, Filter::Nearest);
        assert_eq!(r.size(), vec2(1512.0, 1134.0));
        assert_eq!(r.center(), roomy.center());
        // Between 1x and 2x: linear, filling the well
        let small = Rect::from_min_size(Pos2::ZERO, vec2(300.0, 225.0));
        let (r, f) = well_fit(pic, small, 1.0);
        assert_eq!(f, Filter::Linear);
        assert!((r.width() - 300.0).abs() < 0.01 && (r.height() - 225.0).abs() < 0.01, "{r:?}");
        // The multiple is of screen pixels: at 2 pixels a point 756x567 points is 7x
        let (r, f) = well_fit(pic, Rect::from_min_size(Pos2::ZERO, vec2(756.0, 567.0)), 2.0);
        assert_eq!((r.size(), f), (vec2(756.0, 567.0), Filter::Nearest));
        // Smaller than the picture: linear, shrunk to fit
        let (r, f) = well_fit(pic, Rect::from_min_size(Pos2::ZERO, vec2(108.0, 200.0)), 1.0);
        assert_eq!(f, Filter::Linear);
        assert!((r.width() - 108.0).abs() < 0.01 && (r.height() - 81.0).abs() < 0.01, "{r:?}");
        // Drawn: a black well and the picture; greyed for a locked level
        let ctx = egui::Context::default();
        let img = egui::ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 0, 255, 255]);
        let pic = WellPicture::new("t", img);
        let grey = pic.image_for(Some(1.0));
        let [r0, g0, b0, _] = grey.pixels()[0].to_array();
        assert!(r0 == g0 && g0 == b0, "all grey at strength 1: {:?}", grey.pixels()[0]);
        let half = pic.image_for(Some(0.5));
        assert!(half.pixels()[0].r() > half.pixels()[0].g(), "half strength keeps some colour");
        let (_, n) = frame(&ctx, vec![], |ink, _| well(ink, &pic, exact, None));
        assert!(n >= 2, "the black well and the picture: {n}");
    }

    // ---------------------------------------------------------------- the scroll bar

    #[test]
    fn scrollbar_hides_when_rows_fit_and_wheel_moves_top() {
        let ctx = egui::Context::default();
        let list = Rect::from_min_size(pos2(100.0, 100.0), vec2(400.0, 400.0));
        let track = Rect::from_min_size(pos2(506.0, 100.0), vec2(6.0, 400.0));
        let id = egui::Id::unique("list");
        let (_, empty) = frame(&ctx, vec![], |_, _| ());
        let mut top = 0.0;
        let (shown, n) = frame(&ctx, vec![], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 300.0, &mut top, &[]));
        assert!(!shown, "the rows fit: no bar");
        assert_eq!(n, empty, "nothing drawn");
        // Longer than the list: the bar shows, the wheel over the list moves the top (pointer still, a few frames)
        let over = list.center();
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -120.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        let (shown, _) = frame(&ctx, vec![moved(over), wheel], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &[]));
        assert!(shown);
        for _ in 0..30 {
            frame(&ctx, vec![], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &[]));
        }
        assert!(top > 0.0 && top <= 800.0, "{top}");
        // The pad's right stick and the Page keys move it too, never past the ends
        let before = top;
        frame(&ctx, vec![], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &[Action::Scroll(1.0)]));
        assert!((top - (before + 30.0)).abs() < 0.01, "{before} {top}");
        let page_up = key_actions(&[key(Key::PageUp)]);
        frame(&ctx, vec![], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &page_up));
        assert!((top - before).abs() < 0.01);
        for _ in 0..100 {
            frame(&ctx, vec![], |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &[Action::Scroll(1.0)]));
        }
        assert_eq!(top, 800.0);
        // A drag of the thumb: its travel is the track less the thumb (a third of it), the top the rows past the list
        top = 0.0;
        let thumb = thumb_rect(track, 400.0, 1200.0, top, 1.0);
        assert!((thumb.height() - 400.0 / 3.0).abs() < 0.5, "{thumb:?}");
        let grab = thumb.center();
        for ev in [vec![moved(grab)], vec![button(grab, true)], vec![moved(grab + vec2(0.0, 40.0))], vec![moved(grab + vec2(0.0, 80.0))], vec![button(grab + vec2(0.0, 80.0), false)]] {
            frame(&ctx, ev, |ink, ui| scrollbar(ink, ui, id, list, track, 400.0, 1200.0, &mut top, &[]));
        }
        let want = 80.0 * 800.0 / (400.0 - thumb.height());
        assert!((top - want).abs() < 1.0, "{top} {want}");
    }

    // ---------------------------------------------------------------- the action row

    #[test]
    fn a_rows_lt_prompt_shows_lt_and_rt_as_the_switch_it_is() {
        // prompts-sets.png [M]: "LT RT Briefing / intel" (keyboard: "Z C")
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 48.0));
        for set in [Set::Xbox, Set::Keys] {
            let (w, want) = frame(&ctx, vec![], |ink, _| {
                let items = row_items(ink, &mut g, set, row, None, &[(Action::LT, "Briefing / intel")], None);
                let keys = prompts::width(ink, &mut g, set, Action::LT, "LT") + KEY_PAIR_GAP + prompts::width(ink, &mut g, set, Action::RT, "RT");
                (items[0].rect.width(), keys + SECONDARY_GAP + ink.body_galley(SECONDARY_TEXT, "Briefing / intel", BODY, f32::INFINITY).size().x)
            })
            .0;
            assert!((w - want).abs() < 0.01, "{set:?}: {w} {want}");
        }
    }

    #[test]
    fn a_rows_prompt_picture_is_centred_on_its_item_whatever_the_rows_height() {
        // gear-weapons-kit.png [M]: EQUIP's A sits inside the button, centred on its words' line
        for h in [36.0, 48.0, 56.0] {
            let item = Rect::from_min_size(pos2(100.0, 700.0), vec2(160.0, h));
            let top = key_top(item, 1.0);
            assert!((top + prompts::KEYCAP_H / 2.0 - item.center().y).abs() < 0.01, "height {h}: the key's middle at {} not {}", top + prompts::KEYCAP_H / 2.0, item.center().y);
        }
        let item = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 72.0));
        assert!((key_top(item, 1.5) - (36.0 - prompts::KEYCAP_H * 1.5 / 2.0)).abs() < 0.01, "the unit scales the key");
    }

    #[test]
    fn action_row_puts_the_primary_at_the_right_end_sized_to_its_words() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let row = Rect::from_min_size(pos2(392.0, 768.0), vec2(1496.0, 48.0));
        let secondaries = [(Action::Options, "Options"), (Action::X, "Stop voice")];
        let (items, want_w) = frame(&ctx, vec![], |ink, _| {
            let items = row_items(ink, &mut g, Set::Xbox, row, Some((Action::Back, "Back")), &secondaries, Some((Action::Confirm, "NEXT: OPERATORS", true)));
            let words = ink.text_w(16, "NEXT: OPERATORS") + prompts::width(ink, &mut g, Set::Xbox, Action::Confirm, "A") + 12.0;
            (items, words + 2.0 * 24.0)
        })
        .0;
        let primary = items.last().unwrap();
        assert_eq!(primary.act, Action::Confirm);
        assert!(primary.primary);
        assert_eq!(primary.rect.right(), row.right());
        assert!((primary.rect.width() - want_w).abs() < 0.01, "{} {want_w}", primary.rect.width());
        assert_eq!(primary.rect.height(), 48.0);
        // The tertiary at the left end; the secondaries grouped beside the primary, in order
        assert_eq!(items[0].act, Action::Back);
        assert_eq!(items[0].rect.left(), row.left());
        assert_eq!((items[1].act, items[2].act), (Action::Options, Action::X));
        assert!(items[1].rect.right() < items[2].rect.left());
        assert!(items[2].rect.right() <= primary.rect.left() - 8.0);
        assert!(items[0].rect.right() < items[1].rect.left());
    }

    #[test]
    fn action_row_items_take_pad_focus_and_a() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let row = Rect::from_min_size(pos2(392.0, 768.0), vec2(1496.0, 48.0));
        let secondaries = [(Action::Options, "Options"), (Action::X, "Stop voice")];
        let tertiary = Some((Action::Back, "Back"));
        let mut run = |ev: Vec<Event>, focus: &mut Option<usize>, acts: &[Action], on: bool| {
            frame(&ctx, ev, |ink, ui| action_row(ink, &mut g, Set::Xbox, ui, egui::Id::unique("row"), row, tertiary, &secondaries, Some((Action::Confirm, "NEXT", on)), acts, focus)).0
        };
        // No focus in the row: A is the page's own
        let mut focus = None;
        assert_eq!(run(vec![], &mut focus, &[Action::Confirm], true), None);
        // The pad: right along the row, A on the item
        let mut focus = Some(0);
        assert_eq!(run(vec![], &mut focus, &[Action::Move(Dir::Right), Action::Confirm], true), Some(Action::Options));
        assert_eq!(focus, Some(1));
        // The keyboard: the arrow and Enter
        let keys = key_actions(&[key(Key::ArrowRight), key(Key::Enter)]);
        assert_eq!(run(vec![], &mut focus, &keys, true), Some(Action::X));
        assert_eq!(focus, Some(2));
        // Never past the ends
        assert_eq!(run(vec![], &mut focus, &[Action::Move(Dir::Right), Action::Move(Dir::Right), Action::Move(Dir::Right)], true), None);
        assert_eq!(focus, Some(3));
        assert_eq!(run(vec![], &mut focus, &[Action::Confirm], true), Some(Action::Confirm));
        // A greyed primary does nothing
        assert_eq!(run(vec![], &mut focus, &[Action::Confirm], false), None);
        // B (Esc) and Up leave the row: the page's focus is where it was
        assert_eq!(run(vec![], &mut focus, &[Action::Back], true), None);
        assert_eq!(focus, None);
        let mut focus = Some(1);
        assert_eq!(run(vec![], &mut focus, &key_actions(&[key(Key::ArrowUp)]), true), None);
        assert_eq!(focus, None);
        // The mouse: a click on an item
        let items = frame(&ctx, vec![], |ink, _| row_items(ink, &mut g, Set::Xbox, row, tertiary, &secondaries, Some((Action::Confirm, "NEXT", true)))).0;
        let mut focus = None;
        let got = click(&ctx, items[1].rect.center(), |ink, ui| action_row(ink, &mut g, Set::Xbox, ui, egui::Id::unique("row"), row, tertiary, &secondaries, Some((Action::Confirm, "NEXT", true)), &[], &mut focus));
        assert_eq!(got.into_iter().flatten().collect::<Vec<_>>(), vec![Action::Options]);
    }

    // ---------------------------------------------------------------- the menu

    #[test]
    fn menu_takes_pad_moves_and_a() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let items = [
            MenuItem { label: "Swap in".into(), act: Some(Action::Confirm), enabled: true },
            MenuItem { label: "Remove".into(), act: Some(Action::Remove), enabled: true },
            MenuItem { label: "Pin".into(), act: None, enabled: false },
        ];
        let at = pos2(600.0, 300.0);
        let id = egui::Id::unique("menu");
        let mut run = |ev: Vec<Event>, acts: &[Action], open: &mut bool| frame(&ctx, ev, |ink, ui| menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, acts, open)).0;
        let mut open = true;
        assert_eq!(run(vec![], &[], &mut open), None);
        assert!(open);
        // The pad: down, A
        assert_eq!(run(vec![], &[Action::Move(Dir::Down), Action::Confirm], &mut open), Some(1));
        assert!(!open, "a pick closes it");
        // The keyboard: a greyed item is passed over
        let mut open = true;
        let keys = key_actions(&[key(Key::ArrowUp), key(Key::ArrowDown), key(Key::ArrowDown), key(Key::Enter)]);
        assert_eq!(run(vec![], &keys, &mut open), Some(1));
        // B closes with nothing picked
        let mut open = true;
        assert_eq!(run(vec![], &[Action::Back], &mut open), None);
        assert!(!open);
        let mut open = true;
        assert_eq!(run(vec![], &key_actions(&[key(Key::Escape)]), &mut open), None);
        assert!(!open);
        // The mouse: a click on the first row; a click on a greyed row does nothing
        let first = menu_row(at, 240.0, 0, 1.0);
        let mut open = true;
        let got = click(&ctx, first.center(), |ink, ui| menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, &[], &mut open));
        assert_eq!(got.into_iter().flatten().collect::<Vec<_>>(), vec![0]);
        let mut open = true;
        let got = click(&ctx, menu_row(at, 240.0, 2, 1.0).center(), |ink, ui| menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, &[], &mut open));
        assert!(got.into_iter().flatten().next().is_none());
        assert!(open);
    }

    // ---------------------------------------------------------------- names and tooltips

    #[test]
    fn a_clipped_name_ends_in_dots_and_says_so() {
        let ctx = egui::Context::default();
        frame(&ctx, vec![], |ink, _| {
            let w = ink.text_w(10, "CHAVEZ");
            assert_eq!(name_fit(ink, "CHAVEZ", w), ("CHAVEZ".to_string(), false));
            let (t, clipped) = name_fit(ink, "BECKENBAUER", w);
            assert!(clipped);
            assert!(t.ends_with("..") && t.len() < "BECKENBAUER".len() + 2, "{t}");
            assert!(ink.text_w(10, &t) <= w);
        });
    }

    #[test]
    fn a_tooltip_stays_inside_the_window() {
        let ctx = egui::Context::default();
        let lines = [("Range".to_string(), "300 m".to_string())];
        let body = ["A long body line of the tooltip".to_string()];
        let r = frame(&ctx, vec![], |ink, _| tooltip(ink, pos2(SCREEN.x - 5.0, SCREEN.y - 5.0), &lines, &body, Some("Right-click: menu"))).0;
        assert!(Rect::from_min_size(Pos2::ZERO, SCREEN).contains_rect(r), "{r:?}");
        assert_eq!(r.height(), 20.0 + 20.0 * 3.0);
    }

    #[test]
    fn a_tooltip_wider_than_the_window_wraps_and_stays_inside() {
        let ctx = egui::Context::default();
        let small = vec2(1280.0, 720.0);
        let long = "A MOD MISSION WHOSE NAME RUNS ON ".repeat(12);
        let unbroken = "X".repeat(400);
        for text in [long, unbroken] {
            let (r, shapes) = frame_shapes(&ctx, small, vec![], |ink, _| tooltip(ink, pos2(300.0, 200.0), &[(text.clone(), String::new())], &[text.clone()], None));
            let screen = Rect::from_min_size(Pos2::ZERO, small);
            assert!(screen.contains_rect(r), "{r:?}");
            assert!(r.height() > 20.0 + 20.0 * 2.0, "wrapped onto more rows: {r:?}");
            // Every line of text drawn lies inside the box
            for c in &shapes {
                if let egui::Shape::Text(t) = &c.shape {
                    let tr = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(r.expand(0.5).contains_rect(tr), "{tr:?} outside {r:?}");
                }
            }
        }
    }

    #[test]
    fn a_parked_pointer_does_not_take_the_highlight_back_from_the_pad() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let items = [
            MenuItem { label: "Remove".into(), act: Some(Action::Remove), enabled: true },
            MenuItem { label: "Move to RED".into(), act: None, enabled: true },
            MenuItem { label: "Move to GREEN".into(), act: None, enabled: true },
        ];
        let at = pos2(600.0, 300.0);
        let id = egui::Id::unique("parked");
        let mut open = true;
        let over_remove = menu_row(at, 240.0, 0, 1.0).center();
        let mut run = |ev: Vec<Event>, acts: &[Action], open: &mut bool| frame(&ctx, ev, |ink, ui| menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, acts, open)).0;
        assert_eq!(run(vec![moved(over_remove)], &[], &mut open), None);
        assert_eq!(run(vec![], &[], &mut open), None);
        // Down by the pad (or the arrow) with the pointer parked over Remove, then A in the next frame
        assert_eq!(run(vec![], &[Action::Move(Dir::Down)], &mut open), None);
        assert_eq!(run(vec![], &[], &mut open), None);
        assert_eq!(run(vec![], &[Action::Confirm], &mut open), Some(1), "the row the pad moved to, not the one under the parked pointer");
        // The pointer moving lights the row under it again
        let mut open = true;
        assert_eq!(run(vec![], &[Action::Move(Dir::Down)], &mut open), None);
        assert_eq!(run(vec![moved(over_remove + vec2(4.0, 0.0))], &[], &mut open), None);
        assert_eq!(run(vec![], &[Action::Confirm], &mut open), Some(0));
    }

    #[test]
    fn a_star_chips_label_fits_its_chip_and_keeps_its_count() {
        let w = |t: &str| t.chars().count() as f32 * 10.0;
        assert_eq!(star_chip_label("FAVORITES  12", 200.0, w), "FAVORITES  12", "room: whole");
        assert_eq!(star_chip_label("FAVORITES  12", 90.0, w), "FAV..  12", "the word is cut, the count stays");
        assert_eq!(star_chip_label("FAVORITES  12", 40.0, w), "12", "no room for the word: the count alone");
        assert_eq!(star_chip_label("FAVORITES", 50.0, w), "FAV..", "no count: the word cut");
    }

    #[test]
    fn a_menu_rows_note_after_a_tab_sits_dim_at_its_right() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let items = [MenuItem { label: "By specialty\tthe default kit".into(), act: None, enabled: true }];
        let at = pos2(100.0, 100.0);
        let mut open = true;
        let (_, shapes) = frame_shapes(&ctx, SCREEN, vec![], |ink, ui| menu(ink, &mut g, Set::Xbox, ui, Id::new("notemenu"), at, 560.0, &items, &[], &mut open));
        let row = menu_row(at, 560.0, 0, 1.0);
        let texts: Vec<(String, Rect, Color32)> = shapes.iter().filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()), t.fallback_color)),
            _ => None,
        }).collect();
        let label = texts.iter().find(|(t, _, _)| t == "By specialty").expect("the label alone");
        let note = texts.iter().find(|(t, _, _)| t == "the default kit").expect("the note apart");
        assert!(label.1.left() < note.1.left());
        assert!((note.1.right() - (row.right() - MENU_TEXT_X)).abs() < 1.0, "the note ends at the row's right inset");
        assert_eq!(note.2, DIM);
    }

    #[test]
    fn a_long_sort_label_fits_before_its_chevron_and_a_long_menu_row_in_its_row() {
        let ctx = egui::Context::default();
        let long = "Sort: A Very Long Localised Statistic Name";
        let r = Rect::from_min_size(pos2(100.0, 100.0), vec2(133.0, 32.0));
        let (_, shapes) = frame_shapes(&ctx, SCREEN, vec![], |ink, ui| filter_btn(ink, ui, Id::new("sortbtn"), r, long, false, true));
        let texts: Vec<Rect> = shapes.iter().filter_map(|c| match &c.shape { egui::Shape::Text(t) => Some(Rect::from_min_size(t.pos, t.galley.size())), _ => None }).collect();
        assert!(!texts.is_empty());
        for t in &texts {
            assert!(t.right() <= r.right() - (FILTER_CHEVRON + CHEVRON_HALF) + 0.5, "the label {t:?} runs under the chevron in {r:?}");
        }
        let (_d, mut g) = glyphs();
        let items = [MenuItem { label: "A Very Long Localised Statistic Name That Goes On".into(), act: None, enabled: true }];
        let at = pos2(300.0, 300.0);
        let mut open = true;
        let (_, shapes) = frame_shapes(&ctx, SCREEN, vec![], |ink, ui| menu(ink, &mut g, Set::Xbox, ui, Id::new("longmenu"), at, 133.0, &items, &[], &mut open));
        let row = menu_row(at, 133.0, 0, 1.0);
        for c in &shapes {
            if let egui::Shape::Text(t) = &c.shape {
                let tr = Rect::from_min_size(t.pos, t.galley.size());
                assert!(tr.right() <= row.right() - MENU_TEXT_X + 0.5, "the menu row's words {tr:?} run out of {row:?}");
            }
        }
    }

    // ---------------------------------------------------------------- the help overlay

    fn write(dir: &std::path::Path, rel: &str, text: &str) {
        let p = dir.join("data").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn help_overlay_reads_the_file_and_says_no_help_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "text/interface/english/r6_string_table.txt", "HELP_NO_HELP_AVAILABLE\t\"No help is available.\"\nHELP_EXIT\t\"EXIT\"\n");
        write(dir.path(), "text/interface/english/PMBriefingHelp1.txt", "a\nb");
        write(dir.path(), "PMIntelHelp1.txt", "c\r\n");
        let dp = DataPath::plain(dir.path());
        let h = HelpOverlay::open(&dp, "PMBriefingHelp1.txt");
        assert_eq!(h.lines, ["a", "b"]);
        assert_eq!(h.top, 0);
        // Not in the language's folder: the plain path
        assert_eq!(HelpOverlay::open(&dp, "PMIntelHelp1.txt").lines, ["c"]);
        // Missing: the string table's line
        assert_eq!(HelpOverlay::open(&dp, "PMKitHelp1.txt").lines, ["No help is available."]);
        // An install with no table: the key
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(HelpOverlay::open(&DataPath::plain(empty.path()), "PMKitHelp1.txt").lines, ["HELP_NO_HELP_AVAILABLE"]);
    }

    #[test]
    fn help_overlay_closes_on_back() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "text/interface/english/r6_string_table.txt", "HELP_EXIT\t\"EXIT\"\n");
        let text: Vec<String> = (0..200).map(|n| format!("line {n}")).collect();
        write(dir.path(), "text/interface/english/PMPlanHelp1.txt", &text.join("\n"));
        let dp = DataPath::plain(dir.path());
        let ctx = egui::Context::default();
        let (_g, mut g) = glyphs();
        let mut h = HelpOverlay::open(&dp, "PMPlanHelp1.txt");
        assert_eq!(h.exit, "EXIT");
        assert!(frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[])).0);
        // The pad and the arrows scroll it a line; the Page keys and the stick by the pages' step
        assert!(frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[Action::Move(Dir::Down), Action::Move(Dir::Down)])).0);
        assert_eq!(h.top, 2);
        frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &key_actions(&[key(Key::ArrowUp)])));
        assert_eq!(h.top, 1);
        frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &key_actions(&[key(Key::PageDown)])));
        assert!(h.top > 1, "{}", h.top);
        // The wheel over it
        let before = h.top;
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -200.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        frame(&ctx, vec![moved(pos2(960.0, 400.0)), wheel], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[]));
        for _ in 0..30 {
            frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[]));
        }
        assert!(h.top > before, "{} {before}", h.top);
        // B closes it, as Esc and its EXIT do
        assert!(!frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[Action::Back])).0);
        assert!(!frame(&ctx, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &key_actions(&[key(Key::Escape)]))).0);
        let exit = frame(&ctx, vec![], |ink, _| h.exit_rect(ink, &mut g, Set::Keys)).0;
        let got = click(&ctx, exit.center(), |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[]));
        assert_eq!(got, vec![true, true, false]);
    }

    #[test]
    fn action_rows_in_one_scope_keep_their_own_ids() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let top = Rect::from_min_size(pos2(392.0, 100.0), vec2(1496.0, 48.0));
        let foot = Rect::from_min_size(pos2(392.0, 768.0), vec2(1496.0, 48.0));
        let sec = [(Action::Options, "Options")];
        let target = frame(&ctx, vec![], |ink, _| row_items(ink, &mut g, Set::Xbox, foot, None, &sec, Some((Action::Confirm, "NEXT", true)))).0[0].rect;
        let got = click(&ctx, target.center(), |ink, ui| {
            let (mut fa, mut fb) = (None, None);
            let a = action_row(ink, &mut g, Set::Xbox, ui, egui::Id::unique("top-row"), top, None, &sec, Some((Action::Confirm, "NEXT", true)), &[], &mut fa);
            let b = action_row(ink, &mut g, Set::Xbox, ui, egui::Id::unique("foot-row"), foot, None, &sec, Some((Action::Confirm, "NEXT", true)), &[], &mut fb);
            (a, b)
        });
        assert_eq!(got.last(), Some(&(None, Some(Action::Options))));
        // Their items' ids differ
        assert_ne!(row_item_id(egui::Id::unique("top-row"), 0), row_item_id(egui::Id::unique("foot-row"), 0));
    }

    /// A page's own clickable rectangle under an overlay: whether it was clicked, registered before or after it
    fn page_button(ui: &egui::Ui, r: Rect) -> bool {
        ui.interact(r, egui::Id::unique("page-button"), Sense::click()).clicked()
    }

    #[test]
    fn the_help_overlay_keeps_clicks_and_the_wheel_from_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let text: Vec<String> = (0..200).map(|n| format!("line {n}")).collect();
        write(dir.path(), "text/interface/english/PMPlanHelp1.txt", &text.join("\n"));
        let dp = DataPath::plain(dir.path());
        let ctx = egui::Context::default();
        let (_g, mut g) = glyphs();
        let mut h = HelpOverlay::open(&dp, "PMPlanHelp1.txt");
        let under = Rect::from_min_size(pos2(800.0, 300.0), vec2(200.0, 100.0));
        // Drawn the first frame it shows
        let fresh = egui::Context::default();
        let (panel, shapes) = frame_shapes(&fresh, SCREEN, vec![], |ink, ui| {
            h.show(ink, &mut g, Set::Keys, ui, &[]);
            HelpOverlay::panel(ink)
        });
        assert!(painted(&shapes, panel, PANEL), "drawn on its first frame");
        // The page's widget registered first, then the help; then the other way round. The help first shows on the
        // click's first frame (the pointer moving over it) and takes the press on the next
        for first in [true, false] {
            let got = click(&ctx, under.center(), |ink, ui| {
                let before = first && page_button(ui, under);
                h.show(ink, &mut g, Set::Keys, ui, &[]);
                let after = !first && page_button(ui, under);
                before || after
            });
            assert!(got.iter().all(|c| !c), "the click went through (page first: {first})");
        }
        // The wheel over the panel scrolls the help, not a list under it (the list's bar drawn first)
        let list = Rect::from_min_size(pos2(700.0, 200.0), vec2(400.0, 400.0));
        let track = Rect::from_min_size(pos2(1106.0, 200.0), vec2(6.0, 400.0));
        let mut top = 0.0;
        h.top = 0;
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -200.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel };
        for n in 0..30 {
            let ev = match n {
                0 => vec![moved(list.center())],
                1 => vec![wheel.clone()],
                _ => vec![],
            };
            frame(&ctx, ev, |ink, ui| {
                scrollbar(ink, ui, egui::Id::unique("under"), list, track, 400.0, 2000.0, &mut top, &[]);
                h.show(ink, &mut g, Set::Keys, ui, &[]);
            });
        }
        assert_eq!(top, 0.0, "the list under the help did not scroll");
        assert!(h.top > 0, "the help did");
        // A bar that takes the wheel uses it up: a second list over the same spot gets none
        let ctx = egui::Context::default();
        let (mut a, mut b) = (0.0, 0.0);
        for n in 0..30 {
            let ev = match n {
                0 => vec![moved(list.center())],
                1 => vec![wheel.clone()],
                _ => vec![],
            };
            frame(&ctx, ev, |ink, ui| {
                scrollbar(ink, ui, egui::Id::unique("a"), list, track, 400.0, 2000.0, &mut a, &[]);
                scrollbar(ink, ui, egui::Id::unique("b"), list, track, 400.0, 2000.0, &mut b, &[]);
            });
        }
        assert!(a > 0.0 && b == 0.0, "{a} {b}");
    }

    #[test]
    fn the_menu_keeps_clicks_from_the_page() {
        let (_d, mut g) = glyphs();
        let items = [MenuItem { label: "Pin".into(), act: None, enabled: false }, MenuItem { label: "Remove".into(), act: Some(Action::Remove), enabled: true }];
        let at = pos2(600.0, 300.0);
        // Under the greyed row: nothing picks, and the page's widget there gets nothing either
        let under = menu_row(at, 240.0, 0, 1.0);
        for first in [true, false] {
            let mut open = true;
            let ctx = egui::Context::default();
            let got = click(&ctx, under.center(), |ink, ui| {
                let before = first && page_button(ui, under);
                let pick = menu(ink, &mut g, Set::Xbox, ui, egui::Id::unique("m"), at, 240.0, &items, &[], &mut open);
                let after = !first && page_button(ui, under);
                (before || after, pick)
            });
            assert!(got.iter().all(|(c, p)| !c && p.is_none()), "page first: {first}");
            assert!(open);
        }
    }

    #[test]
    fn help_scrolls_by_wrapped_row_and_draws_a_line_taller_than_the_panel() {
        let dir = tempfile::tempdir().unwrap();
        let long: String = (0..73).map(|_| "word ").collect();
        assert_eq!(long.len(), 365);
        write(dir.path(), "text/interface/english/PMKitHelp1.txt", &format!("{long}\nb"));
        let dp = DataPath::plain(dir.path());
        let ctx = egui::Context::default();
        let (_g, mut g) = glyphs();
        let mut h = HelpOverlay::open(&dp, "PMKitHelp1.txt");
        let small = vec2(480.0, 320.0);
        frame_at(&ctx, small, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[]));
        assert!(h.rows > 2, "the long line wraps into rows: {}", h.rows);
        assert_eq!(h.drawn, 1, "the long line still draws, clipped");
        // One row down stays in the long line
        frame_at(&ctx, small, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[Action::Move(Dir::Down)]));
        assert_eq!(h.top, 1);
        assert_eq!(h.drawn, 1);
        for _ in 0..100 {
            frame_at(&ctx, small, vec![], |ink, ui| h.show(ink, &mut g, Set::Keys, ui, &[Action::Move(Dir::Down)]));
        }
        assert_eq!(h.top, h.rows - 1, "the last row is the furthest");
    }

    #[test]
    fn help_files_are_read_as_windows_1252() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("data/text/interface/english/PMTeamHelp1.txt");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, [0x93, b'a', 0x94, b' ', 0x9C, 0x80, b' ', 0xE9]).unwrap();
        assert_eq!(HelpOverlay::open(&DataPath::plain(dir.path()), "PMTeamHelp1.txt").lines, ["\u{201C}a\u{201D} \u{0153}\u{20AC} \u{E9}"]);
    }

    #[test]
    fn help_exit_shows_the_b_prompt_beside_its_words() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "text/interface/english/r6_string_table.txt", "HELP_EXIT\t\"EXIT\"\n");
        let h = HelpOverlay::open(&DataPath::plain(dir.path()), "none.txt");
        let ctx = egui::Context::default();
        let (_g, mut g) = glyphs();
        let (w, want) = frame(&ctx, vec![], |ink, _| {
            let kw = prompts::width(ink, &mut g, Set::Keys, Action::Back, "B");
            assert!(kw > 0.0, "the keys' set shows Esc");
            (h.exit_rect(ink, &mut g, Set::Keys).width(), ink.text_w(16, "EXIT") + kw + 12.0 + 2.0 * 24.0)
        })
        .0;
        assert!((w - want).abs() < 0.01, "{w} {want}");
    }

    #[test]
    fn a_menu_closing_leaves_no_block_over_the_page() {
        let ctx = egui::Context::default();
        let (_d, mut g) = glyphs();
        let items = [MenuItem { label: "Remove".into(), act: Some(Action::Remove), enabled: true }];
        let at = pos2(600.0, 300.0);
        let id = egui::Id::unique("m");
        let under = menu_row(at, 240.0, 0, 1.0);
        let mut open = true;
        // Drawn the first frame it shows
        let (_, shapes) = frame_shapes(&ctx, SCREEN, vec![], |ink, ui| {
            page_button(ui, under);
            menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, &[], &mut open)
        });
        let whole = Rect::from_min_size(at, vec2(240.0, 4.0 + 30.0 + 4.0));
        assert!(painted(&shapes, whole, RAISED), "the menu drawn on its first frame");
        // B closes it with the pointer over the page's widget; the press on the next frame is the page's
        frame(&ctx, vec![moved(under.center())], |ink, ui| {
            page_button(ui, under);
            menu(ink, &mut g, Set::Xbox, ui, id, at, 240.0, &items, &[Action::Back], &mut open)
        });
        assert!(!open);
        let got: Vec<bool> = [vec![button(under.center(), true)], vec![button(under.center(), false)]]
            .into_iter()
            .map(|ev| frame(&ctx, ev, |_, ui| page_button(ui, under)).0)
            .collect();
        assert_eq!(got, vec![false, true], "the click reached the page");
    }

    // ---------------------------------------------------------------- the yes / no question

    #[test]
    fn yes_no_answers_by_pad_keys_and_mouse() {
        let (_d, mut g) = glyphs();
        let words = ["YES", "NO"];
        let ctx = egui::Context::default();
        // Nothing pressed: no answer, the question drawn
        let (none, shapes) = frame(&ctx, vec![], |ink, ui| yes_no(ink, &mut g, Set::Keys, ui, "Quit?", words, Action::Back, &[]));
        assert_eq!(none, None);
        assert!(shapes > 0, "nothing drawn");
        // The pad: A yes, B no
        assert_eq!(frame(&ctx, vec![], |ink, ui| yes_no(ink, &mut g, Set::Xbox, ui, "Quit?", words, Action::Back, &[Action::Confirm])).0, Some(true));
        assert_eq!(frame(&ctx, vec![], |ink, ui| yes_no(ink, &mut g, Set::Xbox, ui, "Quit?", words, Action::Back, &[Action::Back])).0, Some(false));
        // The keys: Enter yes, Esc no
        assert_eq!(frame(&ctx, vec![], |ink, ui| yes_no(ink, &mut g, Set::Keys, ui, "Quit?", words, Action::Back, &key_actions(&[key(Key::Enter)]))).0, Some(true));
        assert_eq!(frame(&ctx, vec![], |ink, ui| yes_no(ink, &mut g, Set::Keys, ui, "Quit?", words, Action::Back, &key_actions(&[key(Key::Escape)]))).0, Some(false));
        // The mouse: a click on each button
        let (yes, no) = frame(&ctx, vec![], |ink, _| {
            let (_, y, n) = yes_no_rects(ink, &mut g, Set::Keys, "Quit?", words, Action::Back);
            (y.center(), n.center())
        })
        .0;
        assert_ne!(yes, no);
        for (at, want) in [(yes, true), (no, false)] {
            let ctx = egui::Context::default();
            let got = click(&ctx, at, |ink, ui| yes_no(ink, &mut g, Set::Keys, ui, "Quit?", words, Action::Back, &[]));
            assert_eq!(got.last().copied().flatten(), Some(want), "a click at {at:?}");
            assert!(got[..2].iter().all(Option::is_none), "answered before the click was over");
        }
        // A click beside the buttons answers nothing
        let ctx = egui::Context::default();
        let got = click(&ctx, pos2(4.0, 4.0), |ink, ui| yes_no(ink, &mut g, Set::Keys, ui, "Quit?", words, Action::Back, &[]));
        assert!(got.iter().all(Option::is_none));
    }
}
