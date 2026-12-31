//! What a bullet that strikes a body leaves: the gunshot wound on the body itself, and the few
//! drops of blood the hit throws.
//!
//! The original, for each hit on a character, with gore on:
//! - The blood starts at a point of the hit zone (`zone_bone`): the bone that zone names, where
//!   it is posed at that moment, not the point on the skin the bullet struck.
//! - Five drops (`impact::droplet_count(1)`) fly out from there along the side of the body (front,
//!   back, left or right) that is nearest the way the bullet was going (`drop_heading`).
//! - A wound picture (the game's `wound` texture), `2 * WOUND_RADIUS` across, is laid on the
//!   body's own mesh at that point, on the side the shot came from: a square facing the shooter,
//!   standing `WOUND_STANDOFF` out from the point, is cast back onto the triangles of the body
//!   that face it, within `WOUND_REACH` (`lay_wound`). Ours: it is cast on the mesh as the model is
//!   built (standing as made), not as it is posed, so it lies as a round blot. Whether the original
//!   casts it on the body as built too is not settled. The triangles it
//!   lands on are drawn again with the wound picture over the posed body, so the wound moves with
//!   the body and stays on it when it falls. How the picture is blended over the body is not
//!   known; ours blends it by its own alpha.
//!   Nothing caps how many a body takes. No stain is left on the walls.
//!
//! Ours, so that no wound is lost: the wound is laid where the bullet struck the skin
//! (`shot_at_point`, from the point the shot's own event gives), not at the zone's bone, which
//! can lie where no face looks at the shooter; the zone's bone is the place only when that point
//! is not known. A shot with a slope centres its picture on the point too (see `lay_wound`).
//! A dead operative's body keeps its wounds while it is still drawn after they come back.

use crate::crp::Crp;
use crate::motion::quat_rotate;
use crate::skeleton::{Skeleton, Transform};

type V3 = [f32; 3];

/// Half the side of the wound's square, in map units: the original's wound is 20 across
pub const WOUND_RADIUS: f32 = 10.0;
/// How far out toward the shooter the wound's square stands from the hit zone's point
pub const WOUND_STANDOFF: f32 = 50.0;
/// How far back from the square a triangle of the body may lie and still take the wound
pub const WOUND_REACH: f32 = 60.0;

/// A shot on `bone` of the posed body (`pose` of `skeleton`), coming from the way `toward` points
/// in the model's space, taken to the model as built: the bone's own place in the built model,
/// and the way turned back by the bone's turn in the pose. So a body turned, bent, falling or
/// lying takes its wound on the side the shot met. None without that bone.
pub fn shot_on_built(skeleton: &Skeleton, pose: &[Transform], bone: usize, toward: V3) -> Option<(V3, V3)> {
    let at = skeleton.bones.get(bone)?.bind_pos;
    let q = pose.get(bone)?.rot;
    Some((at, quat_rotate([-q[0], -q[1], -q[2], q[3]], toward)))
}

/// Where a shot struck the built model, found from the point it struck the posed body (`posed`,
/// the model's vertices as posed), shot from the way `toward` points in that space: the point on
/// the built model, and the outward way of the face struck there. None when no face looks toward
/// the shooter.
pub fn shot_at_point(model: &Crp, posed: &[V3], point: V3, toward: V3) -> Option<(V3, V3)> {
    let t = unit(toward);
    if dot(t, t) < 0.5 {
        return None;
    }
    let mut best: Option<(f32, V3, V3)> = None;
    for part in &model.parts {
        for (ti, tri) in part.triangles.iter().enumerate() {
            let built: Option<Vec<V3>> = tri.iter().map(|&i| model.vertices.get(i as usize).copied()).collect();
            let posed_corners: Option<Vec<V3>> = tri.iter().map(|&i| posed.get(i as usize).copied()).collect();
            let (Some(b), Some(p)) = (built, posed_corners) else { continue };
            let Some(outward_built) = outward(model, part, ti, tri, &b) else { continue };
            // The face's outside way as posed: its corners' turn about the same way as built
            let cross_built = cross(sub(b[1], b[0]), sub(b[2], b[0]));
            let cross_posed = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let face = unit(cross_posed);
            if dot(face, face) < 0.5 {
                continue;
            }
            let flip = if dot(cross_built, outward_built) < 0.0 { -1.0 } else { 1.0 };
            if dot(mul(face, flip), t) <= 0.0 {
                continue;
            }
            let (q, w) = closest_on_triangle(point, p[0], p[1], p[2]);
            let e = sub(point, q);
            let d2 = dot(e, e);
            if best.as_ref().is_none_or(|b| d2 < b.0) {
                let at = add(add(mul(b[0], w[0]), mul(b[1], w[1])), mul(b[2], w[2]));
                best = Some((d2, at, outward_built));
            }
        }
    }
    best.map(|(_, at, dir)| (at, dir))
}

/// The point of triangle `a b c` nearest `p`, and its weights on the three corners
fn closest_on_triangle(p: V3, a: V3, b: V3, c: V3) -> (V3, [f32; 3]) {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (add(a, mul(ab, v)), [1.0 - v, v, 0.0]);
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (add(a, mul(ac, w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (add(b, mul(sub(c, b), w)), [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    (add(a, add(mul(ab, v), mul(ac, w))), [1.0 - v - w, v, w])
}

/// The bone a hit zone's blood starts from (zones as `combat::zone_of` numbers them).
///
/// Ours, not the original's: the head zones (3, 4) use the Head bone. The original uses a point
/// of its own there, the character's position raised by a height not yet known. The collar zones
/// (5, 9) are listed, but our zones never name them: a hit on the upper trunk is zone 2.
pub fn zone_bone(zone: u8) -> Option<&'static str> {
    Some(match zone {
        1 => "Hips",
        2 => "Chest",
        3 | 4 => "Head",
        5 => "LeftCollar",
        6 => "LeftUpArm",
        7 => "LeftLowArm",
        8 => "LeftHand",
        9 => "RightCollar",
        10 => "RightUpArm",
        11 => "RightLowArm",
        12 => "RightHand",
        13 => "LeftUpLeg",
        14 => "LeftLowLeg",
        15 => "LeftFoot",
        16 => "RightUpLeg",
        17 => "RightLowLeg",
        18 => "RightFoot",
        _ => return None,
    })
}

/// The way a hit's drops fly: of the four flat sides of the body (its `forward`, its back and
/// its two flanks), the one nearest `bullet`, the way the bullet was going
pub fn drop_heading(forward: V3, bullet: V3) -> V3 {
    let f = [forward[0], 0.0, forward[2]];
    let sides = [f, [-f[2], 0.0, f[0]], [-f[0], 0.0, -f[2]], [f[2], 0.0, -f[0]]];
    let mut best = sides[0];
    let mut best_dot = f32::MIN;
    for s in sides {
        let d = s[0] * bullet[0] + s[2] * bullet[2];
        if d > best_dot {
            best_dot = d;
            best = s;
        }
    }
    unit(best)
}

/// One triangle of a body that a wound lies on: which part and which of its triangles, and the
/// wound picture's coordinates at its three corners
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WoundTri {
    pub part: usize,
    pub tri: usize,
    pub uv: [[f32; 2]; 3],
    /// Which of the character's models it is a triangle of, the finest being 0 (see `lod`)
    pub step: usize,
}

/// The triangles of `model` that a wound at `at` takes, shot from the way `toward` points (from
/// the body to the shooter). Ours: the wound is cast on the model as it is built, not as it is
/// posed, on its own vertices and the planes of its own faces, standing as made, so the picture
/// lies round on the body even when the body is bent or lying (whether the original does the same
/// is not settled). `at` and `toward` are in that space (see `shot_on_built`). Drawn on
/// the posed body, the wound then moves with it.
pub fn lay_wound(model: &Crp, at: V3, toward: V3) -> Vec<WoundTri> {
    let verts = &model.vertices;
    let t = unit(toward);
    if dot(t, t) < 0.5 {
        return Vec::new();
    }
    let d = [-t[0], -t[1], -t[2]];
    let c = add(at, mul(t, WOUND_STANDOFF));
    // The square's axes: across, and up (or the model's x when the shot comes from above or below)
    let up = if dot(d, [0.0, 1.0, 0.0]).abs() > 0.95 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    // Both axes square to the way of the shot, so the picture is centred on the shot's line, the
    // point struck, whichever way up or down it came (an up axis left slanted to a sloping shot
    // slides the picture off the point, and a steep one off the body)
    let up = unit(sub(up, mul(d, dot(d, up))));
    let across = unit(cross(d, up));
    let r = WOUND_RADIUS;
    let mut out = Vec::new();
    for (pi, part) in model.parts.iter().enumerate() {
        for (ti, tri) in part.triangles.iter().enumerate() {
            let Some(p) = tri.iter().map(|&i| verts.get(i as usize).copied()).collect::<Option<Vec<V3>>>() else { continue };
            let Some(n) = outward(model, part, ti, tri, &p) else { continue };
            let w = -dot(n, p[0]);
            // The square stands in front of the triangle, and its way back reaches the plane
            let ahead = dot(n, c) + w;
            let closing = -dot(n, d);
            if ahead <= 0.0 || closing <= 1e-6 {
                continue;
            }
            let dist = ahead / closing;
            if !(0.0..WOUND_REACH).contains(&dist) {
                continue;
            }
            let hit = add(c, mul(d, dist));
            let near = inside(hit, p[0], p[1], p[2])
                || [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])].iter().any(|&(a, b)| dist2_to_segment(hit, a, b) < r * r);
            if !near {
                continue;
            }
            // The picture's coordinates: up the square first, then across
            let uv = [0, 1, 2].map(|k| {
                let o = sub(p[k], c);
                [dot(o, up) / r + 0.5, dot(o, across) / r + 0.5]
            });
            let some = |axis: usize| uv.iter().any(|q| q[axis] < 1.0) && uv.iter().any(|q| q[axis] >= 0.0);
            if some(0) && some(1) {
                out.push(WoundTri { part: pi, tri: ti, uv, step: 0 });
            }
        }
    }
    out
}

/// `lay_wound` on every model of a character, the finest first: a wound is laid on each, so it shows whichever is drawn
pub fn lay_on_all<'a>(models: impl IntoIterator<Item = &'a Crp>, at: V3, toward: V3) -> Vec<WoundTri> {
    models.into_iter().enumerate().flat_map(|(step, m)| lay_wound(m, at, toward).into_iter().map(move |t| WoundTri { step, ..t })).collect()
}

/// The wounds each body carries, by character number, kept for as long as the characters are the
/// same ones
#[derive(Clone, Debug, Default)]
pub struct Wounds {
    by_npc: Vec<Vec<WoundTri>>,
    /// Which characters lay dead when last looked at, and the health of each
    dead: Vec<bool>,
    hp: Vec<f32>,
    /// The same for the operatives (the players), by slot
    by_player: Vec<Vec<WoundTri>>,
    player_dead: Vec<bool>,
    player_hp: Vec<f32>,
    /// The body an operative left lying when they came back, still drawn for a while: the wounds
    /// it had, by slot, until the next body of theirs falls
    corpse: Vec<Vec<WoundTri>>,
}

impl Wounds {
    pub fn clear(&mut self) {
        self.by_npc.clear();
        self.dead.clear();
        self.hp.clear();
        self.by_player.clear();
        self.player_dead.clear();
        self.player_hp.clear();
        self.corpse.clear();
    }

    /// Look at the operatives (whether each is down, and its health), as `track` looks at the
    /// characters: one who is back up, or whose health went up, is whole again.
    pub fn track_players(&mut self, state: impl ExactSizeIterator<Item = (bool, f32)>) {
        if state.len() != self.player_dead.len() {
            self.by_player.clear();
            self.corpse.clear();
            self.player_dead = vec![false; state.len()];
            self.player_hp = vec![f32::INFINITY; state.len()];
        }
        self.by_player.resize(state.len(), Vec::new());
        self.corpse.resize(state.len(), Vec::new());
        for (i, (dead, hp)) in state.enumerate() {
            if self.player_dead[i] && !dead {
                // Back on their feet: the body they left lies on with its wounds, theirs are none
                self.corpse[i] = std::mem::take(&mut self.by_player[i]);
            } else if !self.player_dead[i] && dead {
                // A new body falls: it takes the place of the last one
                self.corpse[i].clear();
            } else if hp > self.player_hp[i] {
                self.by_player[i].clear();
            }
            self.player_dead[i] = dead;
            self.player_hp[i] = hp;
        }
    }

    /// Add what a wound on operative `slot` lies on
    pub fn add_player(&mut self, slot: usize, tris: Vec<WoundTri>) {
        if self.by_player.len() <= slot {
            self.by_player.resize(slot + 1, Vec::new());
        }
        self.by_player[slot].extend(tris);
    }

    /// What the wounds on the body of operative `slot` lie on, as it is drawn lying where it fell
    pub fn of_corpse(&self, slot: usize) -> &[WoundTri] {
        if self.player_dead.get(slot).copied().unwrap_or(false) {
            return self.of_player(slot);
        }
        self.corpse.get(slot).map_or(&[], Vec::as_slice)
    }

    /// What the wounds of operative `slot` lie on
    pub fn of_player(&self, slot: usize) -> &[WoundTri] {
        self.by_player.get(slot).map_or(&[], Vec::as_slice)
    }

    /// Look at the characters (whether each is dead, and its health): a different number of them
    /// (another set of characters) starts over; one that was dead and stands again, or whose
    /// health went up (put back whole, as a test run does when it stages its next scene on the
    /// same level), is whole again. A dead body keeps its wounds for as long as it lies there.
    /// (A new level starts a new scene, so nothing carries over from the last.)
    pub fn track(&mut self, state: impl ExactSizeIterator<Item = (bool, f32)>) {
        if state.len() != self.dead.len() {
            self.by_npc.clear();
            self.dead = vec![false; state.len()];
            self.hp = vec![f32::INFINITY; state.len()];
        }
        for (i, (dead, hp)) in state.enumerate() {
            if (self.dead[i] && !dead) || hp > self.hp[i] {
                self.heal(i);
            }
            self.dead[i] = dead;
            self.hp[i] = hp;
        }
    }

    /// Add what a wound on character `npc` lies on
    pub fn add(&mut self, npc: usize, tris: Vec<WoundTri>) {
        if self.by_npc.len() <= npc {
            self.by_npc.resize(npc + 1, Vec::new());
        }
        self.by_npc[npc].extend(tris);
    }

    /// What the wounds of character `npc` lie on
    pub fn of(&self, npc: usize) -> &[WoundTri] {
        self.by_npc.get(npc).map_or(&[], Vec::as_slice)
    }

    /// Forget the wounds of character `npc`, as when it is alive and whole again
    pub fn heal(&mut self, npc: usize) {
        if let Some(w) = self.by_npc.get_mut(npc) {
            w.clear();
        }
    }
}

/// The outward normal of a posed triangle: the way its own corner normals point in the bind pose
/// says which of its two sides is the outside
fn outward(model: &Crp, part: &crate::crp::Part, ti: usize, tri: &[u32; 3], p: &[V3]) -> Option<V3> {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    if dot(n, n) < 1e-12 {
        return None;
    }
    let n = unit(n);
    let bind: Vec<V3> = tri.iter().map(|&i| model.vertices.get(i as usize).copied()).collect::<Option<_>>()?;
    let bind_n = cross(sub(bind[1], bind[0]), sub(bind[2], bind[0]));
    let corners = part.corner_normals.get(ti).map_or([0.0; 3], |c| add(add(c[0], c[1]), c[2]));
    Some(if dot(bind_n, corners) < 0.0 { mul(n, -1.0) } else { n })
}

fn inside(p: V3, a: V3, b: V3, c: V3) -> bool {
    let n = cross(sub(b, a), sub(c, a));
    [(a, b), (b, c), (c, a)].iter().all(|&(u, v)| dot(cross(sub(v, u), sub(p, u)), n) >= 0.0)
}

fn dist2_to_segment(p: V3, a: V3, b: V3) -> f32 {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    let s = if len2 > 0.0 { (dot(sub(p, a), ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let q = add(a, mul(ab, s));
    let e = sub(p, q);
    dot(e, e)
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-9 { mul(a, 1.0 / l) } else { [0.0; 3] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crp::Part;

    #[test]
    fn an_operatives_wounds_stay_while_they_are_down_and_go_when_they_are_whole_again() {
        let mut w = Wounds::default();
        w.track_players([(false, 100.0), (false, 100.0)].into_iter());
        let tri = WoundTri { part: 0, tri: 1, uv: [[0.0; 2]; 3], step: 0 };
        w.add_player(1, vec![tri]);
        assert!(w.of_player(0).is_empty());
        assert_eq!(w.of_player(1), &[tri]);
        // Hurt, then down: the wound stays on the body
        w.track_players([(false, 100.0), (false, 50.0)].into_iter());
        w.track_players([(false, 100.0), (true, 0.0)].into_iter());
        assert_eq!(w.of_player(1), &[tri]);
        // Back on their feet with their health: whole
        w.track_players([(false, 100.0), (false, 100.0)].into_iter());
        assert!(w.of_player(1).is_empty());
        // The characters' wounds are not theirs
        w.add(1, vec![tri]);
        assert!(w.of_player(1).is_empty() && w.of(1) == [tri]);
    }

    /// A box 20 wide, 40 tall and 20 deep, centred on the origin, its faces' corner normals out
    fn slab() -> Crp {
        let mut c = Crp { name: String::new(), vertices: Vec::new(), parts: Vec::new(), groups: Vec::new() };
        let (x, y, z) = (10.0, 20.0, 10.0);
        c.vertices = vec![
            [-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z],
            [-x, -y, -z], [x, -y, -z], [x, y, -z], [-x, y, -z],
        ];
        let quads: [([u32; 4], V3); 6] = [
            ([0, 1, 2, 3], [0.0, 0.0, 1.0]),
            ([5, 4, 7, 6], [0.0, 0.0, -1.0]),
            ([1, 5, 6, 2], [1.0, 0.0, 0.0]),
            ([4, 0, 3, 7], [-1.0, 0.0, 0.0]),
            ([3, 2, 6, 7], [0.0, 1.0, 0.0]),
            ([4, 5, 1, 0], [0.0, -1.0, 0.0]),
        ];
        let mut part = Part { material: "body.bmp".into(), triangles: Vec::new(), corner_uvs: Vec::new(), corner_normals: Vec::new(), blend: false };
        for (q, n) in quads {
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                part.triangles.push(t);
                part.corner_uvs.push([[0.0; 2]; 3]);
                part.corner_normals.push([n; 3]);
            }
        }
        c.parts.push(part);
        c
    }

    #[test]
    fn each_zone_starts_from_the_bone_the_original_names() {
        assert_eq!(zone_bone(1), Some("Hips"));
        assert_eq!(zone_bone(2), Some("Chest"));
        assert_eq!(zone_bone(5), Some("LeftCollar"));
        assert_eq!(zone_bone(9), Some("RightCollar"));
        assert_eq!(zone_bone(16), Some("RightUpLeg"));
        assert_eq!(zone_bone(18), Some("RightFoot"));
        assert_eq!((zone_bone(0), zone_bone(19)), (None, None));
        assert_eq!((WOUND_RADIUS * 2.0, WOUND_STANDOFF, WOUND_REACH), (20.0, 50.0, 60.0));
    }

    #[test]
    fn the_drops_fly_along_the_side_of_the_body_nearest_the_bullet() {
        let f = [0.0, 0.0, 1.0];
        // Shot from in front: the bullet goes the way the body's back faces, and so do the drops
        assert_eq!(drop_heading(f, [0.2, -0.1, -0.97]), [0.0, 0.0, -1.0]);
        // From behind, out the front
        assert_eq!(drop_heading(f, [0.1, 0.0, 1.0]), [0.0, 0.0, 1.0]);
        // From the side, out the other flank, always flat
        let h = drop_heading(f, [0.9, 0.4, 0.3]);
        assert_eq!(h, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_wound_lies_on_the_side_facing_the_shooter_and_nowhere_else() {
        let c = slab();
        let verts = c.vertices.clone();
        // Shot from in front (+z), at the middle of the box
        let tris = lay_wound(&c, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert!(!tris.is_empty());
        for t in &tris {
            let n = c.parts[0].corner_normals[t.tri][0];
            assert_eq!(n, [0.0, 0.0, 1.0], "the wound fell on a face looking {n:?}");
        }
        // Both triangles of the front face, the picture's middle at the point hit
        assert_eq!(tris.len(), 2);
    }

    #[test]
    fn the_picture_is_20_across_centred_on_the_point() {
        let c = slab();
        let tris = lay_wound(&c, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        // Corner (10, 20, 10) is 20 up and 10 across from the middle: up 20 / 10 + 0.5 = 2.5
        let t = tris.iter().find(|t| c.parts[0].triangles[t.tri].contains(&2)).unwrap();
        let k = c.parts[0].triangles[t.tri].iter().position(|&i| i == 2).unwrap();
        let uv = t.uv[k];
        assert!((uv[0] - 2.5).abs() < 1e-4, "{uv:?}");
        assert!((uv[1] - 1.5).abs() < 1e-4, "{uv:?}");
    }

    #[test]
    fn a_wound_reaches_no_body_further_back_than_the_reach() {
        let c = slab();
        // The point 80 units in front of the box: the square stands at 130, too far from its face
        let tris = lay_wound(&c, [0.0, 0.0, 80.0], [0.0, 0.0, 1.0]);
        assert!(tris.is_empty());
        // A point off to the side of the box by more than the wound's size: nothing either
        let tris = lay_wound(&c, [40.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert!(tris.is_empty());
    }

    #[test]
    fn a_body_keeps_every_wound_it_takes_until_healed() {
        let mut w = Wounds::default();
        let t = WoundTri { part: 0, tri: 1, uv: [[0.0; 2]; 3], step: 0 };
        for _ in 0..40 {
            w.add(3, vec![t]);
        }
        assert_eq!((w.of(3).len(), w.of(0).len(), w.of(9).len()), (40, 0, 0));
        w.heal(3);
        assert!(w.of(3).is_empty());
    }

    #[test]
    fn a_new_set_of_characters_or_a_body_put_back_whole_loses_its_wounds() {
        let t = WoundTri { part: 0, tri: 1, uv: [[0.0; 2]; 3], step: 0 };
        let mut w = Wounds::default();
        w.track([(false, 100.0), (false, 100.0)].into_iter());
        w.add(0, vec![t]);
        w.add(1, vec![t]);
        // Hurt: the wounds stay
        w.track([(false, 50.0), (false, 50.0)].into_iter());
        assert_eq!((w.of(0).len(), w.of(1).len()), (1, 1));
        // Character 0 shot dead: its wounds stay on the body
        w.track([(true, 0.0), (false, 50.0)].into_iter());
        assert_eq!((w.of(0).len(), w.of(1).len()), (1, 1));
        // Standing again
        w.track([(false, 100.0), (false, 50.0)].into_iter());
        assert_eq!((w.of(0).len(), w.of(1).len()), (0, 1));
        // Put back whole where it stood (the next scene of a test run on the same level)
        w.track([(false, 100.0), (false, 100.0)].into_iter());
        assert!(w.of(1).is_empty());
        // Another set of characters
        w.add(1, vec![t]);
        w.track([(false, 100.0); 3].into_iter());
        assert!(w.of(1).is_empty());
    }

    #[test]
    fn a_dead_body_keeps_its_wounds_for_as_long_as_it_lies_there() {
        let t = WoundTri { part: 0, tri: 1, uv: [[0.0; 2]; 3], step: 0 };
        let mut w = Wounds::default();
        w.track([(false, 100.0)].into_iter());
        w.add(0, vec![t, t]);
        w.track([(true, 0.0)].into_iter());
        // Shot again as it lies: that wound is added
        w.add(0, vec![t]);
        for _ in 0..10_000 {
            w.track([(true, 0.0)].into_iter());
        }
        assert_eq!(w.of(0).len(), 3);
    }

    #[test]
    fn a_wound_is_cast_on_the_model_as_built() {
        let mut c = slab();
        // The model built 100 along x: the wound is laid on it there
        for v in c.vertices.iter_mut() {
            v[0] += 100.0;
        }
        assert!(lay_wound(&c, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]).is_empty());
        assert_eq!(lay_wound(&c, [100.0, 0.0, 0.0], [0.0, 0.0, 1.0]).len(), 2);
    }

    /// The slab's skeleton: one bone, its middle, turned by `q` in the pose and moved anywhere
    fn turned(q: [f32; 4]) -> (Skeleton, [Transform; 1]) {
        use crate::skeleton::Bone;
        let sk = Skeleton { bones: vec![Bone { name: "Chest".into(), anim_index: 0, bind_pos: [0.0, 0.0, 0.0], parent: None }] };
        (sk, [Transform { rot: q, pos: [40.0, 7.0, -12.0] }])
    }

    #[test]
    fn a_turned_or_lying_body_shot_from_the_front_takes_the_wound_on_its_front() {
        let c = slab();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        // Turned a quarter about the up axis, laid on its back (a quarter about x), and on its side
        for q in [[0.0, h, 0.0, h], [h, 0.0, 0.0, h], [0.0, 0.0, h, h], [0.0, 0.0, 0.0, 1.0]] {
            let (sk, pose) = turned(q);
            // The shooter stands where the posed front faces
            let toward = quat_rotate(q, [0.0, 0.0, 1.0]);
            let (at, dir) = shot_on_built(&sk, &pose, 0, toward).unwrap();
            let tris = lay_wound(&c, at, dir);
            assert_eq!(tris.len(), 2, "turn {q:?}");
            for t in &tris {
                assert_eq!(c.parts[0].corner_normals[t.tri][0], [0.0, 0.0, 1.0], "turn {q:?}");
            }
        }
        // Shot from behind the turned body: its back takes it
        let q = [0.0, h, 0.0, h];
        let (sk, pose) = turned(q);
        let (at, dir) = shot_on_built(&sk, &pose, 0, quat_rotate(q, [0.0, 0.0, -1.0])).unwrap();
        assert!(lay_wound(&c, at, dir).iter().all(|t| c.parts[0].corner_normals[t.tri][0] == [0.0, 0.0, -1.0]));
        assert!(shot_on_built(&sk, &pose, 1, [0.0, 0.0, 1.0]).is_none());
    }

    #[test]
    fn a_wound_is_laid_on_every_model_of_the_character() {
        let (fine, coarse) = (slab(), slab());
        let one = lay_wound(&fine, [0.0; 3], [0.0, 0.0, 1.0]);
        let all = lay_on_all([&fine, &coarse], [0.0; 3], [0.0, 0.0, 1.0]);
        assert!(!one.is_empty());
        assert_eq!([0, 1].map(|k| all.iter().filter(|t| t.step == k).count()), [one.len(); 2]);
    }

    #[test]
    fn a_shot_lands_on_the_face_it_struck_wherever_that_is_on_the_body() {
        let c = slab();
        // The body walked 300 along x: the posed vertices are the built ones moved there
        let posed: Vec<V3> = c.vertices.iter().map(|v| [v[0] + 300.0, v[1], v[2]]).collect();
        // Struck on its front face, low and to one side, by a shot from in front
        let (at, dir) = shot_at_point(&c, &posed, [300.0 + 5.0, -15.0, 10.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(dir, [0.0, 0.0, 1.0]);
        assert!((at[0] - 5.0).abs() < 1e-3 && (at[1] + 15.0).abs() < 1e-3 && (at[2] - 10.0).abs() < 1e-3, "{at:?}");
        // The wound is laid there, on that face, round the point, not at the middle of the box
        let tris = lay_wound(&c, at, dir);
        assert!(!tris.is_empty());
        assert!(tris.iter().all(|t| c.parts[0].corner_normals[t.tri][0] == [0.0, 0.0, 1.0]));
        // A point a little inside the body (the hit boxes are not the skin): the near face that
        // looks toward the shooter still takes it, not the one behind
        let (_, dir) = shot_at_point(&c, &posed, [300.0, 0.0, 4.0], [0.0, 0.0, 1.0]).unwrap();
        assert_eq!(dir, [0.0, 0.0, 1.0]);
        // Nothing looks toward a shooter inside a body with no faces turned that way
        assert!(shot_at_point(&c, &posed, [300.0, 0.0, 0.0], [0.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn a_dead_operatives_body_keeps_its_wounds_when_they_come_back_until_the_next_one_falls() {
        let t = WoundTri { part: 0, tri: 1, uv: [[0.0; 2]; 3], step: 0 };
        let mut w = Wounds::default();
        w.track_players([(false, 100.0)].into_iter());
        w.add_player(0, vec![t, t]);
        w.track_players([(true, 0.0)].into_iter());
        assert_eq!(w.of_corpse(0).len(), 2);
        // They come back: the new body has none, the old one is still drawn with its two
        w.track_players([(false, 100.0)].into_iter());
        assert!(w.of_player(0).is_empty());
        assert_eq!(w.of_corpse(0).len(), 2);
        // Hurt on the new life, the old body is untouched
        w.add_player(0, vec![t]);
        assert_eq!((w.of_player(0).len(), w.of_corpse(0).len()), (1, 2));
        // Down again: the new body is the one lying there
        w.track_players([(true, 0.0)].into_iter());
        assert_eq!(w.of_corpse(0).len(), 1);
    }

    #[test]
    fn a_shot_on_the_real_body_from_any_side_leaves_a_wound_where_it_struck() {
        let Some(chars) = crate::sim::characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let npc = crate::sim::characters::Npc::default();
        let (model, Some(rig)) = chars.body(&npc) else { return };
        let bones = chars.bones(&npc, 1.0, 1.0, 0.0).unwrap();
        let posed = rig.skin.apply(&bones);
        // From eight sides and three heights, at the outermost skin there: the shot enters there
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let toward = [a.sin(), 0.0, a.cos()];
            for (lo, hi) in [(-1000.0, 40.0), (40.0, 100.0), (100.0, 1000.0)] {
                let Some(v) = posed.iter().filter(|v| v[1] >= lo && v[1] < hi).max_by(|p, q| dot(**p, toward).total_cmp(&dot(**q, toward))) else { continue };
                let (at, dir) = shot_at_point(model, &posed, *v, toward).unwrap_or_else(|| panic!("side {k} {lo}: no face"));
                let tris = lay_wound(model, at, dir);
                assert!(!tris.is_empty(), "side {k} {lo}: no wound");
            }
        }
    }

    #[test]
    fn a_wound_from_a_steep_shot_is_centred_on_the_point_struck() {
        let c = slab();
        // On the front face at the middle, shot from well above: its square's middle is the point
        let toward = unit([0.0, 1.0, 1.0]);
        let tris = lay_wound(&c, [0.0, 0.0, 10.0], toward);
        assert!(!tris.is_empty());
        let t = tris.iter().find(|t| c.parts[0].triangles[t.tri].contains(&2)).expect("the face's top corner");
        let k = c.parts[0].triangles[t.tri].iter().position(|&i| i == 2).unwrap();
        // The front's top corner is 20 above and 10 beside the point: 20 / 10 + 0.5 up the square
        // if it were flat on, and across 1 + 0.5; a slope only shortens what is up the face's slant
        let uv = t.uv[k];
        assert!((uv[1] - 1.5).abs() < 1e-3, "{uv:?}");
        assert!(uv[0] > 1.0 && uv[0] < 2.5, "{uv:?}");
        // The point itself is in the middle of the picture: a flat-on shot's tris take it there
        let on = lay_wound(&c, [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]);
        assert!(!on.is_empty());
    }
}
