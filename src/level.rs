//! What the engine reads of a level, whatever file it came from: each format implements `Level`, and hands out what it
//! holds in its own order, which is part of play.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[cfg(feature = "get-size")]
use get_size::GetSize;

use crate::door::{Door, Touchplate};
use crate::glass::Pane;
use crate::ladder::Ladder;
use crate::mapobject::MapObject;
use crate::map::{self, Map, PlanningLevels, Portal, Rooms, Transition, Vertex};
use crate::sht::Sht;

type V3 = [f32; 3];

/// A steam vent or smoke stack as the map's record has it: its name, which gives its kind and its room, its place
/// and the way it blows
#[derive(Clone, Debug, PartialEq)]
pub struct StaticEffect {
    pub name: String,
    pub at: V3,
    pub dir: V3,
}

/// One object of a level as far as its outline goes
pub struct Outline<'a> {
    pub name: &'a str,
    pub vertices: &'a [Vertex],
}

/// What a face is to a blast
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blast {
    /// A face of the level
    Level,
    /// One that stops no blast: of an object that can be destroyed, or of a group left out of the rays
    Soft,
    /// One of an indestructible object, which stops a blast and hides no flash
    Object,
}

/// One face of the level that bodies and rays meet, by what it means. Glass panes and door leaves are not among
/// them: they are handed out by `panes` and `doors`.
#[derive(Clone, Debug)]
pub struct SolidFace {
    pub corners: [V3; 3],
    /// Unit normal
    pub normal: V3,
    /// The room it is solid with; none for one that is solid whichever rooms are active
    pub room: Option<u32>,
    /// Index into `materials`, if it has one
    pub material: Option<usize>,
    /// May hold a body up, where it lies flat enough
    pub floor: bool,
    /// A floor however steep, and so never a wall, under the original's slope rule
    pub any_slope_floor: bool,
    /// Stops a body from the side
    pub wall: bool,
    /// Whether bullets, grenades and blasts stop at it, whatever its material lets through
    pub stops_shots: bool,
    pub stops_grenades: bool,
    pub stops_blasts: bool,
    pub blast: Blast,
    /// Bullets, grenades, sight and blasts meet it at all (in Rogue Spear: a face that is drawn)
    pub rays: bool,
    /// Where the level lists it: its object, and there its group and face; `NOT_DRAWN` and its collision face for one
    /// that is never drawn
    pub place: (u32, u16, u32),
}

/// One material of a level's faces
#[derive(Clone, Copy, Debug)]
pub struct LevelMaterial<'a> {
    pub picture: &'a str,
    /// What goes through it
    pub passes_shots: bool,
    pub passes_grenades: bool,
    pub passes_blasts: bool,
}

/// What a level draws: its objects in the level's order, each with its faces batched by material and its texture
/// coordinates, and the materials they name. The light on the corners is baked from these (`lighting::Lighting::bake`).
#[derive(Clone, Copy)]
pub struct DrawnLevel<'a> {
    pub objects: &'a [map::Object],
    pub materials: &'a map::Materials,
}

/// A door a doorway may hold, as the map finds the locked ones
pub struct DoorPlace<'a> {
    pub name: &'a str,
    pub room: Option<u32>,
    pub at: V3,
    pub locked: bool,
}

/// Where a level was read from
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelSource {
    pub game: String,
    /// The mods searched, the first first
    pub mods: Vec<String>,
    pub map: PathBuf,
}

impl LevelSource {
    /// The level at `map`, read from the install in use
    pub fn of(map: &Path) -> LevelSource {
        LevelSource::of_roots(map, &crate::gamedata::root_or_here(), &crate::gamedata::current().roots)
    }

    /// `of` in the game at `root`, whose search folders are `roots`: the mods are those that lie in a mods folder
    fn of_roots(map: &Path, root: &Path, roots: &[PathBuf]) -> LevelSource {
        let game = crate::gamespec::detect(root).map_or_else(String::new, |g| g.title.to_string());
        let in_mods = |dir: &&PathBuf| dir.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("mods"));
        let mods = roots.iter().filter(in_mods).filter_map(|dir| dir.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        LevelSource { game, mods, map: map.to_path_buf() }
    }
}

impl std::fmt::Debug for dyn Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Level({})", self.source().map.display())
    }
}

pub trait Level {
    /// The glows at the lamps the level lists
    fn halos(&self) -> Vec<crate::halo::Halo> {
        Vec::new()
    }

    /// Whether a man's room cannot be told on this level, so that every room is drawn and every room is solid
    fn every_room(&self) -> bool {
        false
    }
    /// The objects and materials that are drawn
    fn drawn(&self) -> DrawnLevel<'_>;
    /// The level's walking graph as its file has it: none where it has no such file, an error where the file does
    /// not read
    fn graph(&self) -> anyhow::Result<Option<Sht>>;
    /// For each room of the graph, the object of the room in `drawn` and the places (`SolidFace::place`, without the
    /// object) of its faces that the graph lists as floors
    fn listed_floors(&self, sht: &Sht) -> Vec<(u32, HashSet<(u16, u32)>)>;
    /// Gives each floor triangle of the level's graph its plane, from the level's faces
    fn set_floor_planes(&self, sht: &mut Sht);
    /// `graph` with its floor planes, as a game stands on it; none where there is none or it does not read
    fn planed_graph(&self) -> Option<Sht> {
        let mut sht = self.graph().ok().flatten()?;
        self.set_floor_planes(&mut sht);
        Some(sht)
    }
    /// The doors a doorway may hold, in the level's order
    fn door_places(&self) -> Vec<DoorPlace<'_>>;
    /// The game, the mods and the map the level is of
    fn source(&self) -> &LevelSource;
    /// The rooms, each with its number and its floors as boxes
    fn rooms(&self) -> &Rooms;
    fn portals(&self) -> &[Portal];
    fn planning_levels(&self) -> &PlanningLevels;
    fn transitions(&self) -> &[Transition];
    /// The outline of every object of the level, in the level's order: the rooms' own objects among them (named
    /// after their room), which say how far a room goes
    fn room_bounds(&self) -> Vec<Outline<'_>>;
    /// The faces, in the level's order, which is part of play
    fn faces(&self) -> Vec<SolidFace>;
    /// The objects, by place in the level's list, that can carry a man over the floor under him
    fn carriers(&self) -> std::collections::HashSet<usize> {
        Default::default()
    }
    /// The doors and the animated objects, each with what its leaf is, in the order play numbers them
    fn doors(&self) -> Vec<Door>;
    fn panes(&self) -> Vec<Pane>;
    /// The floor triggers, their doors named by place in `doors`
    fn touchplates(&self, doors: &[Door]) -> Vec<Touchplate>;
    /// The ladders of the level itself: `ground` finds the highest floor at (x, z) at or below a height
    fn ladders(&self, ground: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<Ladder>;
    fn materials(&self) -> Vec<LevelMaterial<'_>>;
    /// The picture of one material, without the rest of them
    fn picture(&self, material: usize) -> Option<&str>;
    /// The objects with records of their own; none for a level whose format has no such records
    fn map_objects(&self) -> Vec<MapObject> {
        Vec::new()
    }
    /// The steam vents and smoke stacks of the level's records; none for a level whose format has no such records
    fn static_effects(&self) -> Vec<StaticEffect> {
        Vec::new()
    }
}

/// The flag on a group of an object's collision faces (`map::CollisionGroup::flags`) that leaves them
/// out of the walls: the original's loader skips such a group when it reads a room's walls
pub(crate) const NO_WALLS: u32 = 2;
/// The flag on a group of collision faces that bullets and grenades go through, whatever their
/// material: rm05's netting wall in room 202 (its netting cage in room 316, the same texture,
/// stops shots), and rm15's camouflage net, whose texture lets only bullets through
pub(crate) const SHOT_THROUGH: u32 = 8;
/// The flag on a group of collision faces that, with `SHOT_THROUGH`, leaves them out of what a ray meets at all
const OFF_RAY_GRID: u32 = 4 | SHOT_THROUGH;
/// The flag on a group of collision faces (`map::CollisionGroup::flags`) whose faces are floors
/// however steep, and so never walls: the ground outdoors, with the original's slope rule
pub(crate) const ANY_SLOPE_FLOOR: u32 = 0x40;
/// Where a collision face (`map::Tag`) names its group of drawn faces, for one that is not
/// drawn: then its corners are the object's collision vertices and its plane a collision plane
pub(crate) const NOT_DRAWN: u16 = u16::MAX;

pub(crate) fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn length(a: V3) -> f32 { (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt() }

/// The corners of a face from an object's vertices, if the indices are in range
fn corners(vertices: &[Vertex], i: [u16; 3]) -> Option<[V3; 3]> {
    let v = |k: u16| vertices.get(k as usize).map(|v| [v.x, v.y, v.z]);
    Some([v(i[0])?, v(i[1])?, v(i[2])?])
}

/// The unit normal of a face from the file's normal, or from the winding where that is empty;
/// None for a face with no area
pub(crate) fn unit_normal(file: V3, a: V3, b: V3, c: V3) -> Option<V3> {
    let scaled = |v: V3, s: f32| [v[0] * s, v[1] * s, v[2] * s];
    let l = length(file);
    if l > 1e-6 {
        return Some(scaled(file, 1.0 / l));
    }
    let gn = cross(sub(b, a), sub(c, a));
    let gl = length(gn);
    (gl > 1e-6).then(|| scaled(gn, 1.0 / gl))
}

/// The drawn faces of a model's `objects`, each with its normal, those left out whose material `passes`
pub(crate) fn model_faces(objects: &[map::Object], passes: impl Fn(usize) -> bool) -> Vec<([V3; 3], V3, usize)> {
    let mut out = Vec::new();
    for object in objects {
        for od in object.object_datas.iter().filter(|od| !passes(od.material as usize)) {
            for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                let Some([a, b, c]) = corners(&object.vertices, [i0, i1, i2]) else { continue };
                let file = od.faces.normals.get(i).map_or([0.0; 3], |f| [f.x, f.y, f.z]);
                if let Some(normal) = unit_normal(file, a, b, c) {
                    out.push(([a, b, c], normal, od.material as usize));
                }
            }
        }
    }
    out
}

/// The collision flags of each of an object's drawn faces (by group, then face): those every
/// group listing it has, so a face is no wall only if all its groups say so. A face in no group
/// has none, and is a wall that stops everything, as the level was before the groups were read.
fn drawn_face_flags(object: &map::Object) -> Vec<Vec<u32>> {
    let mut listed = object.object_datas.iter().map(|d| vec![None; d.faces.face_indices.len()]).collect::<Vec<Vec<Option<u32>>>>();
    for group in &object.collision_groups {
        for tag in group.indices.iter().filter_map(|&i| object.tags.get(i as usize)) {
            let face = listed.get_mut(tag.coord2.2 as usize).and_then(|g| g.get_mut(tag.face_index_1 as usize));
            if let Some(face) = face {
                *face = Some(face.unwrap_or(u32::MAX) & group.flags);
            }
        }
    }
    listed.into_iter().map(|g| g.into_iter().map(|f| f.unwrap_or(0)).collect()).collect()
}

/// The bit of a record's flags that lets its object carry a man
const CARRIES_FLAG: u32 = 0x1;

/// The faces of a `.map`, the flags of its collision groups turned into what they mean
fn map_faces(level: &Map) -> Vec<SolidFace> {
    let mut out = Vec::new();
    let glass_objects: Vec<usize> = crate::glass::panes(level).iter().map(|g| g.object).collect();
    let door_models: Vec<usize> = crate::door::doors(level).iter().map(|d| d.model_index).collect();
    let room_numbers: Vec<u32> = level.rooms.rooms.iter().filter_map(|r| r.section_name.parse().ok()).collect();
    for (object_index, object) in level.geometries.objects.iter().enumerate() {
        // Glass panes and door leaves are stored in their own space
        if glass_objects.contains(&object_index) || door_models.contains(&object_index) {
            continue;
        }
        let room = map::object_room(&object.name).filter(|n| room_numbers.contains(n));
        let flags = drawn_face_flags(object);
        // An object of the map with a record of its own stops a blast only if it cannot be destroyed and has a body
        // for rays
        let kind = level.dynamic_objects.dynamic_objects.iter().find_map(|d| match &d.kind {
            map::DynamicObjectKind::Dynamic { common, .. } | map::DynamicObjectKind::Animation { common, .. } if d.name.eq_ignore_ascii_case(&object.name) => Some(
                if crate::door::Toughness::of(&common.destruction_category) == crate::door::Toughness::Indestructible
                    && crate::door::RayBody::of(&common.collision_type_3d) != crate::door::RayBody::None { Blast::Object } else { Blast::Soft },
            ),
            _ => None,
        }).unwrap_or(Blast::Level);
        for (g, od) in object.object_datas.iter().enumerate() {
            // Every face: one whose normal is missing takes it from its corners. What a face
            // refers to that is not there is reported when the level is read (`Map::problems`);
            // a face with a corner missing has no shape and is left out.
            for (i, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                let Some([a, b, c]) = corners(&object.vertices, [i0, i1, i2]) else { continue };
                let fnorm = od.faces.normals.get(i).map_or([0.0; 3], |f| [f.x, f.y, f.z]);
                let Some(normal) = unit_normal(fnorm, a, b, c) else { continue };
                let stops = flags[g][i] & SHOT_THROUGH == 0;
                out.push(SolidFace {
                    corners: [a, b, c],
                    normal,
                    room,
                    material: Some(od.material as usize),
                    floor: true,
                    any_slope_floor: flags[g][i] & ANY_SLOPE_FLOOR != 0,
                    wall: flags[g][i] & NO_WALLS == 0,
                    stops_shots: stops,
                    stops_grenades: stops,
                    stops_blasts: stops,
                    blast: if flags[g][i] & OFF_RAY_GRID != 0 { Blast::Soft } else { kind },
                    rays: true,
                    place: (object_index as u32, g as u16, i as u32),
                });
            }
        }
        // The collision faces that are never drawn: boxes round tree trunks, posts, and walls
        // where what is drawn lets the body through
        for group in object.collision_groups.iter().filter(|g| g.flags & NO_WALLS == 0) {
            for (k, tag) in group.indices.iter().filter_map(|&i| object.tags.get(i as usize).map(|t| (i, t))) {
                if tag.coord2.2 != NOT_DRAWN {
                    continue;
                }
                let (i0, i1, i2) = tag.coord1;
                let Some([a, b, c]) = corners(&object.collisions.vertices, [i0, i1, i2]) else { continue };
                let plane = object.collisions.faces.get(tag.face_index_1 as usize).map_or([0.0; 3], |p| [p.x, p.y, p.z]);
                let Some(normal) = unit_normal(plane, a, b, c) else { continue };
                // No ray meets it, so it is nothing to a blast either
                out.push(SolidFace {
                    corners: [a, b, c],
                    normal,
                    room,
                    material: None,
                    floor: true,
                    any_slope_floor: group.flags & ANY_SLOPE_FLOOR != 0,
                    wall: true,
                    stops_shots: true,
                    stops_grenades: true,
                    stops_blasts: true,
                    blast: Blast::Level,
                    rays: false,
                    place: (object_index as u32, NOT_DRAWN, k as u32),
                });
            }
        }
    }
    out
}

impl Level for Map {
    fn halos(&self) -> Vec<crate::halo::Halo> {
        crate::halo::read(&self.dynamic_objects.dynamic_objects)
    }

    fn static_effects(&self) -> Vec<StaticEffect> {
        self.dynamic_objects.dynamic_objects.iter().filter_map(|d| match d.kind {
            // The record's name is its section's; it blows against its turn's third row
            map::DynamicObjectKind::StaticEffect => Some(StaticEffect {
                name: d.section_name.clone(),
                at: [d.tm.position.x, d.tm.position.y, d.tm.position.z],
                dir: [-d.tm.z_axis.x, -d.tm.z_axis.y, -d.tm.z_axis.z],
            }),
            _ => None,
        }).collect()
    }

    fn drawn(&self) -> DrawnLevel<'_> {
        DrawnLevel { objects: &self.geometries.objects, materials: &self.materials }
    }

    fn listed_floors(&self, sht: &Sht) -> Vec<(u32, HashSet<(u16, u32)>)> {
        let objects = &self.geometries.objects;
        sht.rooms.iter().filter_map(|room| {
            let index = objects.iter().position(|o| o.name == room.name)?;
            let object = &objects[index];
            // The listed collision faces, and the drawn faces they stand for
            let tags: HashSet<u32> = room.floor_tris.iter().map(|f| f.face as u32).collect();
            let drawn = tags.iter().filter_map(|&k| object.tags.get(k as usize))
                .filter(|t| t.coord2.2 != NOT_DRAWN).map(|t| (t.coord2.2, t.face_index_1 as u32));
            let listed = drawn.chain(tags.iter().map(|&k| (NOT_DRAWN, k))).collect();
            Some((index as u32, listed))
        }).collect()
    }

    fn graph(&self) -> anyhow::Result<Option<Sht>> {
        if crate::sht::beside(&self.source.map).is_none() {
            return Ok(None);
        }
        crate::sht::read(&self.source.map, self.portals.portals.len()).map(Some)
    }

    fn set_floor_planes(&self, sht: &mut Sht) {
        sht.set_floor_planes(&self.geometries.objects);
    }

    fn door_places(&self) -> Vec<DoorPlace<'_>> {
        self.dynamic_objects.dynamic_objects.iter().filter_map(|d| match &d.kind {
            map::DynamicObjectKind::RepeatableTouchplate { common, .. } => Some(DoorPlace {
                name: &d.section_name,
                room: map::object_room(&d.section_name),
                at: [d.tm.position.x, d.tm.position.y, d.tm.position.z],
                locked: common.unknown1 & crate::door::LOCKED_FLAG != 0,
            }),
            _ => None,
        }).collect()
    }

    fn source(&self) -> &LevelSource {
        &self.source
    }

    fn rooms(&self) -> &Rooms {
        &self.rooms
    }

    fn portals(&self) -> &[Portal] {
        &self.portals.portals
    }

    fn planning_levels(&self) -> &PlanningLevels {
        &self.planning_levels
    }

    fn transitions(&self) -> &[Transition] {
        &self.transitions.transitions
    }

    fn room_bounds(&self) -> Vec<Outline<'_>> {
        self.geometries.objects.iter().map(|o| Outline { name: &o.name, vertices: &o.vertices }).collect()
    }

    fn faces(&self) -> Vec<SolidFace> {
        map_faces(self)
    }

    fn carriers(&self) -> std::collections::HashSet<usize> {
        let records = &self.dynamic_objects.dynamic_objects;
        self.geometries.objects.iter().enumerate().filter(|(_, object)| records.iter().any(|d| match &d.kind {
            map::DynamicObjectKind::Dynamic { common, .. } | map::DynamicObjectKind::Animation { common, .. } => {
                common.unknown1 & CARRIES_FLAG != 0 && d.name.eq_ignore_ascii_case(&object.name)
            }
            _ => false,
        })).map(|(index, _)| index).collect()
    }

    fn doors(&self) -> Vec<Door> {
        crate::door::read_doors(self)
    }

    fn panes(&self) -> Vec<Pane> {
        crate::glass::read_panes(self)
    }

    fn touchplates(&self, doors: &[Door]) -> Vec<Touchplate> {
        crate::door::read_touchplates(self, doors)
    }

    fn ladders(&self, ground: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<Ladder> {
        crate::ladder::read_ladders(self, ground)
    }

    fn materials(&self) -> Vec<LevelMaterial<'_>> {
        let properties = crate::cxp::TextureProperties::load_or_warn();
        self.materials.materials.iter().map(|m| {
            let p = properties.of_material(&m.filename);
            let gun = p.is_some_and(|p| p.gun_pass);
            LevelMaterial { picture: &m.filename, passes_shots: gun, passes_grenades: p.is_some_and(|p| p.grenade_pass), passes_blasts: gun }
        }).collect()
    }

    fn picture(&self, material: usize) -> Option<&str> {
        self.materials.materials.get(material).map(|m| m.filename.as_str())
    }

    fn map_objects(&self) -> Vec<MapObject> {
        crate::mapobject::read(self)
    }
}

/// So that a holder of a shared level lends it as it is
impl<T: Level + ?Sized> Level for Rc<T> {
    fn every_room(&self) -> bool {
        (**self).every_room()
    }
    fn map_objects(&self) -> Vec<MapObject> {
        (**self).map_objects()
    }
    fn static_effects(&self) -> Vec<StaticEffect> {
        (**self).static_effects()
    }
    fn drawn(&self) -> DrawnLevel<'_> {
        (**self).drawn()
    }
    fn listed_floors(&self, sht: &Sht) -> Vec<(u32, HashSet<(u16, u32)>)> {
        (**self).listed_floors(sht)
    }
    fn carriers(&self) -> std::collections::HashSet<usize> {
        (**self).carriers()
    }
    fn graph(&self) -> anyhow::Result<Option<Sht>> {
        (**self).graph()
    }
    fn set_floor_planes(&self, sht: &mut Sht) {
        (**self).set_floor_planes(sht)
    }
    fn door_places(&self) -> Vec<DoorPlace<'_>> {
        (**self).door_places()
    }
    fn source(&self) -> &LevelSource {
        (**self).source()
    }
    fn rooms(&self) -> &Rooms {
        (**self).rooms()
    }

    fn portals(&self) -> &[Portal] {
        (**self).portals()
    }

    fn planning_levels(&self) -> &PlanningLevels {
        (**self).planning_levels()
    }

    fn transitions(&self) -> &[Transition] {
        (**self).transitions()
    }

    fn room_bounds(&self) -> Vec<Outline<'_>> {
        (**self).room_bounds()
    }

    fn faces(&self) -> Vec<SolidFace> {
        (**self).faces()
    }

    fn doors(&self) -> Vec<Door> {
        (**self).doors()
    }

    fn panes(&self) -> Vec<Pane> {
        (**self).panes()
    }

    fn touchplates(&self, doors: &[Door]) -> Vec<Touchplate> {
        (**self).touchplates(doors)
    }

    fn ladders(&self, ground: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<Ladder> {
        (**self).ladders(ground)
    }

    fn materials(&self) -> Vec<LevelMaterial<'_>> {
        (**self).materials()
    }

    fn picture(&self, material: usize) -> Option<&str> {
        (**self).picture(material)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{Hash, Hasher};
    use std::path::PathBuf;

    use super::{Blast, DoorPlace, DrawnLevel, Level, LevelMaterial, LevelSource, Outline, SolidFace, V3};
    use crate::sht::Sht;
    use crate::collision::{CollisionWorld, Params};
    use crate::map::{Map, PlanningLevel, PlanningLevels, Portal, Room, Rooms, Transition, Vertex};
    use crate::propagation::{self, Graph};
    use crate::sim::nav::Grid;

    use crate::visibility::Visibility;

    /// Every installed level
    fn stock_levels() -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir("data/map").into_iter().flatten().flatten()
            .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
            .collect();
        out.sort();
        out
    }

    /// `f` of every level, several levels at a time, the results in the levels' order
    fn over<T: Send>(levels: &[PathBuf], f: impl Fn(&std::path::Path) -> T + Sync) -> Vec<T> {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = levels.get(i) else { break };
                    let got = f(path);
                    done.lock().unwrap().push((i, got));
                });
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by_key(|d| d.0);
        done.into_iter().map(|d| d.1).collect()
    }

    /// Where the grids of the comparison are spread from: the middle of every portal, at its foot, in its two rooms
    fn seeds(map: &Map) -> Vec<(V3, Vec<u32>)> {
        map.portals.portals.iter().filter(|p| !p.coordinates.is_empty()).map(|p| {
            let k = p.coordinates.len() as f32;
            let x = p.coordinates.iter().map(|v| v.x).sum::<f32>() / k;
            let z = p.coordinates.iter().map(|v| v.z).sum::<f32>() / k;
            let y = p.coordinates.iter().map(|v| v.y).fold(f32::MAX, f32::min);
            ([x, y, z], vec![p.room, p.opposite_room])
        }).collect()
    }

    fn digest(text: &str) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        h.finish()
    }

    /// The level handed out through the trait is what the map holds, not a copy, and what is built of it is what is
    /// built of the map
    #[test]
    fn every_stock_level_is_the_same_through_the_trait() {
        let levels = stock_levels();
        if !std::path::Path::new("data/map").is_dir() {
            return;
        }
        assert!(!levels.is_empty(), "data/map holds no level");
        over(&levels, |path| {
            let map = crate::map::read(path).unwrap();
            let level: &dyn Level = &map;
            let name = path.display();
            assert!(std::ptr::eq(level.rooms(), &map.rooms), "{name}");
            assert!(std::ptr::eq(level.portals(), &map.portals.portals[..]), "{name}");
            assert!(std::ptr::eq(level.planning_levels(), &map.planning_levels), "{name}");
            assert!(std::ptr::eq(level.transitions(), &map.transitions.transitions[..]), "{name}");
            assert!(std::ptr::eq(level.drawn().objects, &map.geometries.objects[..]) && std::ptr::eq(level.drawn().materials, &map.materials), "{name}");
            assert_eq!(level.source().map, path, "{name}");
            assert_eq!(level.graph().unwrap().is_some(), crate::sht::beside(path).is_some(), "{name}: graph");
            let bounds = level.room_bounds();
            assert_eq!(bounds.len(), map.geometries.objects.len(), "{name}");
            for (b, o) in bounds.iter().zip(&map.geometries.objects) {
                assert!(std::ptr::eq(b.name, o.name.as_str()) && std::ptr::eq(b.vertices, &o.vertices[..]), "{name}: {}", o.name);
            }
            let world = CollisionWorld::from_map(&map, Params::default());
            let (vis, through) = (Visibility::new(&map), Visibility::new(level));
            assert_eq!(vis.canon(), through.canon(), "{name}: visibility");
            assert_eq!(Graph::of_map(&map).canon(), Graph::of_map(level).canon(), "{name}: sound paths");
            let seeds = seeds(&map);
            assert_eq!(Grid::new(&world, &map, &vis, &seeds).canon(), Grid::new(&world, level, &through, &seeds).canon(), "{name}: grid");
        });
        println!("{} stock levels read", levels.len());
    }

    /// A level that no `.map` file was read for: two rooms side by side along z with one doorway between them
    struct Made {
        rooms: Rooms,
        portals: Vec<Portal>,
        planning: PlanningLevels,
        outlines: Vec<(String, Vec<Vertex>)>,
        faces: Vec<SolidFace>,
        materials: crate::map::Materials,
        source: LevelSource,
    }

    impl Level for Made {
        fn rooms(&self) -> &Rooms {
            &self.rooms
        }
        fn portals(&self) -> &[Portal] {
            &self.portals
        }
        fn planning_levels(&self) -> &PlanningLevels {
            &self.planning
        }
        fn transitions(&self) -> &[Transition] {
            &[]
        }
        fn room_bounds(&self) -> Vec<Outline<'_>> {
            self.outlines.iter().map(|(name, vertices)| Outline { name, vertices }).collect()
        }
        fn faces(&self) -> Vec<SolidFace> {
            self.faces.clone()
        }
        fn doors(&self) -> Vec<crate::door::Door> {
            Vec::new()
        }
        fn panes(&self) -> Vec<crate::glass::Pane> {
            Vec::new()
        }
        fn touchplates(&self, _: &[crate::door::Door]) -> Vec<crate::door::Touchplate> {
            Vec::new()
        }
        fn ladders(&self, _: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<crate::ladder::Ladder> {
            Vec::new()
        }
        fn materials(&self) -> Vec<LevelMaterial<'_>> {
            Vec::new()
        }
        fn picture(&self, _: usize) -> Option<&str> {
            None
        }
        fn drawn(&self) -> DrawnLevel<'_> {
            DrawnLevel { objects: &[], materials: &self.materials }
        }
        fn graph(&self) -> anyhow::Result<Option<Sht>> {
            Ok(None)
        }
        fn set_floor_planes(&self, _: &mut Sht) {}
        fn listed_floors(&self, _: &Sht) -> Vec<(u32, std::collections::HashSet<(u16, u32)>)> {
            Vec::new()
        }
        fn door_places(&self) -> Vec<DoorPlace<'_>> {
            Vec::new()
        }
        fn source(&self) -> &LevelSource {
            &self.source
        }
    }

    /// A square face of the made level: a floor at `y`, or with `along_x` a wall standing at x = `at`
    fn square(at: f32, along_x: bool, half: f32) -> [SolidFace; 2] {
        let p = |u: f32, v: f32| if along_x { [at, v + half, u] } else { [u, at, v] };
        let normal = if along_x { [-1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let face = |a: V3, b: V3, c: V3| SolidFace {
            corners: [a, b, c], normal, room: None, material: None, floor: true, any_slope_floor: false, wall: true,
            stops_shots: true, stops_grenades: true, stops_blasts: true, blast: Blast::Level, rays: true, place: (0, 0, 0),
        };
        [face(p(-half, -half), p(half, -half), p(half, half)), face(p(-half, -half), p(half, half), p(-half, half))]
    }

    fn made() -> Made {
        let demo = crate::demo::map();
        let room = |name: &str, z0: f32, z1: f32| -> Room {
            let mut r = demo.rooms.rooms[0].clone();
            r.section_name = name.to_string();
            r.sherman_levels[0].tm_with_aabb[0].aabb = [-500.0, 0.0, z0, 500.0, 300.0, z1];
            r
        };
        let v = |x: f32, y: f32, z: f32| Vertex { x, y, z };
        let outline = |name: &str, z0: f32, z1: f32| (name.to_string(), vec![v(-500.0, 0.0, z0), v(500.0, 300.0, z1)]);
        Made {
            rooms: Rooms { section_id: 0, section_name: "Rooms".into(), rooms: vec![room("1", -1000.0, 0.0), room("2", 0.0, 1000.0)] },
            portals: vec![Portal { id: 1, name: "pd1_2".into(), coordinates: vec![v(-200.0, 0.0, 0.0), v(200.0, 0.0, 0.0), v(200.0, 300.0, 0.0), v(-200.0, 300.0, 0.0)], room: 1, opposite_room: 2 }],
            planning: PlanningLevels { section_id: 0, section_name: "PlanningLevels".into(), levels: vec![PlanningLevel { level_number: 1.0, floor_height: 0.0, room_names: vec!["1".into(), "2".into()] }] },
            outlines: vec![outline("1", -1000.0, 0.0), outline("2", 0.0, 1000.0)],
            faces: square(0.0, false, 1000.0).into_iter().chain(square(300.0, true, 200.0)).collect(),
            materials: crate::map::Materials { materials: Vec::new(), ..demo.materials.clone() },
            source: LevelSource::default(),
        }
    }

    #[test]
    fn a_made_level_goes_through_visibility_sound_paths_and_the_grid() {
        let level = made();
        let vis = Visibility::new(&level);
        assert_eq!(vis.rooms_holding(&level, [0.0, 50.0, -500.0], None), [1]);
        assert_eq!(vis.rooms_holding(&level, [0.0, 50.0, 500.0], None), [2]);
        let graph = Graph::of_map(&level);
        let heard = propagation::spread(&graph, [0.0, 150.0, -500.0], 1, 100.0, 5000.0, 1.0, &|_| false);
        assert!(heard.iter().any(|s| s.room == 2), "the sound does not reach room 2: {heard:?}");
        let mut world = CollisionWorld::flat_floor(5000.0, 3000.0);
        world.add_room_floor(1, 0.0, -1000.0, 0.0);
        world.add_room_floor(2, 0.0, 0.0, 1000.0);
        let (near, far) = ([0.0, 0.0, -500.0], [0.0, 0.0, 500.0]);
        let grid = Grid::for_squad(&world, &level, &vis, &[(near, vec![1])], &[], None);
        assert!(grid.path(&world, near, &[1], far, &[2], &[]).is_some(), "no way through the doorway: {} places", grid.len());
    }

    /// What is read of a level beside its collision world: doors and what each leaf is, touchplates, panes,
    /// ladders and the pictures a footstep asks for
    fn read_of(map: &Map, world: &CollisionWorld) -> String {
        let doors = crate::door::doors(map);
        let leaves: Vec<String> = doors.iter().map(|d| {
            format!("{:?}", (crate::door::knob(d), crate::door::leaf_box(d), crate::door::leaf_triangles(d), crate::door::breaking(d)))
        }).collect();
        let pictures: Vec<&str> = (0..).map_while(|m| map.picture(m)).collect();
        format!("{:?}", (leaves, crate::door::turned_down(map), crate::door::touchplates(map, &doors), crate::door::covered_portals(map, &doors),
            crate::glass::panes(map), crate::ladder::from_map(map, world), crate::ladder::ladder_lines(map), pictures))
    }

    #[test]
    fn a_levels_source_names_the_game_the_mods_in_order_and_the_map() {
        let game = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(game.path().join("data/map")).unwrap();
        std::fs::create_dir_all(game.path().join("data/texture")).unwrap();
        let roots = ["mods/Second", "Mods/First", "data"].map(|r| game.path().join(r));
        let source = LevelSource::of_roots(std::path::Path::new("data/map/a/a.map"), game.path(), &roots);
        assert_eq!(source, LevelSource { game: "Rogue Spear".into(), mods: vec!["Second".into(), "First".into()], map: "data/map/a/a.map".into() });
    }

    /// A game is played on a level no `.map` was read for: a man stands on its floor and walks along it
    #[test]
    fn a_made_level_starts_a_sim_and_a_man_walks_on_its_floor() {
        let level = std::rc::Rc::new(made());
        let world = CollisionWorld::from_level(level.as_ref(), Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 1, culling: true };
        let mut sim = crate::sim::Sim::new(level, world, config, None, Vec::new());
        let slot = sim.add_player([-100.0, 0.0, -500.0]).expect("room for a man");
        let from = sim.players[slot].player.pos;
        let forward = crate::sim::Input { forward: true, ..Default::default() };
        for _ in 0..60 {
            sim.tick(&[forward], 1.0 / 60.0);
        }
        let to = sim.players[slot].player.pos;
        assert!((to[0] - from[0]).hypot(to[2] - from[2]) > 50.0, "he did not walk: {from:?} to {to:?}");
        assert!(to[1].abs() < 1.0, "he left the floor: {to:?}");
    }

    #[test]
    fn a_made_level_builds_a_collision_world_a_man_stands_in_and_a_shot_stops_in() {
        let world = CollisionWorld::from_level(&made(), Params::default());
        assert_eq!(world.ground_at(0.0, 0.0, 100.0), Some(0.0), "no floor to stand on");
        let hit = world.shot_hit([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0).expect("the wall stops the shot");
        assert_eq!(hit.dist, 300.0);
    }

    #[test]
    fn what_a_face_means_is_what_the_world_does_with_it() {
        let with = |change: &dyn Fn(&mut SolidFace), wall: bool| {
            let mut level = made();
            level.faces.iter_mut().skip(if wall { 2 } else { 0 }).take(2).for_each(change);
            CollisionWorld::from_level(&level, Params::default())
        };
        let shot = |w: &CollisionWorld| w.shot_hit([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0).map(|h| h.dist);
        let walked = |w: &CollisionWorld| w.body_raycast([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0);
        assert_eq!(with(&|f| f.floor = false, false).ground_at(0.0, 0.0, 100.0), None, "a face that is no floor holds no one");
        let w = with(&|f| f.wall = false, true);
        assert_eq!((shot(&w), walked(&w)), (Some(300.0), None), "no wall: a body goes through, a shot does not");
        let w = with(&|f| (f.stops_shots, f.stops_grenades, f.stops_blasts) = (false, false, false), true);
        assert!(w.bullet_hit([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0).is_none(), "shot through");
        assert_eq!(walked(&w), Some(300.0));
        let w = with(&|f| f.rays = false, true);
        assert_eq!((shot(&w), walked(&w)), (None, Some(300.0)), "never drawn: a body stops, no ray does");
    }

    /// Prints a digest of the collision world, doors, touchplates, panes, ladders and footstep materials of every
    /// stock level, and how long the biggest level's collision world takes
    #[test]
    #[ignore]
    fn print_what_is_read_of_every_stock_level() {
        let levels = stock_levels();
        let lines = over(&levels, |path| {
            let map = crate::map::read(path).unwrap();
            let world = CollisionWorld::from_map(&map, Params::default());
            let line = format!("DIGEST {} {:016x} {:016x} faces {}", path.display(), digest(&world.canon()), digest(&read_of(&map, &world)), world.triangle_count());
            (world.triangle_count(), line)
        });
        lines.iter().for_each(|l| println!("{}", l.1));
        println!("DIGEST levels {}", levels.len());
        let Some(biggest) = (0..levels.len()).max_by_key(|&i| lines[i].0) else { return };
        let map = crate::map::read(&levels[biggest]).unwrap();
        let mut times: Vec<f64> = (0..21).map(|_| {
            let start = std::time::Instant::now();
            std::hint::black_box(CollisionWorld::from_map(&map, Params::default()).triangle_count());
            start.elapsed().as_secs_f64() * 1000.0
        }).collect();
        times.sort_by(f64::total_cmp);
        println!("TIME from_map {} median {:.2} ms, least {:.2} ms, of {}", levels[biggest].display(), times[times.len() / 2], times[0], times.len());
    }

    /// Prints a digest of what is built of every stock level, to hold one build's against another's
    #[test]
    #[ignore]
    fn print_what_is_built_of_every_stock_level() {
        let levels = stock_levels();
        let lines = over(&levels, |path| {
            let map = crate::map::read(path).unwrap();
            let world = CollisionWorld::from_map(&map, Params::default());
            let vis = Visibility::new(&map);
            let graph = Graph::of_map(&map);
            let ladders = crate::ladder::from_map(&map, &world);
            let sht = crate::sht::read_with_planes(path, &map).ok();
            let seeds = seeds(&map);
            let grid = Grid::new(&world, &map, &vis, &seeds);
            let squad = Grid::for_squad(&world, &map, &vis, &seeds, &ladders, sht.as_ref());
            format!("DIGEST {} {:016x} {:016x} {:016x} {:016x} places {} {}", path.display(), digest(&vis.canon()), digest(&graph.canon()), digest(&grid.canon()), digest(&squad.canon()), grid.len(), squad.len())
        });
        lines.iter().for_each(|l| println!("{l}"));
        println!("DIGEST levels {}", levels.len());
    }

    /// The calls the digest makes of the engine
    mod hands {
        use crate::level::Level;
        use crate::map::Map;
        use std::path::Path;

        pub fn graph(map: &Map, _: &Path) -> Option<crate::sht::Sht> {
            map.graph().ok().flatten()
        }
        pub fn drawn(map: &Map) -> (&[crate::map::Object], &crate::map::Materials) {
            (map.drawn().objects, map.drawn().materials)
        }
        pub fn wires(map: &Map, _: &Path) -> String {
            format!("{:?}", (crate::map_view::walls_of_level(map), crate::map_view::room_plans_with_locks(map, &[]), crate::map_view::wire(map)))
        }
        pub fn locked(map: &Map) -> Vec<String> {
            let mut l: Vec<String> = crate::map_view::wire::locked_doorways(map).into_iter().collect();
            l.sort();
            l
        }
        #[allow(clippy::too_many_arguments)]
        pub fn place(teams: &mut Vec<crate::mission::Team>, map: &Map, _: &Path, _: usize, seed: u64, zones: &[crate::mission::Zone], refused: Option<(&[crate::mission::Zone], &std::collections::HashMap<u32, u32>)>) -> anyhow::Result<usize> {
            crate::mission::place_hunt_with(teams, crate::mission::HUNT_TERRORISTS, map, seed, &Default::default(), &[], crate::mission::Spacing::Off, zones, refused)
        }
    }

    /// Everything of the graph, the light, the drawing and the map that is read of one level, as digests
    fn l3_of(path: &std::path::Path) -> (usize, String) {
        let map = crate::map::read(path).unwrap();
        let mut world = CollisionWorld::from_map(&map, Params::default());
        let graph = hands::graph(&map, path);
        let planed = crate::sht::read_with_planes(path, &map).ok();
        if let Some(sht) = &planed {
            world.set_listed_floors(&map, sht);
        }
        let strips = planed.as_ref().map(|sht| {
            crate::ladder::from_walls(sht, world.params().height, crate::ladder::StripMotions::from_files(), &crate::ladder::ladder_lines(&map), |x, z, max_y| world.ground_at(x, z, max_y)).ladders
        });
        let dmp = path.with_extension("dmp");
        let dmp = if crate::gamedata::resolve(&dmp).is_some() { crate::dmp::read(&dmp).unwrap_or_else(|_| crate::dmp::Dmp::none()) } else { crate::dmp::Dmp::none() };
        let baked = crate::lighting::Lighting::new(dmp, crate::lighting::gamma_table(0.9)).bake(&map);
        let (objects, materials) = hands::drawn(&map);
        let layers: Vec<String> = objects.iter().map(|o| { let l = crate::coplanar::layers(o); format!("{:?}{}", l.per_face, l.max) }).collect();
        let doors = crate::door::doors(&map);
        let draw = format!("{objects:?}{materials:?}{layers:?}{:?}", crate::door::covered_portals(&map, &doors));
        let line = format!(
            "DIGEST {} graph {:016x} planed {:016x} floors {:016x} light {:016x} draw {:016x} map {:016x} locked {:016x}",
            path.display(),
            digest(&format!("{graph:?}")),
            digest(&format!("{planed:?}")),
            digest(&format!("{}{strips:?}", world.canon())),
            digest(&format!("{:?}", (&baked.colors, &baked.doors))),
            digest(&draw),
            digest(&hands::wires(&map, path)),
            digest(&format!("{:?}", hands::locked(&map))),
        );
        (world.triangle_count(), line)
    }

    /// The starts of 50 seeds of every mission that draws its terrorists, with and without the insertion zones
    fn hunts_of(mission: &std::path::Path) -> Option<String> {
        if !crate::mission::kind_of(mission).random_terrorists() {
            return None;
        }
        let path = crate::mission::map_of(mission)?;
        let map = crate::map::read(&path).ok()?;
        let teams = crate::mission::read(mission).ok()?;
        let zones = crate::mission::layout(mission).insertions;
        let flags = crate::mission::room_flags(mission);
        let mut starts = String::new();
        let mut placed = 0;
        for seed in 0..50 {
            for with_zones in [false, true] {
                let mut teams = teams.clone();
                let refused = (with_zones && !zones.is_empty()).then_some((zones.as_slice(), &flags));
                let zones: &[crate::mission::Zone] = if with_zones { &zones } else { &[] };
                match hands::place(&mut teams, &map, &path, map.portals.portals.len(), seed, zones, refused) {
                    Ok(n) => placed += n,
                    Err(e) => starts.push_str(&format!("{e:#}")),
                }
                starts.push_str(&format!("{:?}", teams.iter().map(|t| &t.starts).collect::<Vec<_>>()));
            }
        }
        Some(format!("HUNT {} {:016x} placed {placed}", mission.display(), digest(&starts)))
    }

    /// Prints a digest of the walking graph, light, drawing and map of every stock level and of the hunt starts, and
    /// how long loading the biggest level takes, to hold one build's against another's
    #[test]
    #[ignore]
    fn print_what_is_drawn_and_walked_of_every_stock_level() {
        let levels = stock_levels();
        let lines = over(&levels, l3_of);
        lines.iter().for_each(|l| println!("{}", l.1));
        println!("DIGEST levels {}", levels.len());
        let mut missions: Vec<PathBuf> = std::fs::read_dir("data/mission").into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_file()).collect();
        missions.sort();
        let hunts: Vec<String> = over(&missions, hunts_of).into_iter().flatten().collect();
        hunts.iter().for_each(|l| println!("{l}"));
        println!("HUNT missions {}", hunts.len());
        let Some(biggest) = (0..levels.len()).max_by_key(|&i| lines[i].0) else { return };
        let path = &levels[biggest];
        let mut times: Vec<f64> = (0..11).map(|_| {
            let start = std::time::Instant::now();
            std::hint::black_box(l3_load(path));
            start.elapsed().as_secs_f64() * 1000.0
        }).collect();
        times.sort_by(f64::total_cmp);
        println!("TIME load {} median {:.2} ms, least {:.2} ms, of {}", path.display(), times[times.len() / 2], times[0], times.len());
    }

    /// What a game's load does with a level: read it, light it, build its collision world, read its graph
    fn l3_load(path: &std::path::Path) -> usize {
        let map = crate::map::read(path).unwrap();
        let dmp = crate::dmp::read(&path.with_extension("dmp")).unwrap_or_else(|_| crate::dmp::Dmp::none());
        let baked = crate::lighting::Lighting::new(dmp, crate::lighting::gamma_table(0.9)).bake(&map);
        let mut world = CollisionWorld::from_map(&map, Params::default());
        if let Ok(sht) = crate::sht::read_with_planes(path, &map) {
            world.set_listed_floors(&map, &sht);
        }
        world.triangle_count() + baked.colors.len()
    }
}
