//! Doors that open and close.
//!
//! A MAP lists each door twice: as a dynamic object (`RepeatableTouchplate`, with the
//! transform that places it, how it moves and its sounds) and as a small slab in the geometry
//! list, in the door's own space. The slab is the door leaf: a swinging door extends along
//! its local +z from the hinge at the origin, a sliding one along its local -x. Many doors
//! share one model, each with its own transform.
//!
//! How the numbers read, checked against rm11 (swinging) and rm02 (swinging and sliding):
//! - `oneTimeRotation`: the second value of `direction` is the angle the door turns, in
//!   radians, and its sign picks the way; the first is twice that, which is the turning
//!   speed that makes every door take half a second. The hinge is the leaf's local axis
//!   that points up in the world. That is Y for most doors, but 25 doors (rm05, rm06, rm08,
//!   rm10, rm12, rm17) have their model turned on its side, with X up, and the leaf then
//!   extends along local -z from a hinge on X. Nothing in the record names the hinge.
//! - `oneTimeTranslation`: the second value is how far the door slides and the first the
//!   speed in units a second (150 for 115 units, about 0.77 s). The last value and
//!   `velocity` make a world X/Z direction (1,0), (0,1), (-1,0) or (0,-1) that says which
//!   way along the door it goes.

use crate::map::{self, DynamicObjectKind, Map};

type V3 = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Turns about the hinge (the door's local axis that points up in the world, see
    /// `Door::hinge`) by this angle in radians, signed
    Swing { angle: f32 },
    /// Slides along this unit direction, in the world, by this distance
    Slide { dir: V3, distance: f32 },
}

#[derive(Clone, Debug)]
pub struct Door {
    /// This door's own name, like "212_doorknobinterior03"
    pub name: String,
    /// The object in the geometry list that is the door leaf
    pub model: String,
    /// Where that object is in the geometry list
    pub model_index: usize,
    /// Where the leaf's origin is when the door is closed, and its local axes in the world
    pub origin: V3,
    pub axes: [V3; 3],
    pub motion: Motion,
    /// How long it takes to open or close
    pub seconds: f32,
    pub open_sound: String,
    pub close_sound: String,
    /// The portal in the doorway, if one lines up with the leaf, and the rooms it joins
    pub portal: Option<usize>,
    pub rooms: Vec<u32>,
    /// The middle of the leaf in the door's own space
    pub center_local: V3,
}

impl Door {
    /// Which local axis (0 for X, 1 for Y) is the hinge of a swinging door: the one that
    /// points up in the world
    pub fn hinge(&self) -> usize {
        if self.axes[0][1].abs() > self.axes[1][1].abs() { 0 } else { 1 }
    }

    /// A point of the door's own space in the world, with the door `open` of the way (0 to 1)
    pub fn place(&self, p: V3, open: f32) -> V3 {
        let (mut x, mut y, mut z) = (p[0], p[1], p[2]);
        let mut shift = [0.0; 3];
        match self.motion {
            Motion::Swing { angle } => {
                let (s, c) = (angle * open).sin_cos();
                if self.hinge() == 0 {
                    (y, z) = (y * c - z * s, y * s + z * c);
                } else {
                    (x, z) = (x * c + z * s, -x * s + z * c);
                }
            }
            Motion::Slide { dir, distance } => {
                shift = [dir[0] * distance * open, dir[1] * distance * open, dir[2] * distance * open];
            }
        }
        let [ax, ay, az] = self.axes;
        std::array::from_fn(|i| self.origin[i] + ax[i] * x + ay[i] * y + az[i] * z + shift[i])
    }

    /// The point of the door's own space that `place` puts at `p` in the world with the door
    /// `open` of the way: what sticks to the leaf is kept there, and moves with it
    pub fn unplace(&self, p: V3, open: f32) -> V3 {
        let shift = match self.motion {
            Motion::Slide { dir, distance } => [dir[0] * distance * open, dir[1] * distance * open, dir[2] * distance * open],
            Motion::Swing { .. } => [0.0; 3],
        };
        let q: V3 = std::array::from_fn(|i| p[i] - self.origin[i] - shift[i]);
        let along = |a: V3| (q[0] * a[0] + q[1] * a[1] + q[2] * a[2]) / (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).max(1e-9);
        let [ax, ay, az] = self.axes;
        let (mut x, mut y, mut z) = (along(ax), along(ay), along(az));
        if let Motion::Swing { angle } = self.motion {
            // The turn backwards
            let (s, c) = (angle * open).sin_cos();
            if self.hinge() == 0 {
                (y, z) = (y * c + z * s, -y * s + z * c);
            } else {
                (x, z) = (x * c - z * s, x * s + z * c);
            }
        }
        [x, y, z]
    }

    /// The middle of the leaf in the world, with the door `open` this far
    pub fn center(&self, open: f32) -> V3 {
        self.place(self.center_local, open)
    }

    /// The 4x4 column-major matrix that does `place`, for OpenGL
    pub fn matrix(&self, open: f32) -> [f32; 16] {
        let o = self.place([0.0; 3], open);
        let column = |p: V3| -> [f32; 3] {
            let q = self.place(p, open);
            [q[0] - o[0], q[1] - o[1], q[2] - o[2]]
        };
        let (x, y, z) = (column([1.0, 0.0, 0.0]), column([0.0, 1.0, 0.0]), column([0.0, 0.0, 1.0]));
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2], 1.0]
    }
}

/// Every door in the level
pub fn doors(level: &Map) -> Vec<Door> {
    let mut out: Vec<Door> = Vec::new();
    // For each door, the opening its closed leaf stands in, if any
    let mut openings: Vec<Option<usize>> = Vec::new();
    for d in &level.dynamic_objects.dynamic_objects {
        let DynamicObjectKind::RepeatableTouchplate { animation_type, direction, name2, name3, .. } = &d.kind else { continue };
        let Some(model_index) = level.geometries.objects.iter().position(|o| o.name.eq_ignore_ascii_case(&d.name)) else { continue };
        let tm = &d.tm;
        let axes = [
            [tm.x_axis.x, tm.x_axis.y, tm.x_axis.z],
            [tm.y_axis.x, tm.y_axis.y, tm.y_axis.z],
            [tm.z_axis.x, tm.z_axis.y, tm.z_axis.z],
        ];
        let origin = [tm.position.x, tm.position.y, tm.position.z];

        let (motion, seconds) = match animation_type.as_str() {
            "oneTimeRotation" => {
                let angle = direction.y;
                let speed = direction.x.abs();
                (Motion::Swing { angle }, if speed > 1e-3 { angle.abs() / speed } else { 0.5 })
            }
            "oneTimeTranslation" => {
                // Slides along its own width, the way round given by the world X/Z pair
                let toward = [direction.z, 0.0, if let DynamicObjectKind::RepeatableTouchplate { velocity, .. } = &d.kind { *velocity } else { 0.0 }];
                let along = axes[0];
                let sign = if toward[0] * along[0] + toward[2] * along[2] < 0.0 { -1.0 } else { 1.0 };
                let distance = direction.y;
                let speed = direction.x.abs();
                (Motion::Slide { dir: [along[0] * sign, along[1] * sign, along[2] * sign], distance }, if speed > 1e-3 { distance / speed } else { 0.8 })
            }
            _ => continue,
        };

        let mut door = Door {
            name: d.section_name.clone(),
            model: d.name.clone(),
            model_index,
            origin,
            axes,
            motion,
            seconds,
            open_sound: name2.clone(),
            close_sound: name3.clone(),
            portal: None,
            rooms: map::object_room(&d.section_name).into_iter().collect(),
            center_local: [0.0; 3],
        };

        // The portal in the doorway is the one the closed leaf stands in: its middle near the
        // opening's (a pair of leaves sharing a doorway is matched below)
        door.center_local = leaf_center(level, &door);
        let center = door.center(0.0);
        let middle = |p: &map::Portal| {
            let n = p.coordinates.len().max(1) as f32;
            [
                p.coordinates.iter().map(|v| v.x).sum::<f32>() / n,
                p.coordinates.iter().map(|v| v.y).sum::<f32>() / n,
                p.coordinates.iter().map(|v| v.z).sum::<f32>() / n,
            ]
        };
        let dist = |c: V3| ((c[0] - center[0]).powi(2) + (c[1] - center[1]).powi(2) + (c[2] - center[2]).powi(2)).sqrt();
        let nearest = level.portals.portals.iter().enumerate()
            .map(|(i, p)| (i, dist(middle(p))))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = nearest.filter(|&(_, d)| d <= PORTAL_MATCH) {
            let p = &level.portals.portals[i];
            door.portal = Some(i);
            door.rooms = vec![p.room, p.opposite_room];
        }
        out.push(door);
        // The doorway whose opening this leaf stands in, when its middle is off the opening's
        let within = level.portals.portals.iter().enumerate()
            .filter(|(_, p)| in_opening(&p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<V3>>(), center))
            .map(|(i, p)| (i, dist(middle(p))))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        openings.push(within);
    }
    // A pair of leaves that share a doorway (cl01's balcony doors) each fill half of it, their
    // middles off the opening's: two or more leaves standing in the same opening are in it. A
    // single leaf in a wide opening is not taken for its door.
    let unmatched: Vec<Option<usize>> = out.iter().zip(&openings).map(|(d, o)| o.filter(|_| d.portal.is_none())).collect();
    for k in 0..out.len() {
        let Some(i) = unmatched[k] else { continue };
        if unmatched.iter().filter(|&&o| o == Some(i)).count() >= 2 {
            let p = &level.portals.portals[i];
            out[k].portal = Some(i);
            out[k].rooms = vec![p.room, p.opposite_room];
        }
    }
    out
}

/// The latch of a door: the box, in the door's own space, round the small fittings of its model
/// (a knob, a handle), which a shotgun blast breaches the door at. The leaf's big panels are not
/// it. None for a leaf with no such fitting.
pub fn knob(level: &Map, door: &Door) -> Option<(V3, V3)> {
    let object = &level.geometries.objects[door.model_index];
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for od in &object.object_datas {
        let (mut glo, mut ghi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for &(a, b, c) in &od.faces.face_indices {
            for i in [a, b, c] {
                let Some(v) = object.vertices.get(i as usize) else { continue };
                for (k, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                    glo[k] = glo[k].min(x);
                    ghi[k] = ghi[k].max(x);
                }
            }
        }
        if glo[0] > ghi[0] || (0..3).any(|k| ghi[k] - glo[k] > KNOB_SIZE) {
            continue;
        }
        for k in 0..3 {
            lo[k] = lo[k].min(glo[k]);
            hi[k] = hi[k].max(ghi[k]);
        }
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

/// The biggest a fitting's box is across for it to be a knob and not a panel
const KNOB_SIZE: f32 = 40.0;

/// Where a ray from `from` along `dir` first enters the box `knob` of the door, the door standing
/// shut: the distance along it. `slack` fattens the box.
pub fn through_knob(door: &Door, knob: (V3, V3), from: V3, dir: V3, slack: f32) -> Option<f32> {
    let o = door.unplace(from, 0.0);
    let tip = door.unplace([from[0] + dir[0], from[1] + dir[1], from[2] + dir[2]], 0.0);
    let d: V3 = std::array::from_fn(|k| tip[k] - o[k]);
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for k in 0..3 {
        let (lo, hi) = (knob.0[k] - slack, knob.1[k] + slack);
        if d[k].abs() < 1e-6 {
            if o[k] < lo || o[k] > hi {
                return None;
            }
        } else {
            let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    (near <= far).then_some(near)
}

/// How near a portal's middle must be to the closed leaf's for the door to be in it
const PORTAL_MATCH: f32 = 40.0;

/// Whether `p` lies in a standing opening (a portal's polygon): within `PORTAL_MATCH` of its
/// plane, and inside its outline across the plane
fn in_opening(opening: &[V3], p: V3) -> bool {
    if opening.len() < 3 {
        return false;
    }
    // The plane's normal (Newell's method), which a doorway has level
    let mut n = [0.0f32; 3];
    for (k, a) in opening.iter().enumerate() {
        let b = opening[(k + 1) % opening.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-6 || n[1].abs() / len > 0.3 {
        return false;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let a = opening[0];
    if ((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1] + (p[2] - a[2]) * n[2]).abs() > PORTAL_MATCH {
        return false;
    }
    // Across the plane: along its width (level, in the plane) and up
    let across = [-n[2], 0.0, n[0]];
    let along = |q: V3| q[0] * across[0] + q[2] * across[2];
    let (lo, hi) = opening.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(along(*q)), hi.max(along(*q))));
    let (bottom, top) = opening.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q[1]), hi.max(q[1])));
    (lo..=hi).contains(&along(p)) && (bottom..=top).contains(&p[1])
}

/// The middle of the leaf, in the door's own space
fn leaf_center(level: &Map, door: &Door) -> V3 {
    let object = &level.geometries.objects[door.model_index];
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in &object.vertices {
        for (a, x) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[a] = lo[a].min(x);
            hi[a] = hi[a].max(x);
        }
    }
    [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0]
}

/// The door leaf as triangles in the door's own space, with the MAP material of each
pub fn leaf_triangles(level: &Map, door: &Door) -> Vec<([V3; 3], usize)> {
    let object = &level.geometries.objects[door.model_index];
    let mut out = Vec::new();
    for od in &object.object_datas {
        for &(i0, i1, i2) in &od.faces.face_indices {
            let (Some(a), Some(b), Some(c)) = (object.vertices.get(i0 as usize), object.vertices.get(i1 as usize), object.vertices.get(i2 as usize)) else { continue };
            out.push(([[a.x, a.y, a.z], [b.x, b.y, b.z], [c.x, c.y, c.z]], od.material as usize));
        }
    }
    out
}

/// How far short of the opening the leaves' faces may fall on a side and still count as filling it
const COVER_SLACK: f32 = 3.0;

/// How far behind (or in front of) the portal's plane the leaf's face may stand and still count
/// as flush with it
const FLUSH_SLACK: f32 = 2.0;

/// The smallest share of the opening's area that a face must have to be one of the leaf's faces
/// and not a handle or a hinge
const FACE_SHARE: f32 = 0.1;

/// Whether the shut leaves of a doorway cover it for the eye: their big faces, which face along
/// the opening, fill it from side to side and from floor to top (a pair of leaves together), and
/// stand in its plane. A leaf set back from the portal's plane, as Black Ops' are (cl01's door
/// 402 is 9 units behind it, deep in its frame), leaves the doorway's reveals showing on a slant,
/// and the reveals belong to the room beyond: with that room left out, the sky shows there.
///
/// `leaf` is the leaves' triangles and `opening` the corners of the portal. A portal lying flat
/// is left to the old rule, which counts it as covered.
pub fn covers(leaf: &[[V3; 3]], opening: &[V3], slack: f32) -> bool {
    // The opening's normal, by Newell's method
    let mut n = [0.0f32; 3];
    for (i, a) in opening.iter().enumerate() {
        let b = opening[(i + 1) % opening.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let flat = (n[0] * n[0] + n[2] * n[2]).sqrt();
    if len < 1e-6 || flat < 0.7 * len {
        return true;
    }
    let normal = [n[0] / len, n[1] / len, n[2] / len];
    // Along the opening on the horizontal, up, and how far from its plane
    let along = [n[2] / flat, 0.0, -n[0] / flat];
    let sideways = |p: &V3| p[0] * along[0] + p[2] * along[2];
    let up = |p: &V3| p[1];
    let depth = |p: &V3| (p[0] - opening[0][0]) * normal[0] + (p[1] - opening[0][1]) * normal[1] + (p[2] - opening[0][2]) * normal[2];
    let extent = |points: &[V3], axis: &dyn Fn(&V3) -> f32| points.iter().map(axis).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let (opening_across, opening_up) = (extent(opening, &sideways), extent(opening, &up));
    let opening_area = (opening_across.1 - opening_across.0) * (opening_up.1 - opening_up.0);

    // The leaf's faces that face along the opening and are a good share of it
    let mut face_points: Vec<V3> = Vec::new();
    let mut nearest = f32::MAX;
    for t in leaf {
        let (u, v) = ([t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]], [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]]);
        let c = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let area2 = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let facing = (c[0] * normal[0] + c[1] * normal[1] + c[2] * normal[2]).abs();
        if area2 / 2.0 < FACE_SHARE * opening_area || facing < 0.99 * area2 {
            continue;
        }
        nearest = nearest.min(t.iter().map(|p| depth(p).abs()).sum::<f32>() / 3.0);
        face_points.extend(t);
    }
    if face_points.is_empty() {
        return false;
    }
    let fills = [(&sideways as &dyn Fn(&V3) -> f32, opening_across), (&up, opening_up)].iter().all(|(axis, (lo, hi))| {
        let (leaf_lo, leaf_hi) = extent(&face_points, axis);
        leaf_lo <= lo + slack && leaf_hi >= hi - slack
    });
    fills && nearest <= FLUSH_SLACK
}

/// For each portal, whether the doors in it, shut, cover its opening. A portal with no door in
/// it counts as covered.
pub fn covered_portals(level: &Map, doors: &[Door]) -> Vec<bool> {
    let mut leaves: Vec<Vec<[V3; 3]>> = vec![Vec::new(); level.portals.portals.len()];
    for d in doors {
        if let Some(p) = d.portal {
            leaves[p].extend(leaf_triangles(level, d).into_iter().map(|(t, _)| t.map(|v| d.place(v, 0.0))));
        }
    }
    level.portals.portals.iter().zip(leaves).map(|(portal, leaf)| {
        let opening: Vec<V3> = portal.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
        leaf.is_empty() || covers(&leaf, &opening, COVER_SLACK)
    }).collect()
}

/// The portals that shut doors block for drawing: where they cover the opening (see `covers`).
/// Where a door does not, the room beyond is drawn through it, and the door in front of that.
pub fn blocked_for_drawing(blocked: &[bool], covered: &[bool]) -> Vec<bool> {
    blocked.iter().zip(covered).map(|(&b, &c)| b && c).collect()
}

/// Whether the doorway `portal` is shut: every door in it shut (a pair of leaves shares one)
pub fn portal_shut(doors: &[Door], states: &[DoorState], portal: usize) -> bool {
    doors.iter().zip(states).filter(|(d, _)| d.portal == Some(portal)).all(|(_, s)| s.closed())
}

/// How open a door is, and which way it is going
#[derive(Clone, Copy, Debug, Default)]
pub struct DoorState {
    /// 0 closed to 1 open
    pub open: f32,
    /// Where it is heading: true to open, false to close
    pub opening: bool,
}

impl DoorState {
    /// Move `dt` seconds toward the target; true if it moved
    pub fn advance(&mut self, door: &Door, dt: f32) -> bool {
        let target = if self.opening { 1.0 } else { 0.0 };
        if self.open == target {
            return false;
        }
        let step = dt / door.seconds.max(0.05);
        self.open = if self.opening { (self.open + step).min(1.0) } else { (self.open - step).max(0.0) };
        true
    }

    /// Fully closed: nothing can pass or be seen through
    pub fn closed(&self) -> bool {
        self.open <= 0.0 && !self.opening
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn load(path: &str) -> Option<Map> {
        let path = Path::new(path);
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        Some(map::read(path).expect("map loads"))
    }

    // A doorway 100 wide and 200 high in the plane z = 50, as a leaf pair covers or misses it
    fn doorway() -> Vec<V3> {
        vec![[0.0, 0.0, 50.0], [100.0, 0.0, 50.0], [100.0, 200.0, 50.0], [0.0, 200.0, 50.0]]
    }

    // A leaf's big face, as two triangles, in the plane z
    fn leaf(x: (f32, f32), y: (f32, f32), z: f32) -> Vec<[V3; 3]> {
        let (a, b, c, d) = ([x.0, y.0, z], [x.1, y.0, z], [x.1, y.1, z], [x.0, y.1, z]);
        vec![[a, b, c], [a, c, d]]
    }

    #[test]
    fn a_leaf_covers_a_doorway_only_if_it_fills_it_and_stands_in_it() {
        assert!(covers(&leaf((0.0, 100.0), (0.0, 200.0), 50.0), &doorway(), 3.0));
        // A little short at the sides or the top is the frame's gap
        assert!(covers(&leaf((1.0, 99.0), (0.0, 198.0), 51.0), &doorway(), 3.0));
        // Narrower, or lower, and the room behind shows round it
        assert!(!covers(&leaf((10.0, 90.0), (0.0, 200.0), 50.0), &doorway(), 3.0));
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 185.0), 50.0), &doorway(), 3.0));
        assert!(!covers(&[], &doorway(), 3.0));
        // Set back in the doorway, the reveals show beside it, on either side of the plane
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 200.0), 59.0), &doorway(), 3.0));
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 200.0), 41.0), &doorway(), 3.0));
        // A handle is not the leaf: it neither fills the doorway nor sets how far back the leaf is
        let mut with_handle = leaf((0.0, 100.0), (0.0, 200.0), 50.0);
        with_handle.extend(leaf((80.0, 90.0), (90.0, 100.0), 40.0));
        assert!(covers(&with_handle, &doorway(), 3.0));
        assert!(!covers(&leaf((80.0, 90.0), (90.0, 100.0), 50.0), &doorway(), 3.0));
        // Two leaves cover it together
        let mut pair = leaf((0.0, 50.0), (0.0, 200.0), 50.0);
        pair.extend(leaf((50.0, 100.0), (0.0, 200.0), 50.0));
        assert!(covers(&pair, &doorway(), 3.0));
        // A doorway turned about, in the plane x = z, is judged along its own width
        let turn = |p: &V3| [p[0] * 0.7071, p[1], p[0] * 0.7071];
        let turned: Vec<V3> = doorway().iter().map(turn).collect();
        let part = |x: (f32, f32)| -> Vec<[V3; 3]> { leaf(x, (0.0, 200.0), 0.0).iter().map(|t| t.map(|p| turn(&p))).collect() };
        assert!(covers(&part((0.0, 100.0)), &turned, 3.0));
        assert!(!covers(&part((0.0, 80.0)), &turned, 3.0));
        // A portal lying flat is left to the old rule
        assert!(covers(&[], &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]], 3.0));
    }

    #[test]
    fn only_a_covering_door_blocks_for_drawing() {
        assert_eq!(blocked_for_drawing(&[true, true, false, false], &[true, false, true, false]), [true, false, false, false]);
    }

    // cl01's door 402_door01 stands 9 units behind its doorway's plane. Shut, room 402 was left out,
    // and with it the doorway's reveals, so the sky showed beside the leaf.
    #[test]
    fn cl01_door_402_stands_back_from_its_doorway_but_rm11_doors_are_flush() {
        let Some(map) = load("data/map/cl01/cl01.map") else { return };
        let doors = doors(&map);
        let covered = covered_portals(&map, &doors);
        let door = doors.iter().find(|d| d.name == "402_door01").expect("the door");
        let portal = door.portal.expect("it is in a doorway");
        assert!(!covered[portal], "the leaf is set back from the doorway");
        let blocked: Vec<bool> = (0..covered.len()).map(|p| p == portal).collect();
        assert!(!blocked_for_drawing(&blocked, &covered)[portal]);
        // From room 401, the shut door's room is left out by the sight rule, and drawn by the
        // drawing rule
        let vis = crate::visibility::Visibility::new(&map);
        let everywhere = |_: [f32; 3]| [0.0, 0.0, 0.0, 1.0];
        let eye = [25528.0, 33842.0, 33777.0];
        let beside = |blocked: &[bool]| -> Vec<u32> { vis.plan(&map, 401, &[], eye, blocked, &everywhere).children.iter().map(|c| c.room).collect() };
        assert!(!beside(&blocked).contains(&402), "sight is stopped by the shut door");
        assert!(beside(&blocked_for_drawing(&blocked, &covered)).contains(&402), "the room shows round the leaf");

        // On rm11 the doors stand in their doorways' planes, so drawing is as before
        let Some(map) = load("data/map/rm11/rm11.map") else { return };
        let doors = super::doors(&map);
        let covered = covered_portals(&map, &doors);
        let open: Vec<_> = doors.iter().filter_map(|d| d.portal.filter(|&p| !covered[p]).map(|p| (d.name.as_str(), map.portals.portals[p].name.as_str()))).collect();
        assert!(open.is_empty(), "doors that leave gaps on rm11: {open:?}");
    }

    #[test]
    fn a_swinging_door_turns_about_its_hinge() {
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0,
            origin: [100.0, 0.0, 200.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3],
        };
        // Closed, the free end (120 along z) is where it says
        assert_eq!(door.place([0.0, 0.0, 120.0], 0.0), [100.0, 0.0, 320.0]);
        // Open a quarter turn, it points along the x axis instead; the hinge stays put
        let end = door.place([0.0, 0.0, 120.0], 1.0);
        assert!((end[0] - 220.0).abs() < 0.01 && (end[2] - 200.0).abs() < 0.01, "{end:?}");
        assert_eq!(door.place([0.0, 50.0, 0.0], 1.0), [100.0, 50.0, 200.0]);
        // The matrix does the same as place
        let m = door.matrix(1.0);
        let by_matrix = [m[8] * 120.0 + m[12], m[9] * 120.0 + m[13], m[10] * 120.0 + m[14]];
        assert!((by_matrix[0] - end[0]).abs() < 0.01 && (by_matrix[2] - end[2]).abs() < 0.01);
    }

    #[test]
    fn unplace_undoes_place_for_every_motion_and_angle() {
        let swing = |axes| Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [100.0, 5.0, 200.0], axes,
            motion: Motion::Swing { angle: 1.7 }, seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3],
        };
        let upright = swing([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let on_its_side = swing([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]]);
        let slide = Door { motion: Motion::Slide { dir: [0.0, 0.0, 1.0], distance: 90.0 }, ..upright.clone() };
        for door in [upright, on_its_side, slide] {
            for open in [0.0, 0.3, 1.0] {
                let p = [12.0, 34.0, -56.0];
                let back = door.unplace(door.place(p, open), open);
                assert!((0..3).all(|k| (back[k] - p[k]).abs() < 1e-3), "{:?} at {open}: {back:?}", door.motion);
            }
        }
    }

    #[test]
    fn a_door_lying_on_its_side_turns_about_the_axis_that_points_up() {
        // The model's X axis is up in the world, like rm06's 04_door03, and its leaf runs
        // along local -z (to world -z here)
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0,
            origin: [100.0, 0.0, 200.0],
            axes: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: -std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3],
        };
        assert_eq!(door.hinge(), 0);
        // The free end stays at the hinge's height and the hinge stays put
        let end = door.place([0.0, 0.0, -95.0], 1.0);
        assert!((end[1] - 0.0).abs() < 0.01, "{end:?}");
        assert!((end[0] - 195.0).abs() < 0.01 && (end[2] - 200.0).abs() < 0.01, "{end:?}");
        assert_eq!(door.place([130.0, 0.0, 0.0], 1.0), [100.0, 130.0, 200.0]);
        // Its partner, mirrored, swings to the same side
        let partner = Door { origin: [100.0, 0.0, 10.0], axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 }, ..door.clone() };
        let end = partner.place([0.0, 0.0, -95.0], 1.0);
        assert!((end[0] - 195.0).abs() < 0.01 && (end[2] - 10.0).abs() < 0.01, "{end:?}");
    }

    #[test]
    fn rm06_double_doors_in_room_4_have_their_hinges_up() {
        let Some(map) = load("data/map/rm06/rm06.map") else { return };
        let doors = doors(&map);
        let tipped: Vec<_> = doors.iter().filter(|d| d.name.starts_with("04_door")).collect();
        assert_eq!(tipped.len(), 4);
        for d in tipped {
            assert_eq!(d.hinge(), 0, "{}", d.name);
            // Fully open, the leaf's free end is still as high as when it is closed
            let free = [0.0, 0.0, -95.0];
            assert!((d.place(free, 1.0)[1] - d.place(free, 0.0)[1]).abs() < 0.01, "{}", d.name);
        }
        // Every other swinging door in the map turns about local Y
        assert!(doors.iter().filter(|d| !d.name.starts_with("04_door")).all(|d| d.hinge() == 1));
    }

    // cl01's double doors (the embassy's balcony doors, 301_door01 and 301_door02): each leaf is
    // half the doorway, its middle 60 units from the opening's. Neither was found in its doorway,
    // so a leaf swung out onto the balcony was drawn with room 301 alone, and room 1 drawn through
    // the doorway after it wiped it out there, leaving a slab hanging in the sky.
    #[test]
    fn both_leaves_of_cl01s_double_doors_are_in_their_doorway() {
        let Some(map) = load("data/map/cl01/cl01.map") else { return };
        let doors = doors(&map);
        let portal_of = |name: &str| {
            let d = doors.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no door {name}"));
            d.portal.map(|p| map.portals.portals[p].name.clone())
        };
        for (a, b, portal) in [("301_door01", "301_door02", "pd301_01"), ("110_door01", "110_door02", ""), ("102_door02", "102_door03", "")] {
            let (pa, pb) = (portal_of(a), portal_of(b));
            assert!(pa.is_some() && pa == pb, "{a} in {pa:?}, {b} in {pb:?}");
            assert!(portal.is_empty() || pa.as_deref() == Some(portal), "{a} in {pa:?}");
        }
        // The doorway is shut only with both leaves shut
        let p = doors.iter().find(|d| d.name == "301_door01").and_then(|d| d.portal).unwrap();
        let pair: Vec<usize> = doors.iter().enumerate().filter(|(_, d)| d.portal == Some(p)).map(|(i, _)| i).collect();
        assert_eq!(pair.len(), 2);
        let mut states = vec![DoorState::default(); doors.len()];
        assert!(portal_shut(&doors, &states, p));
        states[pair[1]].open = 0.5;
        assert!(!portal_shut(&doors, &states, p));
        // A single door's doorway did not change: 402_door01 is still in its own
        let single = doors.iter().find(|d| d.name == "402_door01").and_then(|d| d.portal).unwrap();
        assert_eq!(doors.iter().filter(|d| d.portal == Some(single)).count(), 1);
    }

    // A single leaf standing in a wide opening is not taken for that opening's door: only a pair
    // of leaves sharing one is
    #[test]
    fn a_single_leaf_in_a_wide_opening_keeps_out_of_it() {
        for (path, name) in [("data/map/k01/k01.map", "260_door"), ("data/map/k01/k01.map", "253_door01"), ("data/map/cl11/cl11.map", "16_doorwd_fncy_brshndl01"), ("data/map/zm02/zm02.map", "21_doorfrontgate")] {
            let Some(map) = load(path) else { continue };
            let doors = doors(&map);
            let door = doors.iter().find(|d| d.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("no door {name} in {path}"));
            let Some(p) = door.portal else { continue };
            let c = &map.portals.portals[p].coordinates;
            let n = c.len() as f32;
            let middle = [c.iter().map(|v| v.x).sum::<f32>() / n, c.iter().map(|v| v.y).sum::<f32>() / n, c.iter().map(|v| v.z).sum::<f32>() / n];
            let at = door.center(0.0);
            let off = ((middle[0] - at[0]).powi(2) + (middle[1] - at[1]).powi(2) + (middle[2] - at[2]).powi(2)).sqrt();
            assert!(off <= PORTAL_MATCH, "{name} in {path} is put in {} {off:.0} units off its middle", map.portals.portals[p].name);
        }
    }

    #[test]
    fn a_door_opens_in_its_time() {
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: 1.0 }, seconds: 0.5,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3],
        };
        let mut s = DoorState { open: 0.0, opening: true };
        assert!(s.advance(&door, 0.25) && (s.open - 0.5).abs() < 1e-6);
        assert!(s.advance(&door, 1.0) && s.open == 1.0);
        assert!(!s.advance(&door, 1.0));
        s.opening = false;
        assert!(!s.closed());
        while s.advance(&door, 0.1) {}
        assert!(s.closed());
    }

    #[test]
    fn rm11_doors_are_swinging_doors_in_their_doorways() {
        let Some(map) = load("data/map/rm11/rm11.map") else { return };
        let doors = doors(&map);
        assert!(doors.len() >= 50, "{} doors", doors.len());
        assert!(doors.iter().all(|d| matches!(d.motion, Motion::Swing { .. })));
        // The angles are quarter turns, and they take half a second
        assert!(doors.iter().all(|d| match d.motion {
            Motion::Swing { angle } => (angle.abs() - 1.57).abs() < 0.01,
            _ => false,
        }));
        assert!(doors.iter().all(|d| (d.seconds - 0.5).abs() < 0.01));
        // Nearly every door lines up with a portal
        let lined_up = doors.iter().filter(|d| d.portal.is_some()).count();
        assert!(lined_up * 10 >= doors.len() * 9, "{lined_up} of {} doors have a portal", doors.len());
    }

    #[test]
    fn rm02_has_sliding_doors_that_slide_along_their_width() {
        let Some(map) = load("data/map/rm02/rm02.map") else { return };
        let doors = doors(&map);
        let slides: Vec<_> = doors.iter().filter(|d| matches!(d.motion, Motion::Slide { .. })).collect();
        assert!(!slides.is_empty() && slides.len() < doors.len(), "{} slides of {}", slides.len(), doors.len());
        for d in slides {
            let Motion::Slide { dir, distance } = d.motion else { unreachable!() };
            assert!((distance - 115.0).abs() < 0.01);
            // Along the leaf's own width, so a wall can hold it
            let along = d.axes[0];
            assert!((dir[0] * along[0] + dir[1] * along[1] + dir[2] * along[2]).abs() > 0.99);
            // Open, the leaf has left the doorway by its distance
            let (closed, open) = (d.place([0.0; 3], 0.0), d.place([0.0; 3], 1.0));
            let moved = ((open[0] - closed[0]).powi(2) + (open[2] - closed[2]).powi(2)).sqrt();
            assert!((moved - 115.0).abs() < 0.01);
        }
    }
}
