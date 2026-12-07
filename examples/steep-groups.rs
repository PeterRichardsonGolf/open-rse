use anyhow::Result;
use rogue_reborn::map;
use std::collections::BTreeMap;
use std::path::Path;

/// List the steep drawn faces within a distance of a point (map space) with the collision groups
/// they are in, those groups' flags, their material and how high they run, to see which of them
/// the original's loader would leave out of its walls (a group with flag 0x2):
/// `steep-groups MAP x y z radius`
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let level = map::read(Path::new(&a[1]))?;
    let num = |i: usize| a[i].parse::<f32>().unwrap();
    let (at, radius) = ([num(2), num(3), num(4)], num(5));
    // A face is a wall to the original when its normal is steeper than this (y of the unit normal)
    const STEEP: f32 = 0.7954;
    let mut rows: Vec<(f32, String)> = Vec::new();
    // Steep faces by the flags of the groups they are in (None: in no group)
    let mut by_flags: BTreeMap<String, usize> = BTreeMap::new();
    for object in &level.geometries.objects {
        // The groups each drawn face is in, as (group, flags)
        let mut listed: Vec<Vec<Vec<(usize, u32, &str)>>> = object.object_datas.iter().map(|d| vec![Vec::new(); d.faces.face_indices.len()]).collect();
        for (g, group) in object.collision_groups.iter().enumerate() {
            for tag in group.indices.iter().filter_map(|&i| object.tags.get(i as usize)) {
                if let Some(face) = listed.get_mut(tag.coord2.2 as usize).and_then(|d| d.get_mut(tag.face_index_1 as usize)) {
                    face.push((g, group.flags, group.name.as_str()));
                }
            }
        }
        // Collision faces that are not drawn: boxes round trunks and posts, and walls
        for (g, group) in object.collision_groups.iter().enumerate() {
            for tag in group.indices.iter().filter_map(|&i| object.tags.get(i as usize)).filter(|t| t.coord2.2 == u16::MAX) {
                let (i0, i1, i2) = tag.coord1;
                let Some(v) = [i0, i1, i2].map(|k| object.collisions.vertices.get(k as usize)).into_iter().collect::<Option<Vec<_>>>() else { continue };
                let near = v.iter().map(|p| ((p.x - at[0]).powi(2) + (p.z - at[2]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
                let Some(p) = object.collisions.faces.get(tag.face_index_1 as usize).filter(|_| near <= radius) else { continue };
                let len = (p.x * p.x + p.y * p.y + p.z * p.z).sqrt().max(1e-9);
                if (p.y / len).abs() >= STEEP {
                    continue;
                }
                let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q.y), hi.max(q.y)));
                let key = format!("{:#x}", group.flags);
                *by_flags.entry(format!("{key} (not drawn)")).or_default() += 1;
                rows.push((near, format!("{:>7.1} room {:8} {:24} n.y {:+.2} y {:.1}..{:.1} (span {:.1}) groups g{g}({}):{key} => {key}",
                    near, object.name, "(not drawn)", p.y / len, lo, hi, hi - lo, group.name)));
            }
        }
        for (d, od) in object.object_datas.iter().enumerate() {
            let material = level.materials.materials.get(od.material as usize).map_or("?", |m| m.filename.as_str());
            for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                let Some(v) = [i0, i1, i2].map(|k| object.vertices.get(k as usize)).into_iter().collect::<Option<Vec<_>>>() else { continue };
                let near = v.iter().map(|p| ((p.x - at[0]).powi(2) + (p.z - at[2]).powi(2)).sqrt()).fold(f32::MAX, f32::min);
                if near > radius {
                    continue;
                }
                let n = od.faces.normals.get(i).map(|n| [n.x, n.y, n.z]).unwrap_or_else(|| {
                    let (u, w) = ([v[1].x - v[0].x, v[1].y - v[0].y, v[1].z - v[0].z], [v[2].x - v[0].x, v[2].y - v[0].y, v[2].z - v[0].z]);
                    [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]]
                });
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
                if (n[1] / len).abs() >= STEEP {
                    continue;
                }
                let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
                let groups = &listed[d][i];
                let flags = groups.iter().map(|(g, f, name)| format!("g{g}({name}):{f:#x}")).collect::<Vec<_>>().join(" ");
                let key = if groups.is_empty() { "no group".to_string() } else {
                    // A face is no wall only if every group listing it says so (see collision.rs)
                    format!("{:#x}", groups.iter().fold(u32::MAX, |acc, (_, f, _)| acc & f))
                };
                *by_flags.entry(key.clone()).or_default() += 1;
                rows.push((near, format!("{:>7.1} room {:8} {:24} n.y {:+.2} y {:.1}..{:.1} (span {:.1}) groups {} => {key}",
                    near, object.name, material, n[1] / len, lo, hi, hi - lo, if flags.is_empty() { "-" } else { &flags })));
            }
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, row) in &rows {
        println!("{row}");
    }
    println!("{} steep faces within {radius} of {at:?}", rows.len());
    for (flags, n) in by_flags {
        println!("  flags {flags}: {n}");
    }
    Ok(())
}
