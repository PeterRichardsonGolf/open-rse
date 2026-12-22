//! Rain and snow, as the original's mission files ask for them.
//!
//! A mission's `RoomFlags` line for a room carries a weather bit (0x20 to 0x400); the first one
//! set gives the room's type, 1 to 3 rain and 4 to 6 snow, each heavier than the last in its
//! kind. Each weather room has columns: a spot on the plane the weather starts on, and the point
//! a straight line along the mission's "Rain or Snow direction" lands on. Drops and flakes fall
//! along the columns near the view, each drawn where it is.
//!
//! All of it is for looks: it reads the level, never the sim's state or its random numbers, and
//! it is not sent or recorded. Nothing here is drawn; the render side takes the particles.

use std::collections::HashMap;

type V3 = [f32; 3];

/// The `RoomFlags` bit values of weather types 1 to 6
const TYPE_BITS: [u32; 6] = [0x20, 0x40, 0x80, 0x100, 0x200, 0x400];

/// How far a column's ray looks for what the weather lands on
pub const RAY_LENGTH: f32 = 50_000.0;
/// The cells columns are kept in, a side in map units
pub const CELL: f32 = 200.0;
/// How fast a drop of rain falls and how long its streak is, in map units
pub const RAIN_SPEED: f32 = 3000.0;
pub const RAIN_STREAK: f32 = 75.0;
/// The half width of the streak's base, along the map's z
pub const RAIN_HALF_BASE: f32 = 10.0;
/// How fast a flake falls, and how far its picture reaches from its middle
pub const SNOW_SPEED: f32 = 300.0;
pub const SNOW_HALF_SIZE: f32 = 2.5;
/// A splash grows this much a second and is gone at the largest
pub const SPLASH_GROWTH: f32 = 16.0;
pub const SPLASH_LARGEST: f32 = 4.0;
/// A box under this tall starts the weather this far over its floor
const MIN_SKY: f32 = 1000.0;
/// A restarted flake is put this far over the view, at the lowest
const SNOW_OVER_VIEW: f32 = 800.0;

/// The weather type a room's flags give, from the first of the six bits that is set
pub fn weather_type(flags: u32) -> Option<u8> {
    TYPE_BITS.iter().position(|b| flags & b != 0).map(|i| i as u8 + 1)
}

/// Whether a type is rain (1 to 3); the others (4 to 6) are snow
pub fn is_rain(kind: u8) -> bool {
    (1..=3).contains(&kind)
}

/// How many columns each square metre of a type's room gets
pub fn intensity(kind: u8) -> f32 {
    match kind {
        1 | 4 => 0.5,
        2 | 5 => 1.5,
        3 => 3.0,
        6 => 4.0,
        _ => 0.0,
    }
}

/// The sound a rain room loops, by type; snow has none. The volume is 80 in a hundred.
pub fn rain_loop(kind: u8) -> Option<&'static str> {
    match kind {
        1 => Some("l_rain1.wav"),
        2 => Some("l_rain2.wav"),
        3 => Some("l_rain3.wav"),
        _ => None,
    }
}
pub const RAIN_LOOP_VOLUME: f32 = 0.8;

/// What the DETAIL LEVEL (0 low, 1 medium, 2 high) sets
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// The window round the view that weather falls in, as a radius
    pub radius: f32,
    /// How many drops or flakes there are
    pub particles: usize,
    /// One landing in this many makes a splash
    pub splash_every: u32,
    /// How many splashes there can be at once
    pub splashes: usize,
}

impl Detail {
    pub fn of(level: usize) -> Detail {
        match level.min(2) {
            0 => Detail { radius: 400.0, particles: 400, splash_every: 60, splashes: 4 },
            1 => Detail { radius: 600.0, particles: 500, splash_every: 50, splashes: 6 },
            _ => Detail { radius: 800.0, particles: 600, splash_every: 40, splashes: 8 },
        }
    }

    /// The window as the number of cells each way from the view's cell
    pub fn cells(&self) -> i32 {
        (self.radius / CELL) as i32 + 1
    }
}

/// How many columns a room's box gets: its area in square metres (a metre is 100 units) times
/// the intensity, rounded up to a whole number
pub fn column_count(dx: f32, dz: f32, kind: u8) -> usize {
    ((dx / 100.0) * (dz / 100.0) * intensity(kind)).max(0.0).ceil() as usize
}

/// The mission's "Rain or Snow direction" (the line after that comment), as a unit vector; straight
/// down where the mission has none
pub fn direction_in(text: &str) -> V3 {
    let mut lines = text.lines().map(str::trim);
    while let Some(l) = lines.next() {
        if l.starts_with("//") && l.to_ascii_lowercase().contains("rain or snow direction") {
            let v: Vec<f32> = lines.next().unwrap_or("").split_whitespace().filter_map(|n| n.parse().ok()).collect();
            if let [x, y, z] = v[..] {
                let len = (x * x + y * y + z * z).sqrt();
                if len > 1e-6 {
                    return [x / len, y / len, z / len];
                }
            }
            break;
        }
    }
    [0.0, -1.0, 0.0]
}

/// The rooms of a mission's `RoomFlags` that have weather, as (room number, type), by number
pub fn weather_rooms(flags: &HashMap<u32, u32>) -> Vec<(u32, u8)> {
    let mut rooms: Vec<(u32, u8)> = flags.iter().filter_map(|(&r, &f)| weather_type(f).map(|t| (r, t))).collect();
    rooms.sort_unstable();
    rooms
}

/// A small random number generator of the weather's own, so the sim's is never touched
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    pub fn next(&mut self) -> f32 {
        crate::util::next_rng(&mut self.0);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Where a room's weather starts, and what it covers: the box (min, max) it falls in across, the
/// height it starts at, and the floor of the room the wind's slant is counted from
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub min: V3,
    pub max: V3,
    /// The height the weather starts at
    pub plane: f32,
    /// The lowest height of the room
    pub floor: f32,
}

impl Area {
    /// A room with no weather box of its own: the box is the room's, the weather starts at its top,
    /// or 1000 over its floor where the room is under 1000 tall
    pub fn boxed(min: V3, max: V3) -> Area {
        let plane = if max[1] - min[1] >= MIN_SKY { max[1] } else { min[1] + MIN_SKY };
        Area { min, max, plane, floor: min[1] }
    }

    /// A room with a weather box in its map: the weather starts at the height of that (flat) box,
    /// across its width; `floor` is the lowest height of the room
    pub fn mapped(min: V3, max: V3, floor: f32) -> Area {
        Area { min, max, plane: max[1], floor }
    }

    /// A level's room: its own weather box where the map gives it one. Else, across the floor, the
    /// box round those of the room's areas in the level's `.sht` (`floors`) that have a floor, and in
    /// height the box round its level volumes; the volumes' box alone where no area has a floor.
    /// None for a room with no box at all.
    pub fn of_room(room: &crate::map::Room, floors: Option<&crate::sht::Room>) -> Option<Area> {
        let volumes = room.volume_bounds();
        if let Some([a, b]) = room.weather_bounds.as_ref() {
            return Some(Area::mapped([a.x, a.y, a.z], [b.x, b.y, b.z], volumes.map_or(a.y, |[lo, _]| lo[1])));
        }
        // An area's box is its lowest corner then its highest
        let corners = |[x0, y0, z0, x1, y1, z1]: [f32; 6]| ([x0, y0, z0], [x1, y1, z1]);
        let across = floors.and_then(|r| r.areas.iter().filter(|a| !a.floor_tris.is_empty()).map(|a| corners(a.bounds))
            .reduce(|(lo, hi), (a, b)| (std::array::from_fn(|k| lo[k].min(a[k])), std::array::from_fn(|k| hi[k].max(b[k])))));
        match (across, volumes) {
            (Some(([x0, _, z0], [x1, _, z1])), Some([[_, y0, _], [_, y1, _]])) => Some(Area::boxed([x0, y0, z0], [x1, y1, z1])),
            (Some((lo, hi)), None) => Some(Area::boxed(lo, hi)),
            (None, Some([min, max])) => Some(Area::boxed(min, max)),
            (None, None) => None,
        }
    }
}

/// One line of weather: from where it starts to where it lands
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    pub start: V3,
    pub end: V3,
    /// The number of the room it falls for
    pub room: u32,
}

impl Column {
    pub fn length(&self) -> f32 {
        let d = [self.end[0] - self.start[0], self.end[1] - self.start[1], self.end[2] - self.start[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }
}

/// How far from `origin` along `dir` the weather of room `room` lands: on the nearest face of that
/// room, unless it goes through one of the room's doorways first; then on the nearest face of the
/// room behind, and so on. Faces of other rooms do not count, so a start that lies outside the
/// room, under a roof inside its box, lands on nothing and has no weather.
pub fn landing(visibility: &crate::visibility::Visibility, world: &crate::collision::CollisionWorld, room: u32, origin: V3, dir: V3, max: f32) -> Option<f32> {
    let face = visibility.first_face(room, origin, dir, max, &|room, o, d| world.room_hit(o, dir, d, room))?;
    // A thing that belongs to no room (a car, a crate) catches it on the way
    Some(world.roomless_hit(origin, dir, face).unwrap_or(face))
}

/// The columns of one room. `dir` is the unit fall direction; `cast` takes the room, an origin, a
/// unit direction and a longest distance, and says how far the first thing in the way is (a column
/// that lands on nothing is not kept). The start plane is moved up the wind, so a slanting fall
/// still lands inside the room's box.
pub fn columns(room: u32, area: &Area, kind: u8, dir: V3, rng: &mut Rng, cast: &dyn Fn(u32, V3, V3, f32) -> Option<f32>) -> Vec<Column> {
    let (dx, dz) = (area.max[0] - area.min[0], area.max[2] - area.min[2]);
    let count = column_count(dx, dz, kind);
    let y = area.plane;
    // Over the height it falls, the wind carries it this far sideways; it starts the other way
    let (shift_x, shift_z) = if dir[1] < -1e-3 {
        let over = (y - area.floor) / -dir[1];
        (-dir[0] * over, -dir[2] * over)
    } else {
        (0.0, 0.0)
    };
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let start = [area.min[0] + rng.next() * dx + shift_x, y, area.min[2] + rng.next() * dz + shift_z];
        if let Some(d) = cast(room, start, dir, RAY_LENGTH) {
            out.push(Column { start, end: [start[0] + dir[0] * d, start[1] + dir[1] * d, start[2] + dir[2] * d], room });
        }
    }
    out
}

fn cell_of(x: f32, z: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (z / CELL).floor() as i32)
}

/// A splash where rain landed
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splash {
    pub at: V3,
    pub scale: f32,
    pub room: u32,
}

/// What a frame draws of one drop or flake
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub at: V3,
    pub room: u32,
}

/// The weather of a level
#[derive(Debug, Default)]
pub struct Weather {
    /// Set once the level has been read (whether or not it has weather)
    pub built: bool,
    /// Whether it is rain (else snow): the last weather room in the level's room list decides
    pub rain: bool,
    pub dir: V3,
    columns: Vec<Column>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    /// How far down its column each column's drop or flake is (NaN until it first shows)
    along: Vec<f32>,
    /// The columns that have a drop or flake this frame: those of the window, up to the detail's count
    active: Vec<u32>,
    splashes: Vec<Option<Splash>>,
    landings: u32,
    detail: Option<Detail>,
    rng: Option<Rng>,
}

impl Weather {
    /// The weather of rooms given as (number, type, area) in the order of the level's room list,
    /// falling along `dir`
    pub fn new(rooms: &[(u32, u8, Area)], dir: V3, cast: &dyn Fn(u32, V3, V3, f32) -> Option<f32>) -> Weather {
        let mut rng = Rng::new(0x5eed_0f_5a1d);
        let mut all = Vec::new();
        for (room, kind, area) in rooms {
            all.extend(columns(*room, area, *kind, dir, &mut rng, cast));
        }
        let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, c) in all.iter().enumerate() {
            grid.entry(cell_of(c.start[0], c.start[2])).or_default().push(i as u32);
        }
        let rain = rooms.last().is_some_and(|(_, kind, _)| is_rain(*kind));
        let along = vec![f32::NAN; all.len()];
        Weather { built: true, rain, dir, columns: all, grid, along, rng: Some(rng), ..Weather::default() }
    }

    /// A level with none
    pub fn none() -> Weather {
        Weather { built: true, ..Weather::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// The columns whose start is in the window, in the order of its cells, up to the detail's
    /// count. The window is a square of cells centred `radius` ahead of the eye along the view.
    fn window(&self, eye: V3, forward: V3, detail: &Detail) -> Vec<u32> {
        let centre = [eye[0] + forward[0] * detail.radius, eye[2] + forward[2] * detail.radius];
        let (cx, cz) = cell_of(centre[0], centre[1]);
        let k = detail.cells();
        let mut out = Vec::new();
        for x in cx - k..=cx + k {
            for z in cz - k..=cz + k {
                if let Some(v) = self.grid.get(&(x, z)) {
                    out.extend_from_slice(v);
                }
            }
        }
        // More columns than particles: every so many of them, so the particles are spread over
        // the window (which of them the original takes is not known)
        if out.len() > detail.particles {
            let n = out.len();
            out = (0..detail.particles).map(|i| out[i * n / detail.particles]).collect();
        }
        out
    }

    /// Where along a column a restarted particle goes: a rain drop anywhere on it, a flake near
    /// the top of the part of it that is within 800 units over the view
    fn restart(&mut self, column: usize, view_height: f32) -> f32 {
        let c = self.columns[column];
        let len = c.length();
        let rng = self.rng.get_or_insert_with(|| Rng::new(1));
        let r = rng.next();
        if self.rain {
            r * len
        } else {
            let drop = c.start[1] - c.end[1];
            let t = if drop > 1e-3 { ((c.start[1] - view_height - SNOW_OVER_VIEW) / drop).clamp(0.0, 0.9) } else { 0.0 };
            len * (t + 0.1 * r)
        }
    }

    /// Moves everything on by `dt` seconds with the view at `eye` (map space) looking along the unit
    /// `forward`, at the detail level `level`
    pub fn update(&mut self, dt: f32, eye: V3, forward: V3, level: usize) {
        let detail = Detail::of(level);
        if self.columns.is_empty() {
            return;
        }
        if self.detail != Some(detail) {
            self.detail = Some(detail);
            self.splashes.resize(detail.splashes, None);
        }
        self.active = self.window(eye, forward, &detail);
        let speed = if self.rain { RAIN_SPEED } else { SNOW_SPEED };
        for i in 0..self.active.len() {
            let column = self.active[i] as usize;
            let len = self.columns[column].length();
            let mut along = self.along[column];
            if along.is_nan() {
                let rng = self.rng.get_or_insert_with(|| Rng::new(1));
                along = rng.next() * len;
            }
            along += speed * dt;
            if along >= len {
                if self.rain {
                    self.land(column, &detail);
                }
                along = self.restart(column, eye[1]);
            }
            self.along[column] = along;
        }
        for s in self.splashes.iter_mut() {
            if let Some(sp) = s {
                sp.scale += SPLASH_GROWTH * dt;
                if sp.scale >= SPLASH_LARGEST {
                    *s = None;
                }
            }
        }
    }

    /// A drop has landed: one landing in `splash_every` makes a splash, where there is one free
    fn land(&mut self, column: usize, detail: &Detail) {
        self.landings += 1;
        if self.landings % detail.splash_every == 0 {
            let c = self.columns[column];
            if let Some(slot) = self.splashes.iter_mut().find(|s| s.is_none()) {
                *slot = Some(Splash { at: c.end, scale: 0.0, room: c.room });
            }
        }
    }

    /// The drops or flakes, where they are
    pub fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        self.active.iter().map(|&i| {
            let c = &self.columns[i as usize];
            let along = self.along[i as usize];
            Piece { at: [c.start[0] + self.dir[0] * along, c.start[1] + self.dir[1] * along, c.start[2] + self.dir[2] * along], room: c.room }
        })
    }

    pub fn splashes(&self) -> impl Iterator<Item = &Splash> {
        self.splashes.iter().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FWD: V3 = [1.0, 0.0, 0.0];

    fn flat_ground(_room: u32, origin: V3, dir: V3, max: f32) -> Option<f32> {
        // A floor at height 0
        (dir[1] < 0.0 && origin[1] > 0.0).then(|| origin[1] / -dir[1]).filter(|d| *d <= max)
    }

    #[test]
    fn the_first_set_weather_bit_gives_the_type() {
        assert_eq!(weather_type(0x20), Some(1));
        assert_eq!(weather_type(0x40), Some(2));
        assert_eq!(weather_type(0x80), Some(3));
        assert_eq!(weather_type(0x100), Some(4));
        assert_eq!(weather_type(0x200), Some(5));
        assert_eq!(weather_type(0x400), Some(6));
        // RM15's 1035 is 0x40b: bits 1, 2, 8 and 0x400
        assert_eq!(weather_type(1035), Some(6));
        // The others of the flags are not weather
        assert_eq!(weather_type(11), None);
        assert_eq!(weather_type(0), None);
        // The first of two set bits wins
        assert_eq!(weather_type(0x20 | 0x400), Some(1));
        assert_eq!(weather_type(0x80 | 0x100), Some(3));
    }

    #[test]
    fn types_one_to_three_are_rain_and_four_to_six_are_snow_with_their_intensities() {
        let kinds: Vec<(bool, f32)> = (1..=6).map(|t| (is_rain(t), intensity(t))).collect();
        assert_eq!(kinds, vec![(true, 0.5), (true, 1.5), (true, 3.0), (false, 0.5), (false, 1.5), (false, 4.0)]);
        assert_eq!(rain_loop(1), Some("l_rain1.wav"));
        assert_eq!(rain_loop(3), Some("l_rain3.wav"));
        assert_eq!(rain_loop(4), None);
        assert_eq!(rain_loop(6), None);
    }

    #[test]
    fn the_columns_are_the_area_in_square_metres_times_the_intensity() {
        // 20 m by 30 m of the heaviest snow
        assert_eq!(column_count(2000.0, 3000.0, 6), 2400);
        assert_eq!(column_count(1000.0, 1000.0, 1), 50);
        assert_eq!(column_count(1000.0, 1000.0, 3), 300);
        assert_eq!(column_count(0.0, 1000.0, 6), 0);
        // Rounded up: RM15's room of 42.125 m by 33.525 m of type 6 has 5649, not 5648
        assert_eq!(column_count(4212.5, 3352.5, 6), 5649);
        assert_eq!(column_count(1000.0, 1000.0, 4), 50);
        assert_eq!(column_count(1010.0, 1000.0, 4), 51);
    }

    #[test]
    fn the_detail_level_sets_the_window_particles_and_splashes() {
        let d: Vec<_> = (0..3).map(Detail::of).collect();
        assert_eq!(d.iter().map(|d| d.radius).collect::<Vec<_>>(), vec![400.0, 600.0, 800.0]);
        assert_eq!(d.iter().map(|d| d.particles).collect::<Vec<_>>(), vec![400, 500, 600]);
        assert_eq!(d.iter().map(|d| d.splash_every).collect::<Vec<_>>(), vec![60, 50, 40]);
        assert_eq!(d.iter().map(|d| d.splashes).collect::<Vec<_>>(), vec![4, 6, 8]);
        assert_eq!(d.iter().map(Detail::cells).collect::<Vec<_>>(), vec![3, 4, 5]);
        assert_eq!(Detail::of(9), Detail::of(2));
    }

    #[test]
    fn the_direction_is_the_line_after_its_comment_and_straight_down_without_one() {
        let d = direction_in("Foo\n\n// Rain or Snow direction\n0.196116 -0.980581 0\n\n// AI Info\n");
        assert!((d[0] - 0.196116).abs() < 1e-5 && (d[1] + 0.980581).abs() < 1e-5 && d[2] == 0.0);
        assert_eq!(direction_in("// Rain or Snow direction\n0 -1 0\n"), [0.0, -1.0, 0.0]);
        assert_eq!(direction_in("nothing\n"), [0.0, -1.0, 0.0]);
        // Unit length from any length
        let d = direction_in("// Rain or Snow direction\n0 -2 0\n");
        assert_eq!(d, [0.0, -1.0, 0.0]);
    }

    #[test]
    fn a_boxs_top_starts_the_weather_unless_it_is_under_a_thousand_tall() {
        let tall = Area::boxed([0.0, 100.0, 0.0], [10.0, 2100.0, 10.0]);
        assert_eq!(tall.plane, 2100.0);
        let flat = Area::boxed([0.0, 30967.0, 0.0], [10.0, 30967.0, 10.0]);
        assert_eq!(flat.plane, 31967.0);
    }

    #[test]
    fn a_map_weather_box_starts_the_weather_at_its_own_height_and_the_slant_counts_from_the_room_floor() {
        // RM15: the flat box at 30967, the room's floor at 28527, wind (0.196, -0.981, 0): tan 0.2
        let area = Area::mapped([18217.0, 30967.0, 0.0], [23417.0, 30967.0, 1000.0], 28527.0);
        assert_eq!(area.plane, 30967.0);
        let dir = [0.196116, -0.980581, 0.0];
        let cols = columns(1, &area, 6, dir, &mut Rng::new(3), &|_, _, _, _| Some(2440.0 / 0.980581));
        let lo = cols.iter().map(|c| c.start[0]).fold(f32::MAX, f32::min);
        // The box moved upwind by 0.2 x (30967 - 28527) = 488
        assert!(lo >= 18217.0 - 488.1 && lo < 18217.0 - 488.0 + 50.0, "{lo}");
    }

    #[test]
    fn columns_start_on_the_plane_inside_the_box_and_land_where_the_ray_does() {
        let area = Area::boxed([0.0, 0.0, 0.0], [1000.0, 2000.0, 1000.0]);
        let cols = columns(7, &area, 3, [0.0, -1.0, 0.0], &mut Rng::new(5), &flat_ground);
        assert_eq!(cols.len(), 300);
        for c in &cols {
            assert_eq!(c.room, 7);
            assert_eq!(c.start[1], 2000.0);
            assert!(c.start[0] >= 0.0 && c.start[0] <= 1000.0 && c.start[2] >= 0.0 && c.start[2] <= 1000.0);
            assert!(c.end[1].abs() < 1e-3);
            assert!((c.length() - 2000.0).abs() < 1e-2);
        }
        // A ray that hits nothing leaves no column
        assert!(columns(7, &area, 3, [0.0, -1.0, 0.0], &mut Rng::new(5), &|_, _, _, _| None).is_empty());
    }

    #[test]
    fn a_slanting_fall_starts_up_the_wind_so_it_lands_in_the_box() {
        let area = Area::boxed([0.0, 0.0, 0.0], [1000.0, 2000.0, 1000.0]);
        let dir = [0.196116, -0.980581, 0.0];
        for c in columns(1, &area, 6, dir, &mut Rng::new(9), &flat_ground) {
            // It falls 2000 down, which is 2000 * tan(angle) sideways
            let over = 2000.0 * dir[0] / -dir[1];
            assert!(c.start[0] >= -over - 1e-2 && c.start[0] <= 1000.0 - over + 1e-2);
            assert!(c.end[0] >= -1e-2 && c.end[0] <= 1000.0 + 1e-2, "landed at {}", c.end[0]);
        }
    }

    #[test]
    fn drops_fall_along_their_columns_and_start_over_when_they_land() {
        let area = Area::boxed([0.0, 0.0, 0.0], [4000.0, 2000.0, 4000.0]);
        let mut w = Weather::new(&[(1, 2, area)], [0.0, -1.0, 0.0], &flat_ground);
        assert!(w.rain && !w.is_empty());
        w.update(0.01, [2000.0, 100.0, 2000.0], FWD, 1);
        assert!(w.pieces().count() > 400 && w.pieces().count() <= 500, "{}", w.pieces().count());
        let before: Vec<f32> = w.pieces().map(|p| p.at[1]).collect();
        w.update(0.1, [2000.0, 100.0, 2000.0], FWD, 1);
        let after: Vec<f32> = w.pieces().map(|p| p.at[1]).collect();
        // Every drop that did not land fell 300 units
        let fell = before.iter().zip(&after).filter(|(b, a)| (*b - *a - 300.0).abs() < 1e-2).count();
        assert!(fell > 300, "{fell} fell");
        for p in w.pieces() {
            assert!(p.at[1] >= -1e-2 && p.at[1] <= 2000.0 + 1e-2);
        }
        // Running on makes splashes, never more than the detail's pool, each gone by its largest
        let mut most = 0;
        for _ in 0..600 {
            w.update(0.02, [2000.0, 100.0, 2000.0], FWD, 1);
            most = most.max(w.splashes().count());
            assert!(w.splashes().all(|s| s.scale < SPLASH_LARGEST && s.at[1].abs() < 1e-3));
        }
        assert!(most > 0 && most <= 6, "{most}");
    }

    // RM15's splashes landed full sized at once: a splash starts at nothing and grows
    #[test]
    fn a_splash_starts_at_nothing() {
        let mut w = Weather::new(&[(1, 2, Area::boxed([0.0, 0.0, 0.0], [4000.0, 2000.0, 4000.0]))], [0.0, -1.0, 0.0], &flat_ground);
        w.update(0.01, [2000.0, 100.0, 2000.0], FWD, 1);
        let detail = Detail::of(1);
        for k in 0..w.columns.len() {
            w.land(k, &detail);
            if w.splashes().count() > 0 {
                break;
            }
        }
        assert!(w.splashes().all(|s| s.scale == 0.0), "{:?}", w.splashes().collect::<Vec<_>>());
        assert!(w.splashes().count() > 0);
    }

    #[test]
    fn snow_falls_at_three_hundred_a_second_and_has_no_splash() {
        let area = Area::boxed([0.0, 0.0, 0.0], [1000.0, 2000.0, 1000.0]);
        let area = Area::boxed([0.0, 0.0, 0.0], [1500.0, 2000.0, 1500.0]);
        let mut w = Weather::new(&[(1, 6, area)], [0.0, -1.0, 0.0], &flat_ground);
        assert!(!w.rain);
        w.update(0.01, [500.0, 100.0, 500.0], FWD, 2);
        // One flake for each column of the window, 600 at the most: the box has 9000 columns
        assert_eq!(w.pieces().count(), 600);
        let before: Vec<f32> = w.pieces().map(|p| p.at[1]).collect();
        w.update(1.0, [500.0, 100.0, 500.0], FWD, 2);
        let fell = before.iter().zip(w.pieces()).filter(|(b, a)| (*b - a.at[1] - 300.0).abs() < 1e-2).count();
        assert!(fell > 400, "{fell} fell");
        assert_eq!(w.splashes().count(), 0);
    }

    #[test]
    fn a_restarted_flake_starts_over_the_view_not_at_the_top_of_a_tall_column() {
        let area = Area::boxed([0.0, 0.0, 0.0], [1000.0, 20000.0, 1000.0]);
        let mut w = Weather::new(&[(1, 6, area)], [0.0, -1.0, 0.0], &flat_ground);
        // The view at 15000: 800 over it is 4200 down from 20000, 0.21 of the way
        let along = w.restart(0, 15000.0);
        let c = w.columns()[0];
        let t = along / c.length();
        assert!(t >= 0.21 - 1e-3 && t <= 0.31 + 1e-3, "{t}");
        // A view high over the start leaves it at the start
        let along = w.restart(0, 40000.0);
        assert!(along / c.length() <= 0.1 + 1e-3);
    }

    #[test]
    fn the_window_is_centred_ahead_of_the_eye_and_has_one_flake_for_each_column_up_to_the_cap() {
        let a = Area::boxed([0.0, 0.0, 0.0], [20000.0, 2000.0, 1000.0]);
        let mut w = Weather::new(&[(1, 3, a)], [0.0, -1.0, 0.0], &flat_ground);
        assert_eq!(w.columns().len(), 6000);
        // Detail 0 (radius 400, 7 x 7 cells of 200): looking along +x from x 5000 the window is
        // centred on 5400, so every piece starts within 3.5 cells of that
        w.update(0.01, [5000.0, 100.0, 500.0], [1.0, 0.0, 0.0], 0);
        assert!(w.pieces().count() > 0 && w.pieces().count() <= 400);
        assert!(w.pieces().all(|p| p.at[0] > 5400.0 - 3.0 * CELL - CELL && p.at[0] < 5400.0 + 3.0 * CELL + CELL));
        // Looking back along -x the window moves to the other side of the eye
        w.update(0.01, [5000.0, 100.0, 500.0], [-1.0, 0.0, 0.0], 0);
        assert!(w.pieces().all(|p| p.at[0] > 4600.0 - 3.0 * CELL - CELL && p.at[0] < 4600.0 + 3.0 * CELL + CELL));
        // A box far from the window has nothing in it
        w.update(0.01, [-9000.0, 100.0, 500.0], [1.0, 0.0, 0.0], 0);
        assert_eq!(w.pieces().count(), 0);
    }

    #[test]
    fn when_the_window_has_more_columns_than_the_cap_the_flakes_spread_over_all_of_it() {
        let a = Area::boxed([0.0, 0.0, 0.0], [10000.0, 2000.0, 10000.0]);
        let mut w = Weather::new(&[(1, 6, a)], [0.0, -1.0, 0.0], &flat_ground);
        w.update(0.0, [5000.0, 100.0, 5000.0], FWD, 2);
        let xs: Vec<f32> = w.pieces().map(|p| p.at[0]).collect();
        assert_eq!(xs.len(), 600);
        // The window is centred on 5800 and 2200 wide: flakes near both of its sides
        assert!(xs.iter().any(|&x| x < 5800.0 - 800.0) && xs.iter().any(|&x| x > 5800.0 + 800.0));
    }

    #[test]
    fn a_columns_drop_goes_on_where_it_was_when_the_window_returns() {
        let a = Area::boxed([0.0, 0.0, 0.0], [20000.0, 2000.0, 1000.0]);
        let mut w = Weather::new(&[(1, 2, a)], [0.0, -1.0, 0.0], &flat_ground);
        w.update(0.01, [5000.0, 100.0, 500.0], FWD, 0);
        let first: Vec<V3> = w.pieces().map(|p| p.at).collect();
        assert!(!first.is_empty());
        w.update(0.0, [5000.0, 100.0, 500.0], FWD, 0);
        assert_eq!(first, w.pieces().map(|p| p.at).collect::<Vec<_>>());
    }

    #[test]
    fn the_last_weather_room_in_the_list_picks_rain_or_snow() {
        let a = Area::boxed([0.0, 0.0, 0.0], [1000.0, 2000.0, 1000.0]);
        assert!(Weather::new(&[(1, 6, a), (2, 2, a)], [0.0, -1.0, 0.0], &flat_ground).rain);
        assert!(!Weather::new(&[(1, 2, a), (2, 5, a)], [0.0, -1.0, 0.0], &flat_ground).rain);
    }

    #[test]
    fn a_level_with_none_has_nothing_to_draw() {
        let mut w = Weather::none();
        w.update(0.1, [0.0; 3], FWD, 1);
        assert!(w.built && w.is_empty() && w.pieces().count() == 0);
    }

    #[test]
    fn the_weather_rooms_of_a_missions_flags_are_listed_by_number() {
        let flags: HashMap<u32, u32> = [(504, 1035), (506, 11), (600, 1035), (500, 0x400)].into_iter().collect();
        assert_eq!(weather_rooms(&flags), vec![(500, 6), (504, 6), (600, 6)]);
    }

    // The mission files of the game: RM15 is the heaviest snow in five rooms, RM08 medium rain
    fn mission_text(name: &str) -> Option<String> {
        let file = crate::mission::named(name, crate::mission::Difficulty::Medium)?;
        let bytes = std::fs::read(crate::mission::definition(&file)?).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    #[test]
    fn rm15s_flags_give_heavy_snow_in_its_five_rooms_falling_a_little_across() {
        let Some(text) = mission_text("rm15") else {
            eprintln!("skipping: no game data");
            return;
        };
        let rooms = weather_rooms(&crate::mission::room_flags_in(&text));
        assert_eq!(rooms.iter().map(|r| r.0).collect::<Vec<_>>(), vec![500, 502, 504, 507, 600]);
        assert!(rooms.iter().all(|r| r.1 == 6 && !is_rain(r.1)));
        let d = direction_in(&text);
        assert!((d[0] - 0.196).abs() < 1e-3 && (d[1] + 0.981).abs() < 1e-3 && d[2] == 0.0, "{d:?}");
    }

    #[test]
    fn rm08s_flags_give_medium_rain_and_rm01s_light_rain() {
        let (Some(rm08), Some(rm01)) = (mission_text("rm08"), mission_text("rm01")) else {
            eprintln!("skipping: no game data");
            return;
        };
        let rooms = weather_rooms(&crate::mission::room_flags_in(&rm08));
        assert_eq!(rooms.len(), 14);
        assert!(rooms.iter().all(|r| r.1 == 2 && is_rain(r.1)));
        let rooms = weather_rooms(&crate::mission::room_flags_in(&rm01));
        assert_eq!(rooms, vec![(200, 1), (201, 1)]);
        assert_eq!(direction_in(&rm08), [0.0, -1.0, 0.0]);
    }

    // The weather a mission puts on its level, as the game builds it: (room, columns kept) in the
    // order of the level's room list, and all the columns
    fn fallen(map: &str, mission: &str) -> Option<(Vec<(u32, usize)>, Vec<Column>)> {
        let (path, text) = (std::path::Path::new(map), mission_text(mission));
        let (Some(text), true) = (text, path.exists()) else {
            eprintln!("skipping: no game data");
            return None;
        };
        let level = crate::map::read(path).expect("the level loads");
        let visibility = crate::visibility::Visibility::new(&level);
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let sht = crate::sht::read_with_planes(path, &level).ok();
        let floors = |n: u32| sht.as_ref().and_then(|s| s.rooms.iter().find(|r| r.number() == Some(n)));
        let mut rooms: Vec<(usize, u32, u8, Area)> = weather_rooms(&crate::mission::room_flags_in(&text))
            .into_iter()
            .filter_map(|(n, k)| visibility.index_of(n).and_then(|i| Some((i, n, k, Area::of_room(&level.rooms.rooms[i], floors(n))?))))
            .collect();
        rooms.sort_by_key(|r| r.0);
        let list: Vec<(u32, u8, Area)> = rooms.into_iter().map(|(_, n, k, a)| (n, k, a)).collect();
        let w = Weather::new(&list, direction_in(&text), &|room, o, d, max| landing(&visibility, &world, room, o, d, max));
        let kept = list.iter().map(|r| (r.0, w.columns().iter().filter(|c| c.room == r.0).count())).collect();
        Some((kept, w.columns().to_vec()))
    }

    #[test]
    fn no_snow_falls_on_the_lodges_inside_stairs() {
        let Some((_, columns)) = fallen("data/map/rm10/rm10.map", "rm10") else { return };
        // The stairs up from the billiard room, under their own ceiling and the roof
        let inside = |c: &&Column| (33760.0..34260.0).contains(&c.end[0]) && (30400.0..30550.0).contains(&c.end[2]) && c.end[1] < 33000.0;
        assert_eq!(columns.iter().filter(inside).count(), 0);
        assert!(columns.len() > 1000, "it still snows outside: {}", columns.len());
    }

    #[test]
    fn rm15_keeps_as_many_columns_as_the_original() {
        let Some((kept, all)) = fallen("data/map/rm15/rm15.map", "rm15") else { return };
        // Counted in the running original: 69241 in its five rooms. The spots are chance, so within
        // two in a hundred; counting every room's faces kept 79995
        assert_eq!(kept.len(), 5);
        assert!((all.len() as f32 - 69241.0).abs() < 69241.0 * 0.02, "{} columns: {kept:?}", all.len());
    }

    #[test]
    fn rm04_keeps_as_many_columns_as_the_original() {
        let Some((kept, all)) = fallen("data/map/rm04/rm04.map", "rm04") else { return };
        // Counted in the running original: 26144 in its 47 rooms, within two in a hundred. The box round
        // every level volume of a room kept 37675
        assert_eq!(kept.len(), 47);
        assert!((all.len() as f32 - 26144.0).abs() < 26144.0 * 0.02, "{} columns: {kept:?}", all.len());
    }
}
