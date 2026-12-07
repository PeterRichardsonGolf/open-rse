use anyhow::Result;
use rogue_reborn::map;
use rogue_reborn::{collision::{CollisionWorld, Params}, ladder};
use std::path::Path;

/// List a MAP's transition lines (stairs and ladders), its planning levels, and objects whose name mentions a ladder
fn main() -> Result<()> {
    for path in std::env::args().skip(1) {
        let level = map::read(Path::new(&path))?;
        println!("== {path}");
        for t in &level.transitions.transitions {
            let (a, b) = (&t.coords.p1, &t.coords.p2);
            println!("  transition {:?} p1=({:.1},{:.1},{:.1}) p2=({:.1},{:.1},{:.1})", t.name, a.x, a.y, a.z, b.x, b.y, b.z);
        }
        let world = CollisionWorld::from_map(&level, Params::default());
        for t in &level.transitions.transitions {
            if !t.name.to_lowercase().contains("ladder") { continue; }
            let (a, b) = (&t.coords.p1, &t.coords.p2);
            let (dx, dz) = (b.x - a.x, b.z - a.z);
            let w = (dx * dx + dz * dz).sqrt();
            if w < 1.0 { continue; }
            let (nx, nz) = (-dz / w, dx / w);
            let (mx, mz) = ((a.x + b.x) / 2.0, (a.z + b.z) / 2.0);
            let g = |s: f32, up: f32| world.ground_at(mx + nx * s, mz + nz * s, a.y + up);
            println!("  DIAG {:?} y={:.0} w={:.0} +50: {:?} / {:?}   -50: {:?} / {:?}", t.name, a.y, w, g(50.0, 40.0), g(50.0, 300.0), g(-50.0, 40.0), g(-50.0, 300.0));
        }
        for l in ladder::from_map(&level, &world) {
            println!("  RESOLVED {:?} mid=({:.0},{:.0},{:.0}) width {:.0} top {:.1} bottom {:.1} out=({:.2},{:.2})", l.name, l.mid[0], l.mid[1], l.mid[2], l.width, l.top, l.bottom, l.out[0], l.out[1]);
        }
        for l in &level.planning_levels.levels {
            println!("  planning level {} floor {}", l.level_number, l.floor_height);
        }
        for o in &level.geometries.objects {
            if o.name.to_lowercase().contains("ladd") {
                println!("  object {:?}", o.name);
            }
        }
        for o in &level.dynamic_objects.dynamic_objects {
            if o.name.to_lowercase().contains("ladd") {
                println!("  dynamic {:?}", o.name);
            }
        }
    }
    Ok(())
}
