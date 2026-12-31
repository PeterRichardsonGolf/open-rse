//! The original's map window, as a model: the level's outlines (`wire`), the view that follows the
//! watched character (`MapView`, `project`), what is marked on it (`marks`), and the draw list of
//! one window (`map_draws`). Pure: the strip and the full-screen map draw it.
//!
//! The map is centred on the watched character and turns with him, so that he always faces up. It
//! shows only the floors he is on. Its scale starts at the option PREFERRED MAP ZOOM (`map_zoom`), in world
//! units to a pixel of the small map's width; a bigger window shows the same stretch of the world.
//! Every colour is a `RSC_MAP_*` key of the game's colour table.

pub mod marks;
pub mod project;
pub mod wire;


use crate::map::Map;
use crate::shell::Draw;
use crate::shell::tables::{Rgb, Tables};

pub use marks::{Kind, Mark, MissionMarks, ZoneKind, known_to, map_name, marks, marks_watching, name_at_scale};
pub use wire::{FloorPlan, RoomPlan, Segment, Wire, baked, room_plans, room_plans_with_locks, walls_of_level, wire};

type V3 = [f32; 3];

/// The scale when the player has never chosen one: world units to a pixel of the small map
pub const DEFAULT_ZOOM: f32 = 10.0;
/// PREFERRED MAP ZOOM's five scales, closest first, and the place of its default among them
pub const ZOOM_CHOICES: [f32; 5] = [2.5, 5.0, DEFAULT_ZOOM, 20.0, 40.0];
pub const NORMAL_ZOOM: usize = 2;
/// Zooming in shows this much of the world as before, zooming out this much; there is no limit
/// either way, and the step is not saved
pub const ZOOM_IN: f32 = 0.75;
pub const ZOOM_OUT: f32 = 1.5;
/// The small map's width in the strip, in pixels: the scale is measured on it
pub const SMALL_MAP_WIDTH: f32 = 155.0;
/// Every character's body radius in world units: the ring round a mark, and a character's facing
/// line
pub const BODY_RADIUS: f32 = 36.25;
/// A placed device's radius in world units: a mine's facing line
pub const DEVICE_RADIUS: f32 = 10.0;
/// A ring smaller than this many pixels across its radius is not drawn
pub const SMALLEST_RING: f32 = 3.0;
/// The border round a window: this many pixels of the team's colour when it is the selected one,
/// this many when not, then this many of the shadow colour inside
pub const BORDER_SELECTED: u32 = 3;
pub const BORDER: u32 = 1;
pub const BORDER_SHADOW: u32 = 1;

/// The font of the names beside the men's marks
pub const NAME_FONT: &str = "DEFAULT";

/// Whether the walls are drawn. They are the lines of the level's `.sht` (`walls_of_level`), which
/// are the original's map line for line; a level without one has them made from its geometry, as
/// the game itself makes them then.
pub const WALLS_DRAWN: bool = true;

/// The team colours, by the plan's team number
const TEAM: [&str; 4] = ["RSC_MAP_TEAM_BLUE", "RSC_MAP_TEAM_RED", "RSC_MAP_TEAM_GREEN", "RSC_MAP_TEAM_GOLD"];
const TEAM_DOWN: [&str; 4] = ["RSC_MAP_TEAMDOWN_BLUE", "RSC_MAP_TEAMDOWN_RED", "RSC_MAP_TEAMDOWN_GREEN", "RSC_MAP_TEAMDOWN_GOLD"];

/// What the `map` command asks of the map windows: the full-screen map opened or closed, every
/// window's scale stepped, each window on to the next member of its team, or the full map closed
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapOrder {
    Toggle,
    ZoomIn,
    ZoomOut,
    WatchNext,
    Close,
}

impl MapOrder {
    /// The order a `map` line's word names (none: the full map opened or closed)
    pub fn from_word(word: Option<&str>) -> Option<MapOrder> {
        match word.map(str::to_ascii_lowercase).as_deref() {
            None => Some(MapOrder::Toggle),
            Some("zoomin") => Some(MapOrder::ZoomIn),
            Some("zoomout") => Some(MapOrder::ZoomOut),
            Some("watchnext") => Some(MapOrder::WatchNext),
            Some("close") => Some(MapOrder::Close),
            _ => None,
        }
    }

    /// The order as a console line writes it
    pub fn line(self) -> &'static str {
        match self {
            MapOrder::Toggle => "map",
            MapOrder::ZoomIn => "map zoomin",
            MapOrder::ZoomOut => "map zoomout",
            MapOrder::WatchNext => "map watchnext",
            MapOrder::Close => "map close",
        }
    }
}

/// One map window's view of the world
#[derive(Clone, Debug, PartialEq)]
pub struct MapView {
    /// The world (x, z) point in the middle: the watched character's
    pub centre: [f32; 2],
    /// World units to a pixel of the small map's width
    pub zoom: f32,
    /// How far the world is turned about the centre, in radians (see `turned`)
    pub turn: f32,
    /// The planning levels shown: those the watched character is on
    pub levels: Vec<f32>,
    /// The team the window shows, by the plan's number: its border's colour
    pub team: u32,
    /// The selected window has the thicker border
    pub selected: bool,
    /// Screen pixels to a pixel of the original's map, as this window is drawn
    pub pixel: f32,
}

impl MapView {
    /// A view at the given scale (see `start_zoom`), not yet following anyone
    pub fn new(zoom: f32) -> MapView {
        MapView { centre: [0.0; 2], zoom, turn: 0.0, levels: Vec::new(), team: 0, selected: false, pixel: 1.0 }
    }

    /// The scale a mission starts at for the setting `choice` (PREFERRED MAP ZOOM)
    pub fn start_zoom(choice: usize) -> f32 {
        ZOOM_CHOICES.get(choice).copied().unwrap_or(DEFAULT_ZOOM)
    }

    pub fn zoom_in(&mut self) {
        self.zoom *= ZOOM_IN;
    }

    pub fn zoom_out(&mut self) {
        self.zoom *= ZOOM_OUT;
    }

    /// Centre on the watched character's feet, turn so that the way he faces (a world x, z
    /// direction) is up, and show the floors he is on
    pub fn follow(&mut self, feet: V3, facing: [f32; 2], map: &dyn crate::level::Level) {
        self.centre = [feet[0], feet[2]];
        self.turn = MapView::turn_for(facing);
        self.levels = levels_at(map, feet);
    }

    /// Whether something on these planning levels is on a floor the map shows
    pub fn shows(&self, levels: &[f32]) -> bool {
        on_levels(&self.levels, levels)
    }
}

/// Whether two lists of planning levels share one
pub fn on_levels(a: &[f32], b: &[f32]) -> bool {
    a.iter().any(|x| b.iter().any(|y| (x - y).abs() < 1e-3))
}

/// The planning levels a point is on: those of the room level it stands in (a stair can be on
/// two), or else the planning level at its height
pub fn levels_at(map: &dyn crate::level::Level, p: V3) -> Vec<f32> {
    // Feet stand on the bottom of a level's volume; a little slack keeps them in
    const SLACK: f32 = 2.0;
    if let Some(room) = map.rooms().locate(p, None).map(|i| &map.rooms().rooms[i]) {
        let nearest = room.sherman_levels.iter()
            .map(|l| (l, l.tm_with_aabb.iter().map(|b| b.outside(p)).fold(f32::MAX, f32::min)))
            .filter(|(_, d)| *d <= SLACK)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((level, _)) = nearest.filter(|(l, _)| !l.floors.is_empty()) {
            return level.floors.clone();
        }
    }
    map.planning_levels().level_at(p[1]).map(|l| vec![l.level_number]).unwrap_or_default()
}

/// The colour of a key of the game's colour table
fn colour(t: &Tables, key: &str) -> Rgb {
    t.colour(Some(key))
}

/// A team's colour, or its colour for one who is down
pub fn team_colour(t: &Tables, team: u32, down: bool) -> Rgb {
    colour(t, if down { TEAM_DOWN } else { TEAM }[(team % 4) as usize])
}

/// What one map window draws, in its rect (x, y, w, h, a pixel a unit), all of it kept inside:
/// the background, the route, the zones, the walls and objectives, the characters, the mines,
/// then the border
pub fn map_draws(view: &MapView, rect: [f32; 4], wires: &[Wire], marks: &[Mark], t: &Tables) -> Vec<Draw> {
    map_draws_over(view, rect, wires, marks, t, None)
}

/// A map window that blends with the modern HUD's boxes: a see-through backing of one colour in
/// place of the opaque background, and a thin light frame in place of the team border
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blend {
    pub fill: Rgb,
    pub fill_alpha: f32,
    pub line: Rgb,
    pub line_alpha: f32,
    /// The frame's weight in pixels
    pub line_px: f32,
    /// The corners' radii in pixels (top left, top right, bottom right, bottom left; 0 is square)
    pub round: [f32; 4],
}

/// Where a convex outline (points in order) spans at height `y`: its left and right x, None outside
fn span(poly: &[[f32; 2]], y: f32) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
    for k in 0..poly.len() {
        let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
        if (a[1] <= y) != (b[1] <= y) {
            let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            lo = lo.min(x);
            hi = hi.max(x);
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// The blended window's backing and frame as one pixel row of Fills each, the outline the boxes'
/// own rounding gives: the backing over the whole shape, the frame in the band of `line_px` inside it
fn blend_rows(rect: [f32; 4], b: &Blend) -> Vec<Draw> {
    use crate::hud_modern::rounded_outline;
    let outer = [rect[0], rect[1], rect[0] + rect[2], rect[1] + rect[3]];
    let d = b.line_px.max(1.0);
    let inner = [outer[0] + d, outer[1] + d, outer[2] - d, outer[3] - d];
    let po = rounded_outline(outer, b.round);
    let pi = rounded_outline(inner, b.round.map(|r| (r - d).max(0.0)));
    let (mut back, mut frame) = (Vec::new(), Vec::new());
    let row = |x0: f32, x1: f32, y: f32, colour: Rgb| Draw::Fill { rect: [x0.round(), y, x1.round() - x0.round(), 1.0], colour };
    for r in 0..rect[3] as i32 {
        let (y, yc) = (rect[1] + r as f32, rect[1] + r as f32 + 0.5);
        let Some((ol, or)) = span(&po, yc) else { continue };
        back.push(row(ol, or, y, b.fill));
        match span(&pi, yc) {
            Some((il, ir)) if inner[3] > inner[1] => {
                frame.push(row(ol, il, y, b.line));
                frame.push(row(ir, or, y, b.line));
            }
            _ => frame.push(row(ol, or, y, b.line)),
        }
    }
    let mut out = vec![Draw::Opacity(b.fill_alpha)];
    out.extend(back);
    out.push(Draw::Opacity(b.line_alpha));
    out.extend(frame);
    out.push(Draw::Opacity(1.0));
    out
}

/// `map_draws`, with the window blended into the modern HUD when `blend` is given: the lines and
/// dots are the same, over the see-through backing
pub fn map_draws_over(view: &MapView, rect: [f32; 4], wires: &[Wire], marks: &[Mark], t: &Tables, blend: Option<Blend>) -> Vec<Draw> {
    let mut out = vec![Draw::Clip(Some(rect))];
    match blend {
        Some(b) => out.extend(blend_rows(rect, &b)),
        None => out.push(Draw::Fill { rect, colour: colour(t, "RSC_MAP_BACKGROUND") }),
    }
    let mut pen = Pen { view, rect, out: &mut out };
    for m in marks {
        if let Mark::Route { team, points } = m {
            let c = team_colour(t, *team, false);
            for pair in points.windows(2) {
                pen.line(pair[0], pair[1], c);
            }
            // The first point is where the watched character stands: no square there
            for &p in points.iter().skip(1) {
                pen.square(p, c);
            }
        }
    }
    for m in marks {
        if let Mark::Zone { kind, rect: corners } = m {
            let c = colour(t, match kind {
                ZoneKind::Insertion => "RSC_MAP_INSERTIONZONE",
                ZoneKind::Extraction => "RSC_MAP_EXTRACTIONZONE",
            });
            for grow in [0.0, 1.0] {
                let (lo, hi) = ([corners[0][0] - grow, corners[0][1] - grow], [corners[1][0] + grow, corners[1][1] + grow]);
                let quad = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
                for k in 0..4 {
                    pen.line(quad[k], quad[(k + 1) % 4], c);
                }
            }
        }
    }
    if WALLS_DRAWN {
        let c = colour(t, "RSC_MAP_WALL");
        for w in wires.iter().filter(|w| view.shows(&[w.level])) {
            for s in &w.walls {
                pen.line(s[0], s[1], c);
            }
        }
    }
    for m in marks {
        if let Mark::Objective { at } = m {
            pen.plus(*at, colour(t, "RSC_MAP_MISSIONOBJECTIVE"));
        }
    }
    for m in marks {
        let (at, facing, c) = match m {
            Mark::Operator { at, facing, team, down, .. } => (*at, *facing, team_colour(t, *team, *down)),
            Mark::Character { at, facing, kind, down, .. } => (*at, *facing, character_colour(t, *kind, *down)),
            _ => continue,
        };
        pen.plus(at, c);
        pen.ring(at, c);
        pen.line(at, [at[0] + facing[0] * BODY_RADIUS, at[1] + facing[1] * BODY_RADIUS], c);
    }
    for m in marks {
        match m {
            Mark::Operator { at, team, down, label: Some(name), .. } => pen.name(*at, name, team_colour(t, *team, *down)),
            Mark::Character { at, kind, down, label: Some(name), .. } => pen.name(*at, name, character_colour(t, *kind, *down)),
            _ => {}
        }
    }
    for m in marks {
        if let Mark::Mine { at } = m {
            let c = colour(t, "RSC_MAP_PROXIMITY_MINE");
            pen.plus(*at, c);
            // A device faces along the world's +z
            pen.line(*at, [at[0], at[1] + DEVICE_RADIUS], c);
        }
    }
    if blend.is_some() {
        // The frame was drawn with the backing, under the lines and dots, as the boxes' is
        out.push(Draw::Clip(None));
        return out;
    }
    let border = team_colour(t, view.team, false);
    let width = if view.selected { BORDER_SELECTED } else { BORDER };
    for i in 0..width + BORDER_SHADOW {
        let i = i as f32;
        let c = if i < width as f32 { border } else { colour(t, "RSC_MAP_SHADOW") };
        out.push(Draw::Outline { rect: [rect[0] + i, rect[1] + i, rect[2] - 2.0 * i, rect[3] - 2.0 * i], colour: c });
    }
    out.push(Draw::Clip(None));
    out
}

/// The colour of a terrorist's, a hostage's or a decoy's mark
fn character_colour(t: &Tables, kind: Kind, down: bool) -> Rgb {
    colour(t, match (kind, down) {
        (Kind::Enemy, false) => "RSC_MAP_ENEMY",
        (Kind::Enemy, true) => "RSC_MAP_ENEMYDOWN",
        (Kind::Neutral, false) => "RSC_MAP_NEUTRAL",
        (Kind::Neutral, true) => "RSC_MAP_NEUTRALDOWN",
        (Kind::Ally, false) => "RSC_MAP_ALLY",
        (Kind::Ally, true) => "RSC_MAP_ALLYDOWN",
    })
}

/// Draws into one window, keeping inside it
struct Pen<'a> {
    view: &'a MapView,
    rect: [f32; 4],
    out: &'a mut Vec<Draw>,
}

impl Pen<'_> {
    /// The window's pixel of a world point, from its top left
    fn at(&self, world: [f32; 2]) -> [f32; 2] {
        self.view.local(self.rect, world)
    }

    /// Whether a window pixel is inside the window less its edge pixels
    fn inner(&self, p: [f32; 2]) -> bool {
        p[0] >= 1.0 && p[1] >= 1.0 && p[0] <= self.rect[2] - 2.0 && p[1] <= self.rect[3] - 2.0
    }

    /// A one-pixel line between two world points, cut to the window
    fn line(&mut self, a: [f32; 2], b: [f32; 2], colour: Rgb) {
        let (a, b) = (self.at(a), self.at(b));
        let Some((a, b)) = clip_line(a, b, [self.rect[2] - 1.0, self.rect[3] - 1.0]) else { return };
        let o = [self.rect[0], self.rect[1]];
        self.out.push(Draw::Line { a: [o[0] + a[0], o[1] + a[1]], b: [o[0] + b[0], o[1] + b[1]], colour });
    }

    /// A five-pixel plus: the point's pixel and its four neighbours
    fn plus(&mut self, world: [f32; 2], colour: Rgb) {
        let p = self.at(world);
        if !self.inner(p) {
            return;
        }
        let (x, y) = (self.rect[0] + p[0], self.rect[1] + p[1]);
        self.out.push(Draw::Fill { rect: [x - 1.0, y, 3.0, 1.0], colour });
        self.out.push(Draw::Fill { rect: [x, y - 1.0, 1.0, 3.0], colour });
    }

    /// A route point's filled three-pixel square
    fn square(&mut self, world: [f32; 2], colour: Rgb) {
        let p = self.at(world);
        if !self.inner(p) {
            return;
        }
        self.out.push(Draw::Fill { rect: [self.rect[0] + p[0] - 1.0, self.rect[1] + p[1] - 1.0, 3.0, 3.0], colour });
    }

    /// A man's name, its top left one past the ring's radius in pixels from his point, that many world units along
    /// both of the world's axes
    fn name(&mut self, world: [f32; 2], name: &str, colour: Rgb) {
        // By the original's pixels, however large this window draws them
        let unit = self.view.pixel;
        let upp = self.view.units_per_pixel(self.rect[2]) * unit;
        let off = 1.0 + (BODY_RADIUS / upp).trunc();
        let p = self.at([world[0] + off, world[1] + off]);
        let text = name_at_scale(name, upp);
        self.out.push(Draw::Named { font: NAME_FONT.to_string(), text, x: self.rect[0] + p[0], y: self.rect[1] + p[1], unit, colour });
    }

    /// The ring of a body's radius round a mark, when it is big enough to see and the whole of
    /// it is inside the window
    fn ring(&mut self, world: [f32; 2], colour: Rgb) {
        let r = (BODY_RADIUS / self.view.units_per_pixel(self.rect[2])).trunc();
        let p = self.at(world);
        if r < SMALLEST_RING || p[0] - r < 0.0 || p[1] - r < 0.0 || p[0] + r > self.rect[2] - 1.0 || p[1] + r > self.rect[3] - 1.0 {
            return;
        }
        self.out.push(Draw::Circle { centre: [self.rect[0] + p[0], self.rect[1] + p[1]], radius: r, colour });
    }
}

/// The part of the line from `a` to `b` inside (0, 0) to `max`, if any
fn clip_line(a: [f32; 2], b: [f32; 2], max: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let d = [b[0] - a[0], b[1] - a[1]];
    for (p, q) in [(-d[0], a[0]), (d[0], max[0] - a[0]), (-d[1], a[1]), (d[1], max[1] - a[1])] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 { t0 = t0.max(r) } else { t1 = t1.min(r) }
        }
    }
    if t0 > t1 {
        return None;
    }
    let at = |t: f32| [(a[0] + d[0] * t).round(), (a[1] + d[1] * t).round()];
    Some((at(t0), at(t1)))
}

#[cfg(test)]
mod tests;
