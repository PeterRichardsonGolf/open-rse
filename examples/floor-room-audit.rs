use anyhow::Result;
use rogue_reborn::collision::{CollisionWorld, Params};
use rogue_reborn::{map, visibility::Visibility};
use std::path::Path;

/// Where the rooms round a person's waist leave out the room whose floor they stand on: over
/// every map given, the middle of each room's floor faces, and each room volume's middle where it
/// has a floor (where a terrorist hunt stands its terrorists). A person there is in that floor's
/// room, which the line tests for sight and bullets have to count.
/// `floor-room-audit MAP...`
fn main() -> Result<()> {
    let (mut all_faces, mut all_missed, mut all_spots, mut all_spots_missed) = (0, 0, 0, 0);
    for path in std::env::args().skip(1) {
        let level = match map::read(Path::new(&path)) {
            Ok(level) => level,
            Err(e) => {
                println!("{path}: not read: {e:#}");
                continue;
            }
        };
        let world = CollisionWorld::from_map(&level, Params::default());
        let vis = Visibility::new(&level);
        let missed_at = |feet: [f32; 3]| -> Option<(u32, Vec<u32>)> {
            let floor = world.floor_rooms(feet).into_iter().find(|&r| vis.is_room(r))?;
            let waist = vis.rooms_holding(&level, [feet[0], feet[1] + 50.0, feet[2]], None);
            (!waist.contains(&floor)).then_some((floor, waist))
        };
        let (mut faces, mut missed) = (0, 0);
        let mut rooms_missed: Vec<u32> = Vec::new();
        for object in &level.geometries.objects {
            let Some(room) = map::object_room(&object.name).filter(|&r| vis.is_room(r)) else { continue };
            for od in &object.object_datas {
                for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                    let Some(n) = od.faces.normals.get(i) else { continue };
                    let len = (n.x * n.x + n.y * n.y + n.z * n.z).sqrt();
                    if len < 1e-6 || n.y / len < rogue_reborn::collision::FLOOR_NORMAL_Y {
                        continue;
                    }
                    let v = [i0, i1, i2].map(|k| object.vertices.get(k as usize).map(|p| [p.x, p.y, p.z]));
                    let [Some(a), Some(b), Some(c)] = v else { continue };
                    let middle = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
                    // Only where this face is the floor there
                    if world.floor_rooms(middle).first() != Some(&room) {
                        continue;
                    }
                    faces += 1;
                    if missed_at(middle).is_some() {
                        missed += 1;
                        if !rooms_missed.contains(&room) {
                            rooms_missed.push(room);
                        }
                    }
                }
            }
        }
        let (mut spots, mut spots_missed) = (0, Vec::new());
        for room in &level.rooms.rooms {
            for b in room.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb) {
                let p = &b.tm.position;
                let Some(y) = world.ground_at(p.x, p.z, p.y + 100.0) else { continue };
                spots += 1;
                if let Some((floor, waist)) = missed_at([p.x, y, p.z]) {
                    spots_missed.push(format!("{} at ({:.0}, {:.0}, {:.0}) in {floor}, waist {waist:?}", room.section_name, p.x, y, p.z));
                }
            }
        }
        rooms_missed.sort();
        println!("{path}: {missed} of {faces} floor faces, rooms {rooms_missed:?}; {} of {spots} room middles", spots_missed.len());
        for s in &spots_missed {
            println!("    {s}");
        }
        (all_faces, all_missed, all_spots, all_spots_missed) = (all_faces + faces, all_missed + missed, all_spots + spots, all_spots_missed + spots_missed.len());
    }
    println!("total: {all_missed} of {all_faces} floor faces; {all_spots_missed} of {all_spots} room middles");
    Ok(())
}
