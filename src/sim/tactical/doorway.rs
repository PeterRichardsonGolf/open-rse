//! A doorway as the squad's room orders and the level's door maps see it: its frame (middle,
//! the unit along it, the unit out of it toward a team's side, its width), the side a leaf hangs
//! on, and the doorway a door or a portal of the level makes.

use crate::sim::Sim;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn flat_unit(v: V3) -> Option<V3> {
    let l = (v[0] * v[0] + v[2] * v[2]).sqrt();
    (l > 1e-4).then(|| [v[0] / l, 0.0, v[2] / l])
}

fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A doorway: its middle on the floor, the unit along the wall, the unit out of it toward the
/// team's side, and how wide it is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doorway {
    pub centre: V3,
    pub along: V3,
    pub normal: V3,
    pub width: f32,
}

impl Doorway {
    /// A doorway from its middle, a direction along it and its width; the normal is the
    /// horizontal at a right angle to `along`, either way (see `toward`)
    pub fn new(centre: V3, along: V3, width: f32) -> Option<Doorway> {
        let along = flat_unit(along)?;
        Some(Doorway { centre, along, normal: [along[2], 0.0, -along[0]], width: width.max(1.0) })
    }

    /// The same doorway with its normal turned toward `side`: the side the team stands on
    pub fn toward(mut self, side: V3) -> Doorway {
        if dot(sub(side, self.centre), self.normal) < 0.0 {
            self.normal = mul(self.normal, -1.0);
        }
        self
    }

    /// How far `p` is past the doorway into the room (the side away from the team); negative on
    /// the team's side
    pub fn depth(&self, p: V3) -> f32 {
        -dot(sub(p, self.centre), self.normal)
    }

    /// How far along the doorway `p` is from its middle
    pub fn across(&self, p: V3) -> f32 {
        dot(sub(p, self.centre), self.along)
    }

    /// A point inside the room, `depth` past the doorway's middle
    pub fn inside(&self, depth: f32) -> V3 {
        add(self.centre, mul(self.normal, -depth))
    }
}

/// Which side of the doorway a stack spot is on: along `-along` or `+along`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Minus,
    Plus,
}

/// The doorway a door's leaf stands in when no portal of the level is that doorway: the leaf's
/// width along its run, on the floor below its middle
pub(crate) fn leaf_doorway(sim: &Sim, i: usize) -> Option<Doorway> {
    let d = &sim.doors[i];
    let c = d.center(0.0);
    // A swinging leaf runs along its local z from the hinge. A sliding one, ours: along the side of its
    // model that is neither up nor its thinnest (how the original finds such a leaf's doorway is not known)
    let axis = d.run_axis();
    let mut edge = d.center_local;
    edge[axis] = 0.0;
    let edge = d.place(edge, 0.0);
    let half = flat(c, edge);
    let along = if half > 1.0 { sub(c, edge) } else { d.axes[axis] };
    let width = if half >= 15.0 { 2.0 * half } else { 90.0 };
    let y = sim.world.ground_at(c[0], c[2], c[1]).unwrap_or(c[1]);
    Doorway::new([c[0], y, c[2]], along, width)
}

/// A portal of the level as a doorway: upright, a door's width to a few metres wide
pub(crate) fn portal_doorway(sim: &Sim, portal: usize) -> Option<Doorway> {
    let poly = sim.visibility.polygon(portal);
    if poly.len() < 3 {
        return None;
    }
    let (lo, hi) = poly.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
    // The two corners furthest apart across the floor are its ends
    let mut ends = (poly[0], poly[0], 0.0f32);
    for a in poly {
        for b in poly {
            let d = flat(*a, *b);
            if d > ends.2 {
                ends = (*a, *b, d);
            }
        }
    }
    let (a, b, width) = ends;
    if !(40.0..=400.0).contains(&width) || hi - lo < 150.0 {
        return None;
    }
    Doorway::new([(a[0] + b[0]) * 0.5, lo, (a[2] + b[2]) * 0.5], sub(b, a), width)
}

/// Whether door `i` swings out to the side of the doorway `d` faces
pub(crate) fn swings_toward(sim: &Sim, i: usize, d: &Doorway) -> bool {
    let door = &sim.doors[i];
    matches!(door.motion, crate::door::Motion::Swing { .. }) && {
        let moved = sub(door.center(1.0), door.center(0.0));
        moved[0] * d.normal[0] + moved[2] * d.normal[2] > 0.0
    }
}
