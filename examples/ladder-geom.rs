use anyhow::Result;
use rogue_reborn::map;
use std::collections::BTreeMap;
use std::path::Path;

fn find(p: &mut [usize], mut i: usize) -> usize {
    while p[i] != i {
        p[i] = p[p[i]];
        i = p[i];
    }
    i
}

/// Bounds of each connected piece of drawn faces using a ladder material: `ladder-geom MAP [NAME-PART]`
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let level = map::read(Path::new(&a[1]))?;
    let part = a.get(2).map(|s| s.to_lowercase()).unwrap_or("ladder".into());
    for o in &level.geometries.objects {
        for od in &o.object_datas {
            let Some(m) = level.materials.materials.get(od.material as usize) else { continue };
            if !m.filename.to_lowercase().contains(&part) {
                continue;
            }
            let mut parent: Vec<usize> = (0..o.vertices.len()).collect();
            for &(x, y, z) in &od.faces.face_indices {
                let (rx, ry, rz) = (find(&mut parent, x as usize), find(&mut parent, y as usize), find(&mut parent, z as usize));
                parent[ry] = rx;
                parent[rz] = rx;
            }
            let mut boxes: BTreeMap<usize, ([f32; 3], [f32; 3], usize)> = BTreeMap::new();
            for &(x, y, z) in &od.faces.face_indices {
                for i in [x, y, z] {
                    let r = find(&mut parent, i as usize);
                    let v = &o.vertices[i as usize];
                    let e = boxes.entry(r).or_insert(([f32::MAX; 3], [f32::MIN; 3], 0));
                    for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                        e.0[k] = e.0[k].min(c);
                        e.1[k] = e.1[k].max(c);
                    }
                    e.2 += 1;
                }
            }
            for (_, (lo, hi, c)) in boxes {
                println!("{} {} x {:.0}..{:.0} y {:.0}..{:.0} z {:.0}..{:.0} ({c})", o.name, m.filename, lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]);
            }
        }
    }
    Ok(())
}
