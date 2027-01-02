//! The light a flashbang going off in a small room throws on its doorways: each opening small enough and near
//! enough shows as one flat sheet of warm light for a moment. It has one side: it is seen from the rooms beyond,
//! looking toward the small room, and not from inside it.

type V3 = [f32; 3];

/// Only an opening of less area than this, in square map units, is lit
pub const MOST_AREA: f32 = 160_000.0;
/// How near the blast a point of an opening it does not face squarely must be, in map units
pub const REACH: f32 = 1500.0;
/// How long the sheet shows, in seconds
pub const SECONDS: f32 = 0.066;
/// Its color, red, green and blue
pub const COLOR: V3 = [0.745, 0.322, 0.0];

/// One opening lit
#[derive(Clone, Debug, PartialEq)]
pub struct DoorLight {
    /// The opening's four corners, ordered so that `normal` points away from the blast
    pub corners: [V3; 4],
    /// The side it is seen from
    pub normal: V3,
    /// The room beyond the opening, which it is drawn with
    pub room: u32,
    age: f32,
}

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }

/// Twice the flat area of `quad` as a vector along its normal
fn twice_area(quad: &[V3; 4]) -> V3 {
    let mut n = [0.0; 3];
    for i in 0..4 {
        let c = cross(quad[i], quad[(i + 1) % 4]);
        n = [n[0] + c[0], n[1] + c[1], n[2] + c[2]];
    }
    n
}

/// Whether the blast faces the opening squarely: its foot on the opening's plane is inside the four edges
fn faces(quad: &[V3; 4], n: V3, p: V3) -> bool {
    (0..4).all(|i| dot(cross(sub(quad[(i + 1) % 4], quad[i]), sub(p, quad[i])), n) >= 0.0)
}

/// The sheets a flashbang at `blast` lights in the small room numbered `room`, for the level's openings, each
/// with its four corners and the rooms on its two sides
pub fn lay<'a>(blast: V3, room: u32, openings: impl Iterator<Item = (&'a [V3], u32, u32)>) -> Vec<DoorLight> {
    let mut lit: Vec<DoorLight> = Vec::new();
    for (opening, a, b) in openings {
        let beyond = if a == room { b } else if b == room { a } else { continue };
        let Ok(mut corners) = <[V3; 4]>::try_from(opening) else { continue };
        let n = twice_area(&corners);
        let size = dot(n, n).sqrt();
        if size <= 0.0 || size * 0.5 >= MOST_AREA {
            continue;
        }
        if !faces(&corners, n, blast) && crate::grenade::doorway_distance_sq(&corners, blast) >= REACH * REACH {
            continue;
        }
        if dot(n, sub(blast, corners[0])) > 0.0 {
            corners.reverse();
        }
        let n = twice_area(&corners);
        let normal = [n[0] / size, n[1] / size, n[2] / size];
        // A level may list one opening from both its sides
        if lit.iter().any(|l| l.room == beyond && l.corners.iter().all(|c| corners.contains(c))) {
            continue;
        }
        lit.push(DoorLight { corners, normal, room: beyond, age: 0.0 });
    }
    lit
}

impl DoorLight {
    /// Whether it shows to an eye at `eye`: only from the side away from the blast
    pub fn seen_from(&self, eye: V3) -> bool {
        dot(self.normal, sub(eye, self.corners[0])) > 0.0
    }

    /// Goes on `dt` seconds. False once it is gone.
    pub fn update(&mut self, dt: f32) -> bool {
        self.age += dt;
        self.age < SECONDS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An upright opening across z = `z`, `w` wide and `h` high from x = `x`
    fn opening(x: f32, z: f32, w: f32, h: f32) -> Vec<V3> {
        vec![[x, 0.0, z], [x + w, 0.0, z], [x + w, h, z], [x, h, z]]
    }

    fn lit(blast: V3, openings: &[(Vec<V3>, u32, u32)]) -> Vec<DoorLight> {
        lay(blast, 1, openings.iter().map(|(c, a, b)| (c.as_slice(), *a, *b)))
    }

    #[test]
    fn a_small_opening_of_the_room_is_lit_and_a_large_one_or_another_rooms_is_not() {
        let all = [(opening(0.0, 100.0, 100.0, 200.0), 1, 2), (opening(200.0, 100.0, 400.0, 400.0), 1, 3), (opening(0.0, 300.0, 100.0, 200.0), 2, 4)];
        let got = lit([50.0, 100.0, 0.0], &all);
        assert_eq!(got.iter().map(|l| l.room).collect::<Vec<_>>(), [2]);
        // The same opening listed from the other side as well is one sheet
        let both = [(opening(0.0, 100.0, 100.0, 200.0), 1, 2), (opening(0.0, 100.0, 100.0, 200.0), 2, 1)];
        assert_eq!(lit([50.0, 100.0, 0.0], &both).len(), 1);
    }

    #[test]
    fn an_opening_off_to_the_side_is_lit_only_within_reach() {
        let near = [(opening(1400.0, 0.0, 100.0, 200.0), 1, 2)];
        let far = [(opening(1600.0, 0.0, 100.0, 200.0), 1, 2)];
        assert_eq!((lit([0.0, 100.0, 50.0], &near).len(), lit([0.0, 100.0, 50.0], &far).len()), (1, 0));
        // One the blast faces squarely is lit however far off it is
        assert_eq!(lit([50.0, 100.0, 1600.0], &[(opening(0.0, 0.0, 100.0, 200.0), 1, 2)]).len(), 1);
    }

    #[test]
    fn its_front_looks_away_from_the_blast_from_either_side() {
        for side in [-200.0, 200.0] {
            let got = lit([50.0, 100.0, side], &[(opening(0.0, 0.0, 100.0, 200.0), 1, 2)]);
            assert!(!got[0].seen_from([50.0, 100.0, side]), "{side}");
            assert!(got[0].seen_from([50.0, 100.0, -side]), "{side}");
        }
    }

    #[test]
    fn it_is_gone_after_its_moment() {
        let mut got = lit([50.0, 100.0, 200.0], &[(opening(0.0, 0.0, 100.0, 200.0), 1, 2)]).remove(0);
        assert!(got.update(SECONDS * 0.5));
        assert!(!got.update(SECONDS * 0.6));
    }
}
