//! Mission vehicles: the reader of a vehicle's file (`actor/*.vcl`) and the geometry they are
//! driven and walked round by. What a game does with them is `sim::vehicle`.

use std::f32::consts::PI;

use anyhow::{bail, Context, Result};

type V3 = [f32; 3];

/// Why a vehicle stops for good
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    RouteOver,
    DriverDown,
    EngineDead,
    /// Both front wheels burst
    Tires,
    Destroyed,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::RouteOver => "route_over",
            Why::DriverDown => "driver_down",
            Why::EngineDead => "engine_dead",
            Why::Tires => "tires",
            Why::Destroyed => "destroyed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// For its passengers
    #[default]
    Boarding,
    Driving,
    Braking(Why),
    Stopped(Why),
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Boarding => "boarding",
            State::Driving => "driving",
            State::Braking(_) => "braking",
            State::Stopped(_) => "stopped",
        }
    }

    /// One number for the wire and the checksum. The reasons added later come after the first ones, which keep theirs
    pub fn code(self) -> u8 {
        match self {
            State::Boarding => 0,
            State::Driving => 1,
            State::Braking(w) => [2, 3, 6, 7, 8][w as usize],
            State::Stopped(w) => [4, 5, 9, 10, 11][w as usize],
        }
    }

    pub fn of_code(code: u8) -> Option<State> {
        let all = [Why::RouteOver, Why::DriverDown, Why::EngineDead, Why::Tires, Why::Destroyed];
        [State::Boarding, State::Driving].into_iter().chain(all.iter().flat_map(|&w| [State::Braking(w), State::Stopped(w)])).find(|s| s.code() == code)
    }
}

/// A vehicle as a client is told of it
#[derive(Clone, Debug, PartialEq)]
pub struct CarSnap {
    pub at: V3,
    pub yaw: f32,
    pub up: V3,
    pub speed: f32,
    pub wheel: f32,
    /// `State::code`
    pub state: u8,
    pub waiting: bool,
    pub seats: Vec<Option<u16>>,
    pub broken: Vec<bool>,
    pub engine_dead: bool,
    pub destroyed: bool,
    /// A dead driver leans on the horn
    pub horn: bool,
    /// Its wheels burst
    pub burst: Vec<bool>,
}

/// A seat: where its man gets out, and where he sits, both in the vehicle's own axes
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seat {
    pub exit: V3,
    pub at: V3,
}

/// A wheel: its models, its place in the vehicle's axes, and its turn about the upright in degrees
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wheel {
    pub model: String,
    pub damaged: String,
    pub at: V3,
    pub turn: f32,
}

/// A pane of glass fixed to the vehicle
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glass {
    /// Its kind, as the level's glass is numbered
    pub kind: u32,
    pub model: String,
    pub at: V3,
    pub turn: f32,
}

/// What a vehicle's file says of it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub cruise: f32,
    pub under_attack: f32,
    pub acceleration: f32,
    pub deceleration: f32,
    /// How near a seat's exit a passenger boards
    pub activation: f32,
    pub armor: f32,
    pub tire_armor: f32,
    /// Each engine's box, by two corners
    pub engines: Vec<(V3, V3)>,
    pub hit_sound: String,
    pub run_sound: String,
    pub min_distance: f32,
    pub max_distance: f32,
    pub model: String,
    pub damaged: String,
    /// Front wheels first
    pub wheels: Vec<Wheel>,
    pub glass: Vec<Glass>,
    pub seats: Vec<Seat>,
}

/// The values of a vehicle's file, in the file's order; comments follow values after `//`
pub fn parse_vcl(text: &str) -> Result<Spec> {
    let mut words = text.lines().flat_map(|l| l.split("//").next().unwrap_or("").split_whitespace());
    let mut word = |what: &str| words.next().with_context(|| format!("the file ends before {what}"));
    macro_rules! number {
        ($what:expr) => {{
            let w = word($what)?;
            w.parse::<f32>().with_context(|| format!("{}: \"{w}\" is no number", $what))?
        }};
    }
    macro_rules! count {
        ($what:expr) => {{
            let w = word($what)?;
            w.parse::<usize>().with_context(|| format!("{}: \"{w}\" is no count", $what))?
        }};
    }
    macro_rules! place {
        ($what:expr) => {
            [number!($what), number!($what), number!($what)]
        };
    }
    let mut spec = Spec {
        cruise: number!("the cruising speed"),
        under_attack: number!("the under-attack speed"),
        acceleration: number!("the acceleration"),
        deceleration: number!("the deceleration"),
        activation: number!("the activation distance"),
        armor: number!("the armor"),
        tire_armor: number!("the tire armor"),
        ..Spec::default()
    };
    for _ in 0..count!("the number of engines") {
        spec.engines.push((place!("an engine's corner"), place!("an engine's corner")));
    }
    spec.hit_sound = word("the hit sound")?.to_string();
    spec.run_sound = word("the operating sound")?.to_string();
    spec.min_distance = number!("the nearest sound distance");
    spec.max_distance = number!("the farthest sound distance");
    spec.model = word("the model")?.to_string();
    spec.damaged = word("the damaged model")?.to_string();
    for _ in 0..count!("the number of wheels") {
        spec.wheels.push(Wheel {
            model: word("a wheel's model")?.to_string(),
            damaged: word("a wheel's damaged model")?.to_string(),
            at: place!("a wheel's place"),
            turn: number!("a wheel's turn"),
        });
    }
    for _ in 0..count!("the number of accessories") {
        let kind = word("an accessory")?.trim_matches('"');
        if !kind.eq_ignore_ascii_case("glass") {
            bail!("no such accessory as \"{kind}\"");
        }
        let kind = count!("the glass's kind") as u32;
        spec.glass.push(Glass { kind, model: word("the glass's model")?.to_string(), at: place!("the glass's place"), turn: number!("the glass's turn") });
    }
    for _ in 0..count!("the number of seats") {
        spec.seats.push(Seat { exit: place!("a seat's exit"), at: place!("a seat's place") });
    }
    Ok(spec)
}

/// A mission's heading, its low byte in 256ths of a turn, in radians from +z towards +x
pub fn heading(byte: u8) -> f32 {
    byte as f32 * PI / 128.0
}

/// The way a vehicle faces
pub fn forward(yaw: f32) -> V3 {
    [yaw.sin(), 0.0, yaw.cos()]
}

/// A place in the axes of a vehicle at `at` facing `yaw`, on the map
pub fn to_world(at: V3, yaw: f32, local: V3) -> V3 {
    let (s, c) = yaw.sin_cos();
    [at[0] + local[0] * c + local[2] * s, at[1] + local[1], at[2] - local[0] * s + local[2] * c]
}

/// `to_world` the other way round
pub fn to_local(at: V3, yaw: f32, world: V3) -> V3 {
    let (s, c) = yaw.sin_cos();
    let d = [world[0] - at[0], world[1] - at[1], world[2] - at[2]];
    [d[0] * c - d[2] * s, d[1], d[0] * s + d[2] * c]
}

/// Where a vehicle stands: its place, its heading, and the floor's normal its body tilts to
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub at: V3,
    pub yaw: f32,
    pub up: V3,
}

/// `v` turned by the turn that takes the upright onto `up` (a unit vector), or back
fn tilt(v: V3, up: V3, back: bool) -> V3 {
    // Rodrigues' turn about upright x up, whose sine is the axis's length and cosine up.y
    let k = [up[2], 0.0, -up[0]];
    let sine = k[0].hypot(k[2]);
    if sine < NO_SEGMENT {
        return v;
    }
    let k = [k[0] / sine, 0.0, k[2] / sine];
    let (cos, sine) = (up[1], if back { -sine } else { sine });
    let cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
    let dot = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
    std::array::from_fn(|i| v[i] * cos + cross[i] * sine + k[i] * dot * (1.0 - cos))
}

impl Pose {
    /// A direction in the vehicle's axes, on the map
    pub fn turn(&self, v: V3) -> V3 {
        tilt(to_world([0.0; 3], self.yaw, v), self.up, false)
    }

    /// A direction on the map, in the vehicle's axes
    pub fn unturn(&self, v: V3) -> V3 {
        to_local([0.0; 3], self.yaw, tilt(v, self.up, true))
    }

    pub fn world(&self, local: V3) -> V3 {
        let v = self.turn(local);
        [self.at[0] + v[0], self.at[1] + v[1], self.at[2] + v[2]]
    }

    pub fn local(&self, world: V3) -> V3 {
        self.unturn([world[0] - self.at[0], world[1] - self.at[1], world[2] - self.at[2]])
    }
}

/// A segment shorter than this is passed over
const NO_SEGMENT: f32 = 0.0001;

/// The point a vehicle at `from` steers at, `ahead` along its path: `next` is the waypoint it is
/// on, moved on past every segment the point falls beyond. None past the last waypoint.
pub fn look_ahead(from: V3, path: &[V3], next: &mut usize, ahead: f32) -> Option<V3> {
    let mut left = ahead;
    while *next < path.len() {
        let b = path[*next];
        let a = if *next == 0 { from } else { path[*next - 1] };
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let length = dx.hypot(dz);
        if length < NO_SEGMENT {
            *next += 1;
            continue;
        }
        let q = [from[0] + dx / length * left, from[2] + dz / length * left];
        let t = ((q[0] - a[0]) * dx + (q[1] - a[2]) * dz) / (length * length);
        if t <= 1.0 {
            return Some([a[0] + dx * t, b[1], a[2] + dz * t]);
        }
        *next += 1;
        left -= (t - 1.0) * length;
    }
    None
}

/// The signed flat angle from the way a vehicle faces to the way to `to`
pub fn bearing(from: V3, yaw: f32, to: V3) -> f32 {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    if dx.abs() < NO_SEGMENT && dz.abs() < NO_SEGMENT {
        return 0.0;
    }
    let turn = dx.atan2(dz) - yaw;
    (turn + PI).rem_euclid(2.0 * PI) - PI
}

/// How far out from a box's corner, on both axes, a man walking round it goes
pub const CORNER_OUT: f32 = 85.0;
/// The most corners one way round has
const CORNERS: usize = 6;

/// A vehicle's footprint in its own axes: (x, z) least and most
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Footprint {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Footprint {
    /// Whether (x, z) is in the footprint grown by `by`
    pub fn holds(&self, p: [f32; 2], by: f32) -> bool {
        p[0] > self.min[0] - by && p[0] < self.max[0] + by && p[1] > self.min[1] - by && p[1] < self.max[1] + by
    }

    fn corners(&self) -> [[f32; 2]; 4] {
        [self.min, [self.max[0], self.min[1]], self.max, [self.min[0], self.max[1]]]
    }

    /// The side the way from `from` to `to` crosses nearest `from`
    fn crossed(&self, from: [f32; 2], to: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
        let c = self.corners();
        (0..4).filter_map(|k| {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            let (r, s) = ([to[0] - from[0], to[1] - from[1]], [b[0] - a[0], b[1] - a[1]]);
            let cross = r[0] * s[1] - r[1] * s[0];
            if cross == 0.0 {
                return None;
            }
            let d = [a[0] - from[0], a[1] - from[1]];
            let t = (d[0] * s[1] - d[1] * s[0]) / cross;
            let u = (d[0] * r[1] - d[1] * r[0]) / cross;
            ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, a, b))
        }).min_by(|x, y| x.0.total_cmp(&y.0)).map(|(_, a, b)| (a, b))
    }

    /// The next corner point on the way from `from` to `to`, none where the way crosses no side
    fn corner(&self, from: [f32; 2], to: [f32; 2], by: f32) -> Option<[f32; 2]> {
        let (a, b) = self.crossed(from, to)?;
        let far = |p: [f32; 2]| (p[0] - to[0]).powi(2) + (p[1] - to[1]).powi(2);
        let (near, other) = if far(a) <= far(b) { (a, b) } else { (b, a) };
        let length = (near[0] - other[0]).hypot(near[1] - other[1]);
        if length < NO_SEGMENT {
            return None;
        }
        let along = [(near[0] - other[0]) / length, (near[1] - other[1]) / length];
        // Out from the side, on the walker's side of it
        let mut out = [along[1], -along[0]];
        if (from[0] - other[0]) * out[0] + (from[1] - other[1]) * out[1] < 0.0 {
            out = [-out[0], -out[1]];
        }
        Some([near[0] + (along[0] + out[0]) * by, near[1] + (along[1] + out[1]) * by])
    }

    /// The corner points a man walks from `from` to reach `to` round the footprint, `by` out from it
    pub fn round(&self, from: [f32; 2], to: [f32; 2], by: f32) -> Vec<[f32; 2]> {
        let mut out: Vec<[f32; 2]> = Vec::new();
        let mut at = from;
        while out.len() < CORNERS {
            let Some(next) = self.corner(at, to, by).filter(|&c| out.last() != Some(&c)) else { break };
            out.push(next);
            at = next;
        }
        out
    }

    /// Round it from the end of the side he meets that is farther from `to`, on past each corner until the way is free of it
    pub fn round_other(&self, from: [f32; 2], to: [f32; 2], by: f32) -> Vec<[f32; 2]> {
        let Some((a, b)) = self.crossed(from, to) else { return Vec::new() };
        let far = |p: [f32; 2]| (p[0] - to[0]).powi(2) + (p[1] - to[1]).powi(2);
        let (near, other) = if far(a) <= far(b) { (a, b) } else { (b, a) };
        let c = self.corners();
        let Some(mut k) = c.iter().position(|&p| p == other) else { return Vec::new() };
        let step = if c[(k + 1) % 4] == near { 3 } else { 1 };
        let mut out = Vec::new();
        while out.len() < c.len() {
            let p = [0, 1].map(|n| c[k][n] + if c[k][n] == self.max[n] { by } else { -by });
            out.push(p);
            if self.crossed(p, to).is_none() {
                return out;
            }
            k = (k + step) % 4;
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VCL: &str = "300\t\t// Cruising Speed\r\n600 // Under Attack Speed\r\n100\r\n200\r\n// Common\r\n100 // Activation\r\n800\r\n100\r\n// Engines\r\n1 // Number engines\r\n-84.0 60.3 197.38\t\r\n84.0 108.0 281.7\r\n\r\nC_HIT.WAV // Hit\r\nL_RUN.wav \t\t// Operating\r\n1000.0\r\n10000.0\r\nbus.rob // Model\r\nnone.rob\r\n2\r\n// NOTE\r\nwheel.qob   \tnone.qob\r\n\t\t-114.18  47.9 418.0  0.0\t// place\r\nwheel.qob none.qob\r\n 114.18  47.9 418.0  180.0\r\n1 // Accessory Count\r\n// <glass> <0 == standard>\r\n\"glass\"\t\t3\tpane.rob\t\t68.6\t 235.77 377.75 0.0\r\n2 // seats\r\n-180.0 0.0 305.98 // out\r\n-72.5 82.0 370.98 //was: -72.5 82.0 320.98\t\t// rest\r\n180.0 0.0 305.98\r\n72.5 82.0 370.98\r\n";

    #[test]
    fn a_vehicle_file_is_read_in_its_order() {
        let v = parse_vcl(VCL).unwrap();
        assert_eq!((v.cruise, v.under_attack, v.acceleration, v.deceleration), (300.0, 600.0, 100.0, 200.0));
        assert_eq!((v.activation, v.armor, v.tire_armor), (100.0, 800.0, 100.0));
        assert_eq!(v.engines, [([-84.0, 60.3, 197.38], [84.0, 108.0, 281.7])]);
        assert_eq!((v.hit_sound.as_str(), v.run_sound.as_str()), ("C_HIT.WAV", "L_RUN.wav"));
        assert_eq!((v.min_distance, v.max_distance), (1000.0, 10000.0));
        assert_eq!((v.model.as_str(), v.damaged.as_str()), ("bus.rob", "none.rob"));
        assert_eq!(v.wheels.len(), 2);
        assert_eq!(v.wheels[1], Wheel { model: "wheel.qob".into(), damaged: "none.qob".into(), at: [114.18, 47.9, 418.0], turn: 180.0 });
        assert_eq!(v.glass, [Glass { kind: 3, model: "pane.rob".into(), at: [68.6, 235.77, 377.75], turn: 0.0 }]);
        assert_eq!(v.seats, [Seat { exit: [-180.0, 0.0, 305.98], at: [-72.5, 82.0, 370.98] }, Seat { exit: [180.0, 0.0, 305.98], at: [72.5, 82.0, 370.98] }]);
    }

    #[test]
    fn the_way_round_by_the_other_end_goes_on_until_it_is_free_of_the_box() {
        let car = Footprint { min: [-100.0, -300.0], max: [100.0, 300.0] };
        assert_eq!(car.round([200.0, 100.0], [-200.0, 200.0], CORNER_OUT), [[185.0, 385.0], [-185.0, 385.0]]);
        assert_eq!(car.round_other([200.0, 100.0], [-200.0, 200.0], CORNER_OUT), [[185.0, -385.0], [-185.0, -385.0]]);
        assert_eq!(car.round_other([200.0, 100.0], [200.0, 900.0], CORNER_OUT), Vec::<[f32; 2]>::new());
    }

    #[test]
    fn a_cut_off_vehicle_file_is_refused() {
        assert!(parse_vcl("300 600 100").is_err());
    }

    /// Every drivable vehicle's file of the game reads
    #[test]
    fn the_games_vehicle_files_read() {
        let mut n = 0;
        for path in crate::gamedata::list("data/actor") {
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vcl")) {
                continue;
            }
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            parse_vcl(&text).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            n += 1;
        }
        println!("{n} vehicle files");
    }

    fn near(a: V3, b: V3, by: f32) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() <= by)
    }

    #[test]
    fn a_heading_is_in_256ths_of_a_turn_and_local_places_turn_with_it() {
        assert_eq!(heading(64), PI / 2.0);
        // The bus of BT04: its first seat's exit
        let at = to_world([13589.7, 34778.2, 25153.1], heading(130), [-180.0, 0.0, 305.98]);
        assert!(near(at, [13754.5, 34778.2, 24838.7], 0.5), "{at:?}");
        assert!(near(to_local([13589.7, 34778.2, 25153.1], heading(130), at), [-180.0, 0.0, 305.98], 0.01));
    }

    #[test]
    fn a_tilted_body_carries_its_places_with_it() {
        let slope = Pose { at: [0.0; 3], yaw: 0.0, up: [0.0, 0.8, 0.6] };
        assert!(near(slope.world([0.0, 100.0, 0.0]), [0.0, 80.0, 60.0], 0.01));
        assert!(near(slope.world([0.0, 0.0, 100.0]), [0.0, -60.0, 80.0], 0.01));
        assert!(near(slope.local(slope.world([10.0, 20.0, 30.0])), [10.0, 20.0, 30.0], 0.01));
    }

    #[test]
    fn the_look_ahead_point_is_on_the_path_and_goes_on_to_the_next_segment() {
        let path = [[0.0, 0.0, 0.0], [0.0, 0.0, 200.0], [300.0, 0.0, 200.0]];
        let mut next = 0;
        // The first point is where it stands: no segment
        assert_eq!(look_ahead([0.0, 0.0, 0.0], &path, &mut next, 130.0), Some([0.0, 0.0, 130.0]));
        assert_eq!(next, 1);
        // 130 ahead of z 100 is 30 past the corner: 100 left on the next segment
        let p = look_ahead([0.0, 0.0, 100.0], &path, &mut next, 130.0).unwrap();
        assert_eq!(next, 2);
        assert!(near(p, [100.0, 0.0, 200.0], 0.01), "{p:?}");
        assert_eq!(look_ahead([250.0, 0.0, 200.0], &path, &mut next, 130.0), None);
    }

    #[test]
    fn the_bearing_is_the_signed_turn_towards_a_point() {
        assert!((bearing([0.0; 3], 0.0, [100.0, 0.0, 100.0]) - PI / 4.0).abs() < 1e-5);
        assert!((bearing([0.0; 3], 0.0, [-100.0, 0.0, 100.0]) + PI / 4.0).abs() < 1e-5);
        assert!((bearing([0.0; 3], PI - 0.1, [0.0, 0.0, -100.0]) - 0.1).abs() < 1e-5);
    }

    #[test]
    fn a_man_walks_round_a_box_by_corner_points_85_out() {
        let bus = Footprint { min: [-139.0, -683.0], max: [138.0, 512.0] };
        // The driver of BT04, from the left of the bus to a point past its front
        assert_eq!(bus.round([-300.0, 100.0], [-44.0, 579.0], CORNER_OUT), [[-224.0, 597.0]]);
        // Clear of it: no corner
        assert_eq!(bus.round([-300.0, 100.0], [-300.0, 900.0], CORNER_OUT), Vec::<[f32; 2]>::new());
        // Straight across near the back: round both its back corners
        assert_eq!(bus.round([-300.0, -600.0], [300.0, -600.0], CORNER_OUT), [[-224.0, -768.0], [223.0, -768.0]]);
    }
}
