//! Prints what a map keeps for lighting: its light count, each material's colors and emissive
//! strength, and the spread of its per-face colors.
//!   cargo run --release --example light-probe -- data/map/cl01/cl01.map
use anyhow::Result;
use rogue_reborn::map;

fn main() -> Result<()> {
    let path = std::env::args().nth(1).expect("a map path");
    let map = map::read(std::path::Path::new(&path))?;
    println!("lights in the map: {}", map.lights.light_count);
    let mut seen = std::collections::BTreeMap::new();
    for (i, m) in map.materials.materials.iter().enumerate() {
        let key = format!("amb {:.2?} dif {:.2?} spec {:.2?} emissive {} opacity {}", m.ambient, m.diffuse, m.specular, m.emissive_strength, m.opacity);
        seen.entry(key).or_insert_with(Vec::new).push(i);
    }
    for (k, v) in &seen {
        println!("{} materials: {k}", v.len());
    }
    let mut hist = std::collections::BTreeMap::new();
    let mut total = 0usize;
    for o in &map.geometries.objects {
        for od in &o.object_datas {
            for c in &od.texture_vertices.face_colors {
                total += 1;
                *hist.entry(format!("{:.2} {:.2} {:.2} {:.2}", c.r, c.g, c.b, c.a)).or_insert(0usize) += 1;
            }
        }
    }
    println!("face colors: {total}, {} distinct", hist.len());
    let mut top: Vec<_> = hist.into_iter().collect();
    top.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (c, n) in top.iter().take(12) {
        println!("  {n:8} x {c}");
    }
    Ok(())
}
