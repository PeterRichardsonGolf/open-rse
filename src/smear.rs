//! Ground and walls whose picture is pinned: a few faces of some levels have two corners at one spot of their picture, a
//! slip of the level's maker, so that the picture is drawn out into streaks over the whole face. Such a face takes its
//! place on the picture from a neighbour of the same material, as if the neighbour's picture went on over the edge
//! they share. Only where the surface goes on over that edge, as ground does: the sides of a box whose picture was laid
//! from above are streaks by the dozen in the game's own levels, and stay as they are. So does a face with no such
//! neighbour.

use std::collections::HashMap;

use crate::map::{Map, Object, UvCoord};

/// A face with less of its picture on it than this part of what its neighbour has is a streak
const STREAK: f32 = 1e-3;

/// How far a surface may bend at the shared edge and still go on, as the cosine of the angle
const GOES_ON: f32 = 0.85;

/// The smallest face worth it, in square units (ten square metres): slivers and trims of the game's own levels are
/// streaks by the hundred, and nobody sees them
const LARGE: f32 = 100_000.0;

type P3 = [f32; 3];
type Edge = (u32, [u32; 3], [u32; 3]);

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A face's corners and their places on the picture, when it has them all
fn corners(o: &Object, group: usize, face: usize) -> Option<([P3; 3], [[f32; 2]; 3])> {
    let d = &o.object_datas[group];
    let (v, t) = (d.faces.face_indices.get(face)?, d.faces.texture_indices.get(face)?);
    let at = |i: u16| o.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]);
    let uv = |i: u16| d.texture_vertices.uv_coords.get(i as usize).map(|c| [c.u, c.v]);
    Some(([at(v.0)?, at(v.1)?, at(v.2)?], [uv(t.0)?, uv(t.1)?, uv(t.2)?]))
}

/// How much picture there is to a face's size
fn scale(p: &[P3; 3], t: &[[f32; 2]; 3]) -> f32 {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let size = dot(n, n).sqrt();
    let picture = ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])).abs();
    if size > 0.0 { picture / size } else { 0.0 }
}

fn size(p: &[P3; 3]) -> f32 {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    dot(n, n).sqrt() / 2.0
}

/// Which way a face looks, by the order of its corners
fn facing(p: &[P3; 3]) -> P3 {
    let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
    let length = dot(n, n).sqrt().max(f32::MIN_POSITIVE);
    n.map(|v| v / length)
}

fn edge(material: u32, a: P3, b: P3) -> Edge {
    let (a, b) = (a.map(f32::to_bits), b.map(f32::to_bits));
    (material, a.min(b), a.max(b))
}

/// The picture's place at `at`, a corner of the face over the edge from the face `p`, `t`: laid out flat round that
/// edge (`p[i]` to `p[j]`), the picture goes on
fn carried(p: &[P3; 3], t: &[[f32; 2]; 3], [i, j]: [usize; 2], at: P3) -> Option<[f32; 2]> {
    let along = sub(p[j], p[i]);
    let length = dot(along, along).sqrt();
    let along = along.map(|v| v / length);
    // A corner by the edge: how far along it, and how far off it
    let place = |q: P3| {
        let to = sub(q, p[i]);
        let x = dot(to, along);
        (x, (dot(to, to) - x * x).max(0.0).sqrt())
    };
    let k = 3 - i - j;
    let ((kx, ky), (x, y)) = (place(p[k]), place(at));
    if !(length > 0.0 && ky > 0.0) {
        return None;
    }
    Some([0, 1].map(|c| {
        let by_x = (t[j][c] - t[i][c]) / length;
        let by_y = (t[k][c] - t[i][c] - kx * by_x) / ky;
        // The neighbour's own third corner is on the other side of the edge
        t[i][c] + x * by_x - y * by_y
    }))
}

/// Gives every streaked face of the level its neighbour's picture, and says how many it did
pub fn repair(map: &mut Map) -> usize {
    map.geometries.objects.iter_mut().map(repair_object).sum()
}

fn repair_object(o: &mut Object) -> usize {
    let mut streaks = Vec::new();
    let mut good: HashMap<Edge, (usize, usize, [usize; 2])> = HashMap::new();
    for (g, d) in o.object_datas.iter().enumerate() {
        for f in 0..d.faces.face_indices.len() {
            let Some((p, t)) = corners(o, g, f) else { continue };
            // Two corners at one spot: nothing else is a slip for sure
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                if size(&p) >= LARGE {
                    streaks.push((g, f));
                }
            } else {
                for e in [[0, 1], [1, 2], [2, 0]] {
                    good.entry(edge(d.material, p[e[0]], p[e[1]])).or_insert((g, f, e));
                }
            }
        }
    }
    let mut done = 0;
    for (g, f) in streaks {
        let Some((p, t)) = corners(o, g, f) else { continue };
        let material = o.object_datas[g].material;
        let new = [[0, 1], [1, 2], [2, 0]].into_iter().find_map(|e| {
            let &(ng, nf, ne) = good.get(&edge(material, p[e[0]], p[e[1]]))?;
            let (np, nt) = corners(o, ng, nf)?;
            if dot(facing(&p), facing(&np)) < GOES_ON {
                return None;
            }
            let mut new = [[0.0; 2]; 3];
            for k in 0..3 {
                new[k] = match ne.into_iter().find(|&n| np[n] == p[k]) {
                    Some(n) => nt[n],
                    None => carried(&np, &nt, ne, p[k])?,
                };
            }
            (scale(&p, &t) < scale(&np, &nt) * STREAK && new.iter().flatten().all(|c| c.is_finite())).then_some(new)
        });
        let Some(new) = new else { continue };
        let d = &mut o.object_datas[g];
        let tv = &mut d.texture_vertices;
        let base = tv.uv_coords.len();
        if base + 3 > u16::MAX as usize {
            continue;
        }
        let old = d.faces.texture_indices[f];
        for (c, i) in new.into_iter().zip([old.0, old.1, old.2]) {
            tv.uv_coords.push(UvCoord { u: c[0], v: c[1] });
            if let Some(n) = tv.normals.get(i as usize).cloned() {
                tv.normals.push(n);
            }
            if let Some(c) = tv.face_colors.get(i as usize).cloned() {
                tv.face_colors.push(c);
            }
        }
        d.faces.texture_indices[f] = (base as u16, base as u16 + 1, base as u16 + 2);
        done += 1;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Collisions, FaceNormal, Faces, ObjectData, TextureVertices, Vertex};

    /// Two halves of a square of ground 1000 wide, the picture once every 500; the second half's corners are `uvs`
    fn ground(uvs: [[f32; 2]; 3]) -> Object {
        let v = |x: f32, z: f32| Vertex { x, y: 0.0, z };
        let half = |f, t: [[f32; 2]; 3]| ObjectData {
            material: 4,
            faces: Faces { normals: vec![FaceNormal { x: 0.0, y: 1.0, z: 0.0, distance_origin_to_face: 0.0 }], face_indices: vec![f], texture_indices: vec![(0, 1, 2)] },
            texture_vertices: TextureVertices { normals: Vec::new(), uv_coords: t.map(|[u, v]| UvCoord { u, v }).to_vec(), face_colors: Vec::new() },
        };
        Object {
            id: 1, name: "1".into(), object_id: 1, object_name: "1".into(),
            vertices: vec![v(0.0, 0.0), v(1000.0, 0.0), v(1000.0, 1000.0), v(0.0, 1000.0)],
            object_datas: vec![half((0, 1, 2), [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]]), half((0, 2, 3), uvs)],
            collisions: Collisions { vertices: Vec::new(), faces: Vec::new() }, tags: Vec::new(), collision_groups: Vec::new(),
        }
    }

    #[test]
    fn a_streaked_face_goes_on_with_its_neighbours_picture() {
        let mut o = ground([[0.0, 0.0], [2.0, 2.0], [0.0, 0.0]]);
        assert_eq!(repair_object(&mut o), 1);
        let (_, t) = corners(&o, 1, 0).unwrap();
        for (got, want) in t.iter().zip([[0.0, 0.0], [2.0, 2.0], [0.0, 2.0]]) {
            assert!((got[0] - want[0]).abs() < 1e-4 && (got[1] - want[1]).abs() < 1e-4, "{t:?}");
        }
        assert_eq!(repair_object(&mut o), 0, "nothing left to do");
    }

    #[test]
    fn a_face_that_is_right_or_has_no_neighbour_is_left_alone() {
        let mut turned = ground([[5.0, 5.0], [7.0, 7.0], [5.0, 7.0]]);
        assert_eq!(repair_object(&mut turned), 0);
        assert_eq!(corners(&turned, 1, 0).unwrap().1, [[5.0, 5.0], [7.0, 7.0], [5.0, 7.0]]);
        let mut other = ground([[0.0, 0.0], [2.0, 2.0], [0.0, 0.0]]);
        other.object_datas[1].material = 5;
        assert_eq!(repair_object(&mut other), 0, "another picture's place says nothing about this one's");
        let mut small = ground([[0.0, 0.0], [2.0, 2.0], [0.0, 0.0]]);
        small.vertices.iter_mut().for_each(|v| (v.x, v.z) = (v.x / 10.0, v.z / 10.0));
        assert_eq!(repair_object(&mut small), 0, "a sliver is not worth it");
        let mut side = ground([[0.0, 0.0], [2.0, 2.0], [0.0, 0.0]]);
        side.vertices[3] = Vertex { x: 0.0, y: -1000.0, z: 0.0 };
        assert_eq!(repair_object(&mut side), 0, "the side of a step is not the ground going on");
    }

    /// Said for every level installed, so that a change of the rule shows what it touches
    #[test]
    fn the_installed_levels_streaks_are_few() {
        let mut many = Vec::new();
        for (_, _, path) in crate::levels::list_levels() {
            let mut bytes = Vec::new();
            let Ok(mut file) = crate::gamedata::open(&path) else { continue };
            if std::io::Read::read_to_end(&mut file, &mut bytes).is_err() {
                continue;
            }
            let Ok(mut map) = Map::read(&mut std::io::Cursor::new(bytes)) else { continue };
            let faces: usize = map.geometries.objects.iter().flat_map(|o| &o.object_datas).map(|d| d.faces.face_indices.len()).sum();
            let n = repair(&mut map);
            if n > 0 {
                println!("streaks {} {n} of {faces}", path.display());
            }
            if n * 200 > faces.max(200) {
                many.push(format!("{}: {n} of {faces}", path.display()));
            }
        }
        assert!(many.is_empty(), "{many:?}");
    }
}
