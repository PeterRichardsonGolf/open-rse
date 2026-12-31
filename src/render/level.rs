//! Tables about the level's objects, built once for drawing it.

use rogue_reborn::mapobject::MapObject;
use std::collections::HashMap;
use rogue_reborn::{coplanar, door, map, mission, sim};
use rogue_reborn::lighting::Baked;
use crate::render::sky::SkyDraw;
use crate::textures;

pub struct LevelDraw {
    // The mission's fog and clear colour
    pub renderer: Option<mission::Renderer>,
    // The rooms the mission's fog is drawn in (its `RoomFlags` fog bit)
    pub fog_rooms: Vec<u32>,
    // Faces lying over others in the same plane (a door frame on its wall) get drawn on top
    pub coplanar_layers: Vec<coplanar::Layers>,
    // Which objects are glass panes, drawn in place
    pub pane_objects: Vec<bool>,
    pub sprite_blends: Vec<Option<bool>>,
    pub all_objects: Vec<usize>,
    // Doors: each leaf is drawn where its door is. Space or Backspace opens and closes the
    // one being looked at.
    pub door_leaf: Vec<bool>,
    /// The objects with records of their own (`Level::map_objects`), those of each room, and the level's objects that
    /// are only their models
    pub map_objects: Vec<MapObject>,
    pub objects_by_room: HashMap<u32, Vec<usize>>,
    pub record_models: Vec<bool>,
    pub doors_by_room: HashMap<u32, Vec<usize>>,
    pub all_doors: Vec<usize>,
    /// `unowned_doors`
    pub unowned_doors: Vec<usize>,
    // Whether a shut door in each portal covers its opening (see door::covers). Drawing stops at a
    // shut door only where it does.
    pub portal_covered: Vec<bool>,
    // The doors whose leaves are seen through: a face's texture is blended by its alpha
    // (`alphablend`, BT02's paper doors). They are drawn after everything behind them
    // (`world::draw_see_through_leaves`), and drawing goes on past them shut.
    pub see_through: Vec<bool>,
    // By portal: whether a door in it is seen through
    pub portal_see_through: Vec<bool>,
    // The box of each door's leaf in the door's own space, for what stands in front of a leaf seen
    // through (`door::in_front_of_leaf`)
    pub leaf_boxes: Vec<([f32; 3], [f32; 3])>,
    pub sky: Option<SkyDraw>,
    /// Sets the second layer's picture coordinates of the next corner, on a later level that has one
    pub second_uv: Option<crate::later_walk::SecondUv>,
}

/// How a material's soft sprite is blended over the level, if it is one: `Some(false)` blends it
/// by its alpha (a shadow, a stain, a beam of light). Other .tga materials are cut out with an
/// alpha test instead: foliage (two-sided), and sprites whose pixels are nearly all solid or clear
/// (a wheel's face, a lantern's iron frame), which blending would only soften at the edges. A
/// glowing material follows the same rule: its glow is in its baked corners (`face_shades`), not
/// in how it is blended. Glass panes are drawn apart.
pub fn sprite_blend(m: &map::Material, map_num: &str) -> Option<bool> {
    if !textures::is_tga(&m.filename) || m.two_sided {
        return None;
    }
    textures::has_soft_alpha(map_num, &m.filename).then_some(false)
}

/// The baked corner colors a group of faces is drawn with (its object's, or its door leaf's), or
/// `None` when the picture is not lit (no light files, untextured, room colors, night vision).
/// The original bakes the level's light into every mesh whatever its texture, so every material
/// takes them: a soft sprite (a shadow, a stain, water) as well as a solid wall. A texture with
/// alpha, blended or keyed, is drawn the same way as a keyed one, and keyed surfaces (hedges,
/// fences) show the baked light in the original's pictures. A glowing material's corners are its
/// glow, and the glow belongs to the texture: a material with no glow of its own that shares a
/// glowing texture is drawn with that glow too, as in the original.
pub fn face_shades(baked: Option<&Baked>, lit: bool, door: Option<usize>, object: usize, group: usize) -> Option<&[[[f32; 3]; 3]]> {
    let baked = baked.filter(|_| lit)?;
    Some(match door {
        Some(d) => &baked.doors[d][group],
        None => &baked.colors[object][group],
    })
}

/// One thing the world's drawing puts up: an object of the level where it lies, a door's leaf, or an object with a
/// record of its own, broken or not
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instance {
    Plain,
    Door(usize),
    Record(usize, bool),
}

/// Where each object with a record of its own is drawn: its rooms' lists, and the places of the level's objects
/// that are only models, which are not drawn where they lie
pub fn record_places(objects: &[MapObject], count: usize) -> (HashMap<u32, Vec<usize>>, Vec<bool>) {
    let mut by_room: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut models = vec![false; count];
    for (k, o) in objects.iter().enumerate() {
        if let Some(room) = o.room {
            by_room.entry(room).or_default().push(k);
        }
        for m in [o.model, o.broken_model].into_iter().flatten() {
            models[m] = true;
        }
    }
    (by_room, models)
}

impl LevelDraw {
    pub fn new(level: &dyn rogue_reborn::level::Level, sim: &sim::Sim, map_num: &str, demo: bool, later: Option<&crate::later_walk::Walk>) -> LevelDraw {
        let map_path = level.source().map.as_path();
        let drawn = level.drawn();
        let coplanar_layers = drawn.objects.iter().map(coplanar::layers).collect();
        let pane_objects = (0..drawn.objects.len()).map(|i| sim.panes.iter().any(|g| g.object == i)).collect();
        let sprite_blends = drawn.materials.materials.iter().map(|m| sprite_blend(m, map_num)).collect();
        let all_objects = (0..drawn.objects.len()).collect();
        let door_leaf = (0..drawn.objects.len()).map(|i| sim.doors.iter().any(|d| d.model_index == i)).collect();
        let mut doors_by_room: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, d) in sim.doors.iter().enumerate() {
            for &r in &d.rooms {
                doors_by_room.entry(r).or_default().push(i);
            }
        }
        let all_doors = (0..sim.doors.len()).collect();
        let unowned_doors = unowned_doors(sim.doors.iter().map(|d| (d.leaf.track.is_some(), d.rooms.as_slice())));
        let portal_covered = door::covered_portals(level, &sim.doors);
        let see_through: Vec<bool> = sim.doors.iter().map(|d| {
            drawn.objects[d.model_index].object_datas.iter()
                .any(|od| drawn.materials.materials.get(od.material as usize).is_some_and(|m| textures::alpha_blended(&m.filename)))
        }).collect();
        let portal_see_through = door::see_through_portals(level.portals().len(), &sim.doors, &see_through);
        let leaf_boxes = sim.doors.iter().map(door::leaf_box).collect();
        // A later level's sky and fog are its environment's; else the mission's on this map
        let mission_drawn = !demo && later.is_none();
        let sky = match later {
            Some(walk) => walk.sky(),
            None if mission_drawn => mission::sky(map_path).and_then(|name| SkyDraw::load(&name)),
            None => None,
        };
        let renderer = later.map_or_else(|| mission_drawn.then(|| mission::renderer(map_path)).flatten(), |w| Some(w.renderer()));
        let fog_rooms = later.map_or_else(|| if mission_drawn { mission::fog_rooms(map_path) } else { Vec::new() }, |w| w.rooms());
        let map_objects = level.map_objects();
        let (objects_by_room, record_models) = record_places(&map_objects, drawn.objects.len());
        LevelDraw { map_objects, objects_by_room, record_models, second_uv: None, renderer, fog_rooms, sky, coplanar_layers, pane_objects, sprite_blends, all_objects, door_leaf, doors_by_room, all_doors, unowned_doors, portal_covered, see_through, portal_see_through, leaf_boxes }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_records_model_is_drawn_in_its_room_and_not_where_it_lies() {
        let Ok(level) = rogue_reborn::map::read(std::path::Path::new("data/map/bt08/bt08.map")) else { return };
        let objects = rogue_reborn::level::Level::map_objects(&level);
        let (by_room, models) = super::record_places(&objects, level.geometries.objects.len());
        let k = objects.iter().position(|o| o.name.eq_ignore_ascii_case("108_dyn_ordi6")).unwrap();
        assert!(by_room[&108].contains(&k));
        assert!(models[objects[k].model.unwrap()] && models[objects[k].broken_model.unwrap()]);
        assert!(models.iter().any(|m| !m));
    }

    use super::*;

    // BT02's pond water is a soft sprite (blended by its texture's alpha, with no glow): it is drawn
    // with its baked corners, as every surface is, and unlit only in night vision
    #[test]
    fn a_soft_sprite_is_drawn_with_its_baked_corners() {
        let path = std::path::Path::new("data/map/bt02/bt02.map");
        if !path.exists() {
            return;
        }
        let level = map::read(path).expect("BT02");
        let dmp = rogue_reborn::dmp::read(&path.with_extension("dmp")).expect("BT02's lights");
        let baked = rogue_reborn::lighting::Lighting::new(dmp, rogue_reborn::lighting::gamma_table(0.9)).bake(&level);
        let materials = &level.materials.materials;
        let water = materials.iter().position(|m| m.filename.eq_ignore_ascii_case("sp10f_water.tga")).expect("the pond's material");
        assert_eq!(sprite_blend(&materials[water], "bt02"), Some(false), "blended, not added nor cut out");
        assert_eq!(rogue_reborn::lighting::self_lit(materials)[water], None, "no glow");
        let mut groups = 0;
        for (o, object) in level.geometries.objects.iter().enumerate() {
            for (g, _) in object.object_datas.iter().enumerate().filter(|(_, od)| od.material as usize == water) {
                let shades = face_shades(Some(&baked), true, None, o, g).expect("lit");
                assert_eq!(shades, baked.colors[o][g].as_slice());
                assert!(shades.iter().flatten().flatten().all(|&c| c < 1.0), "the night's light, not white");
                assert!(face_shades(Some(&baked), false, None, o, g).is_none(), "unlit in night vision");
                groups += 1;
            }
        }
        assert!(groups > 0, "the pond is drawn");
    }

    fn level_material(map_num: &str, filename: &str) -> Option<map::Material> {
        let path = std::path::PathBuf::from(format!("data/map/{map_num}/{map_num}.map"));
        if !path.exists() {
            return None;
        }
        let level = map::read(&path).expect("the level");
        Some(level.materials.materials.into_iter().find(|m| m.filename.eq_ignore_ascii_case(filename)).expect("the material"))
    }

    // RM16's wall lanterns glow, face one way and have hard alpha: their iron frame is cut out like
    // any other such sprite, not added over what is behind them
    #[test]
    fn a_glowing_one_sided_sprite_with_hard_alpha_is_cut_out() {
        let Some(lamp) = level_material("rm16", "lamp000.tga") else { return };
        assert!(lamp.emissive_strength > 0.0 && !lamp.two_sided);
        assert_eq!(sprite_blend(&lamp, "rm16"), None, "cut out, not added");
    }

    // RM19's blue light beam glows, faces one way and its alpha is mostly soft: it is blended by
    // its alpha, not added
    #[test]
    fn a_glowing_one_sided_sprite_with_soft_alpha_is_blended() {
        let Some(beam) = level_material("rm19", "lightbeam_000.tga") else { return };
        assert!(beam.emissive_strength > 0.0 && !beam.two_sided);
        assert_eq!(sprite_blend(&beam, "rm19"), Some(false), "blended, not added");
    }

    // RM16's round bulbs glow and are two-sided: cut out, as every two-sided material is
    #[test]
    fn a_glowing_two_sided_material_is_still_cut_out() {
        let Some(bulb) = level_material("rm16", "bulbon_808080.tga") else { return };
        assert!(bulb.emissive_strength > 0.0 && bulb.two_sided);
        assert_eq!(sprite_blend(&bulb, "rm16"), None);
    }
}

/// The later game's doors in no room, drawn with what no room owns; of `doors`, each as (a later door, its rooms)
fn unowned_doors<'a>(doors: impl Iterator<Item = (bool, &'a [u32])>) -> Vec<usize> {
    doors.enumerate().filter(|(_, (later, rooms))| *later && rooms.is_empty()).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod unowned_tests {
    #[test]
    fn a_leaf_in_no_room_is_drawn_with_what_no_room_owns() {
        let doors: [(bool, &[u32]); 5] = [(true, &[]), (true, &[1]), (true, &[1, 2]), (false, &[]), (true, &[])];
        assert_eq!(super::unowned_doors(doors.into_iter()), [0, 4]);
    }
}
