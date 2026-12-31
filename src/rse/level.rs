//! A level of the later Red Storm engine (Ghost Recon, The Sum of All Fears) as the engine's `Level`, in Rogue Spear's
//! units and axes. The rules for people stay those of the game being played; only the level comes from here.
//!
//! What the later games keep here that the engine has no rule for is left out or neutral: a door with no clip that reads (it stands shut),
//! what breaks a door, foliage, what a picture lets through, and the objects a level places beside its rooms (drawn, not solid).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::map4::{self, Clip4, Entry4, Face4, Instance4, Level4, Object4};
use super::sht29::{self, Graph29};
use super::{env, xml};
use crate::collision::{CollisionWorld, ANY_SLOPE_LEAST_NY};
use crate::door::{self, Breaking, Door, Motion, Toughness, Touchplate, Track};
use crate::glass::{Kind, Pane, PaneTri};
use crate::ladder::Ladder;
use crate::level::{unit_normal, Blast, DoorPlace, DrawnLevel, Level, LevelMaterial, LevelSource, Outline, SolidFace};
use crate::map::{self, Collisions, Color4f, FaceNormal, Faces, FlashSpace, Material, Materials, ObjectData, PlanningLevel, PlanningLevels, Portal, Rooms, ShermanLevel,
    TextureAddressMode, TextureVertices, TransformationMatrix, TransformationWithAABB, Transition, TransitionCoords, UvCoord, Vec3f, Vertex};
use crate::mission::Zone;
use crate::sht::Sht;

type V3 = [f32; 3];

/// The second picture of one batch of a drawn object's faces (`map::ObjectData`): the level's baked light, or a
/// detail picture, over the base one, with its own coordinates in step with the batch's picture coordinates
pub struct Layer {
    /// Index into the level's materials
    pub material: usize,
    pub uvs: Vec<[f32; 2]>,
}

/// Where a mission starts its people: the environment file it names and its insertion zone, in the engine's units
pub struct MissionStart {
    pub environment: String,
    pub zone: Zone,
}

/// The first insertion zone of a mission file's text; none where it has none or does not read
pub fn mission_start(text: &str) -> Option<MissionStart> {
    fn zone(e: &xml::Element) -> Option<&xml::Element> {
        if e.name.eq_ignore_ascii_case("Zone") && e.attr("Insertion").is_some_and(|v| v.trim() != "0") {
            return Some(e);
        }
        e.children.iter().find_map(zone)
    }
    let root = xml::parse(text).ok()?;
    let environment = root.child("Shell")?.child("Environment")?.text.trim().to_string();
    let zone = zone(&root)?;
    let corner = |name: &str| {
        let mut v = zone.attr(name)?.split(';').map(|t| t.trim().parse::<f32>().ok());
        let at = map4::place([v.next()??, v.next()??, v.next()??]);
        at.iter().all(|x| x.is_finite()).then_some(at)
    };
    Some(MissionStart { environment, zone: Zone::new(corner("Pos0")?, corner("Pos1")?) })
}

/// Into how many parts a side of an insertion zone is cut to look for a floor
const ZONE_GRID: u8 = 8;

/// Where a body stands in the middle of the insertion zone `zone`: the highest floor at or within a man's eye height
/// above its top; with no floor under the middle, under another of its points.
/// A zone's box may float over its floor, so there is no lower bound.
pub fn stand_in(world: &CollisionWorld, zone: &Zone) -> Option<V3> {
    let top = zone.max[1] + world.params().eye_height;
    stand_in_by(zone, |x, z| world.ground_at(x, z, top))
}

/// The mission file at `file` for a later level of `install`, as (the file to open, the name to record)
pub fn mission_file_of(install: &Path, file: &Path, held_to_install: bool) -> Result<(PathBuf, PathBuf)> {
    if !held_to_install {
        return Ok((file.to_path_buf(), file.strip_prefix(install).unwrap_or(file).to_path_buf()));
    }
    // Its links and `..` followed, both of them; the file opened is the one checked
    let real = |p: &Path| p.canonicalize().with_context(|| format!("no file {}", p.display()));
    let (open, root) = (real(file)?, real(install)?);
    let Ok(name) = open.strip_prefix(&root).map(Path::to_path_buf) else {
        anyhow::bail!("{} is not in {}: a hunt takes its mission from the game's own folder", file.display(), install.display());
    };
    Ok((open, name))
}

/// Why a later map's mission gives no hunt, in words for the player
pub fn mission_refusal(text: Option<&str>, no_roster: bool) -> Option<String> {
    if text.and_then(mission_start).is_none() {
        Some("This mission has no insertion zone to start the team in.".to_string())
    } else if no_roster {
        Some("There are no terrorists to hunt: none of Rogue Spear's or Black Ops's hunt files were found.".to_string())
    } else {
        None
    }
}

/// Why a hunt that placed `placed` terrorists, with a safe distance of `safe_metres`, is not played
pub fn nobody_to_hunt(placed: usize, safe_metres: u32) -> Option<String> {
    match (placed, safe_metres) {
        (0, 0) => Some("No terrorist could be placed on this level.".to_string()),
        (0, metres) => Some(format!("No terrorist could be placed: the safe distance of {metres} m leaves no room on this level.")),
        _ => None,
    }
}

/// `stand_in`, over the floor `ground` gives at (x, z)
fn stand_in_by(zone: &Zone, ground: impl Fn(f32, f32) -> Option<f32>) -> Option<V3> {
    let c = zone.center();
    // Its middle first, then the points of an even grid over it, nearest the middle first
    let along = |k: usize, i: u8| zone.min[k] + (zone.max[k] - zone.min[k]) * f32::from(i) / f32::from(ZONE_GRID);
    let mut spots: Vec<[f32; 2]> = (0..=ZONE_GRID).flat_map(|i| (0..=ZONE_GRID).map(move |j| [along(0, i), along(2, j)])).collect();
    let far = |p: &[f32; 2]| (p[0] - c[0]).hypot(p[1] - c[2]);
    spots.sort_by(|a, b| far(a).total_cmp(&far(b)));
    std::iter::once([c[0], c[2]]).chain(spots).find_map(|[x, z]| ground(x, z).map(|y| [x, y, z]))
}

/// Why the level at `map` cannot be walked, in words for the player: it does not read
pub fn walk_refusal_of(map: &Path) -> Option<String> {
    map4::read_level(map).err().map(|e| format!("This level could not be read: {e:#}"))
}

/// The walking graph beside the level at `path`, read against it; none where no file lies there
fn graph_beside(path: &Path, level: &Level4) -> Result<Option<Graph29>> {
    let name = path.with_extension("sht");
    let file = match (path.parent(), name.file_name().and_then(|n| n.to_str())) {
        (Some(dir), Some(name)) => env::find_file(&[dir.to_path_buf()], name),
        _ => None,
    };
    file.map(|file| sht29::read(&file, level)).transpose()
}

/// Why no hunt can be played on a level with the walking graph `graph`, in words for the player
fn hunt_refusal_of_graph(graph: Option<&Sht>) -> Option<String> {
    match graph {
        None => Some("Terrorists have nowhere to start: this level has no walking graph.".to_string()),
        Some(sht) if crate::sim::rules::hunt_points_of(sht).is_empty() => Some("Terrorists have nowhere to start on this level.".to_string()),
        Some(_) => None,
    }
}

/// Why no hunt can be played on the level at `map` with the mission file `mission`, in words for the player: the level
/// cannot be walked, its walking graph does not read or has no place for a terrorist to start, the mission has no
/// insertion zone, or there is no terrorist to place (`no_roster`). The launcher and the game both ask this
pub fn hunt_refusal_of(map: &Path, mission: &Path, no_roster: bool) -> Option<String> {
    let level = match map4::read_level(map) {
        Ok(level) => level,
        Err(e) => return Some(format!("This level could not be read: {e:#}")),
    };
    match graph_beside(map, &level) {
        Ok(graph) => hunt_refusal_of_graph(graph.as_ref().map(|g| &g.sht)),
        Err(e) => Some(format!("This level's walking graph could not be read: {e:#}")),
    }
    .or_else(|| mission_refusal(std::fs::read(mission).ok().map(|b| String::from_utf8_lossy(&b).into_owned()).as_deref(), no_roster))
}

/// A later game's level
pub struct LaterLevel {
    source: LevelSource,
    /// The rooms' and plain objects in the file's order, then one for each entry that places an object
    objects: Vec<map::Object>,
    layers: Vec<Vec<Option<Layer>>>,
    materials: Materials,
    faces: Vec<SolidFace>,
    panes: Vec<Pane>,
    /// Every door entry's name and place, built or not
    listed_doors: Vec<(String, V3)>,
    doors: Vec<Door>,
    rooms: Rooms,
    portals: Vec<Portal>,
    planning_levels: PlanningLevels,
    transitions: Vec<Transition>,
    graph: Option<Sht>,
    /// By room name, the faces (mesh, face) its graph lists as floors
    listed: HashMap<String, HashSet<(u16, u32)>>,
}

/// The flags of a mesh of a later level
const NO_FLOOR_NO_WALL: u32 = 0x2;
const SHOT_PASSES: u32 = 0x8;
const FLOOR_AT_ANY_SLOPE: u32 = 0x10;

fn vertex(p: V3) -> Vertex {
    Vertex { x: p[0], y: p[1], z: p[2] }
}

fn vec3(p: V3) -> Vec3f {
    Vec3f { x: p[0], y: p[1], z: p[2] }
}

/// A face's normal as the file's plane gives it, in the engine's axes
fn turned(plane: [f32; 4]) -> V3 {
    [plane[0], plane[2], plane[1]]
}

/// The object `source` as the engine draws it, named `name`, its vertices put where `at` says
fn drawn_object(source: &Object4, name: &str, at: Option<Instance4>, id: u32, untextured: u32) -> (map::Object, Vec<Option<Layer>>) {
    let placed = |v: V3| map4::place(at.map_or(v, |i| i.apply(v)));
    let mut layers = Vec::new();
    let object_datas = source.parts.iter().map(|part| {
        // Two corners of each face change places, as the change of axes turns the winding over
        let swapped = |f: &[u16; 3]| (f[0], f[2], f[1]);
        // With no baked light, the detail picture: either goes by the second coordinates
        let second = part.darkmap.or(part.detail_texture.filter(|_| !part.darkmap_uvs.is_empty()));
        layers.push(second.map(|m| Layer { material: m as usize, uvs: part.darkmap_uvs.clone() }));
        let normals = part.planes.iter().map(|&plane| {
            let n = turned(plane);
            FaceNormal { x: n[0], y: n[1], z: n[2], distance_origin_to_face: 0.0 }
        }).collect();
        ObjectData {
            material: part.texture.map_or(untextured, |t| t as u32),
            faces: Faces {
                normals,
                face_indices: part.faces.iter().map(swapped).collect(),
                // A part with no coordinates of its own (the files have such) goes by the one it is given below
                texture_indices: part.texture_faces.iter().map(|f| if part.uvs.is_empty() { (0, 0, 0) } else { swapped(f) }).collect(),
            },
            texture_vertices: TextureVertices {
                normals: Vec::new(),
                uv_coords: if part.uvs.is_empty() { vec![UvCoord { u: 0.0, v: 0.0 }] } else { part.uvs.iter().map(|&[u, v]| UvCoord { u, v }).collect() },
                face_colors: Vec::new(),
            },
        }
    }).collect();
    let object = map::Object {
        id,
        name: name.to_string(),
        object_id: id,
        object_name: name.to_string(),
        vertices: source.vertices.iter().map(|&v| vertex(placed(v))).collect(),
        object_datas,
        collisions: Collisions { vertices: Vec::new(), faces: Vec::new() },
        tags: Vec::new(),
        collision_groups: Vec::new(),
    };
    (object, layers)
}

/// The faces of one of the level's own objects, as the object `index` of the drawn ones, put where `at` says
fn object_faces(level: &Level4, source: usize, index: u32, room: Option<u32>, at: Option<Instance4>, out: &mut Vec<SolidFace>) {
    let (object, collision) = (&level.map.objects[source], &level.collision[source]);
    let parts = object.parts.iter().enumerate().map(|(i, part)| (collision.parts.get(i).map_or(0, |s| s.flags), part.faces.len(), Some(i)));
    let meshes = collision.meshes.iter().map(|m| (m.surface.flags, m.faces.len(), None));
    let all: Vec<(u32, usize, Option<usize>)> = parts.chain(meshes).collect();
    // Where one of a room's meshes is a floor at any slope, only such meshes hold floors
    let marked = all.iter().any(|&(flags, ..)| flags & FLOOR_AT_ANY_SLOPE != 0);
    for (mesh, &(flags, faces, part)) in all.iter().enumerate() {
        for face in 0..faces {
            let Some(Face4 { corners: [a, b, c], plane }) = level.face(source, mesh, face) else { continue };
            let placed = |v: V3| map4::place(at.map_or(v, |i| i.apply(v)));
            let (a, b, c) = (placed(a), placed(c), placed(b));
            // A normal turns with the object and does not move with it
            let [x, y, z, _] = plane;
            let [x, y, z] = at.map_or([x, y, z], |i| Instance4 { position: [0.0; 3], ..i }.apply([x, y, z]));
            let Some(normal) = unit_normal(turned([x, y, z, 0.0]), a, b, c) else { continue };
            let up = normal[1] > ANY_SLOPE_LEAST_NY;
            let floor = flags & NO_FLOOR_NO_WALL == 0 && (!marked || flags & FLOOR_AT_ANY_SLOPE != 0) && up;
            let rays = flags & SHOT_PASSES == 0;
            out.push(SolidFace {
                corners: [a, b, c],
                normal,
                room,
                material: part.and_then(|i| object.parts[i].texture).map(|t| t as usize),
                floor,
                any_slope_floor: floor && flags & FLOOR_AT_ANY_SLOPE != 0,
                wall: flags & NO_FLOOR_NO_WALL == 0,
                stops_shots: rays,
                stops_grenades: rays,
                stops_blasts: rays,
                blast: Blast::Level,
                rays,
                place: (index, mesh as u16, face as u32),
            });
        }
    }
}

/// An entry's axes and origin in the engine's space: a model's own axes as the entry turns them
fn standing(rotation: [[f32; 3]; 3], position: V3) -> ([V3; 3], V3) {
    let axis = |r: usize| [rotation[r][0], rotation[r][2], rotation[r][1]];
    ([axis(0), axis(2), axis(1)], map4::place(position))
}

/// A clip's keys in the engine's axes, their times as shares of the whole, and the seconds it all takes; none for a
/// clip with no key, or with what is not a time, a place or a turn
fn track(clip: &Clip4, rest_sound: String) -> Option<(Track, f32)> {
    let times = clip.positions.iter().map(|k| k.0).chain(clip.rotations.iter().map(|k| k.0));
    let last = times.clone().fold(0.0f32, f32::max);
    let seconds = last / clip.rate;
    let sound = times.into_iter().all(|t| t.is_finite() && t >= 0.0)
        && clip.positions.iter().flat_map(|k| k.1).all(f32::is_finite)
        && clip.rotations.iter().all(|k| k.1.iter().map(|x| x * x).sum::<f32>().is_normal());
    if !sound || !(seconds.is_finite() && seconds > 0.0) {
        return None;
    }
    let places = clip.positions.iter().map(|&(t, p)| (t / last, map4::place(p))).collect();
    // The change of axes mirrors, so a turn goes the other way about the swapped axis
    let turns = clip.rotations.iter().map(|&(t, [x, y, z, w])| (t / last, [-x, -z, -y, w])).collect();
    Some((Track { places, turns, rest_sound }, seconds))
}

/// The file of a door's sound property ("1:name.wav:..."); empty for none
fn sound_file(entry: &Entry4, key: &str) -> String {
    let name = entry.property(key).and_then(|v| v.split(':').nth(1)).unwrap_or("").trim();
    if name.eq_ignore_ascii_case("none") { String::new() } else { name.to_string() }
}

/// How far `track`'s leaf turns about the upright from its first key to its last, key by key, the way the engine's
/// swing turns (its own third axis toward its first)
fn swung(track: &Track, axes: [V3; 3]) -> f32 {
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    track.turns.windows(2).map(|k| {
        let (from, to) = (track.pose(k[0].0, axes, [0.0; 3]).0, track.pose(k[1].0, axes, [0.0; 3]).0);
        dot(to[2], from[0]).atan2(dot(to[2], from[2]))
    }).sum()
}

/// The door an entry and its leaf make, the drawn object `index`; none where its clip does not read, and it stands
/// shut. People use it by the rules of the game being played; it does not break, and takes that game's rule for a
/// bullet going through it
fn door(entry: &Entry4, leaf: &map::Object, index: usize, portals: &[Portal]) -> Option<(Door, Option<usize>)> {
    let (track, seconds) = track(entry.clip.as_ref()?, sound_file(entry, "stopSound"))?;
    let (axes, origin) = standing(entry.rotation, entry.position);
    let (axes, origin) = track.pose(0.0, axes, origin);
    let angle = swung(&track, axes);
    let motion = if angle.abs() > 1e-3 {
        Motion::Swing { angle }
    } else {
        let end = track.pose(1.0, axes, origin).1;
        let by: V3 = std::array::from_fn(|i| end[i] - origin[i]);
        let distance = (by[0] * by[0] + by[1] * by[1] + by[2] * by[2]).sqrt();
        Motion::Slide { dir: by.map(|x| x / distance.max(f32::MIN_POSITIVE)), distance }
    };
    let mut model = door::model_leaf(leaf);
    let (center_local, thin_axis) = door::middle_and_thin(&model);
    model.breaking = Breaking { toughness: Toughness::Indestructible, half_thin: (model.bounds.1[thin_axis] - model.bounds.0[thin_axis]) / 2.0, ..Breaking::default() };
    model.track = Some(track);
    let start = sound_file(entry, "startSound");
    let mut door = Door {
        name: entry.name.clone(),
        model: entry.name.clone(),
        model_index: index,
        origin,
        axes,
        motion,
        seconds,
        open_sound: start.clone(),
        close_sound: start,
        portal: None,
        rooms: map::object_room(&entry.name).into_iter().collect(),
        center_local,
        thin_axis,
        ray_body: door::RayBody::of(entry.property("collision3d").unwrap_or("")),
        resistance: door::resistance(entry.property("penetrationType").unwrap_or("")),
        attachments: Vec::new(),
        start_locked: false,
        auto: false,
        anim: None,
        loop_sound: String::new(),
        leaf: std::sync::Arc::new(model),
    };
    let within = door::doorway(portals, &mut door);
    Some((door, within))
}

/// A material of the later level's picture `name`
fn material(id: u32, name: &str) -> Material {
    let white = || Color4f { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    let black = || Color4f { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    Material {
        id,
        filename: name.to_string(),
        name: name.to_string(),
        opacity: 1.0,
        emissive_strength: 0.0,
        address_mode: TextureAddressMode::Wrap,
        ambient: white(),
        diffuse: white(),
        specular: black(),
        specular_level: 0.0,
        two_sided: false,
    }
}

fn room(source: &map4::Room4) -> map::Room {
    let boxed = |b: &map4::Box4| {
        // The engine's second axis is the file's third (up), and its third the file's second
        let axis = |r: usize| {
            let [x, y, z] = b.rotation[r];
            Vec3f { x, y: z, z: y }
        };
        let (lo, hi) = (map4::place(b.min), map4::place(b.max));
        TransformationWithAABB {
            tm: TransformationMatrix { x_axis: axis(0), y_axis: axis(2), z_axis: axis(1), position: vec3(map4::place(b.position)) },
            aabb: [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]],
        }
    };
    map::Room {
        section_id: 0,
        section_name: source.name.clone(),
        flash_space: FlashSpace::Open,
        unknown_flag: 0,
        weather_bounds: None,
        sherman_levels: source.floors.iter().map(|f| ShermanLevel {
            name: f.name.clone(),
            tm_with_aabb: f.boxes.iter().map(boxed).collect(),
            floors: f.numbers.clone(),
        }).collect(),
        floors: source.heights.iter().map(|&(n, h)| (n, h * map4::METRE)).collect(),
        unknown_list: Vec::new(),
    }
}

impl LaterLevel {
    /// The level `level` with its walking graph, of the install and file `source` names
    pub fn new(level: &Level4, graph: Option<Graph29>, source: LevelSource) -> LaterLevel {
        let mut materials: Vec<Material> = level.map.textures.iter().enumerate().map(|(i, t)| material(i as u32, t)).collect();
        let untextured = materials.len() as u32;
        materials.push(material(untextured, ""));

        let mut placed = vec![false; level.map.objects.len()];
        for entry in &level.entries {
            if let Some(used) = entry.object.and_then(|o| placed.get_mut(o)) {
                *used = true;
            }
        }
        let numbers: Vec<u32> = level.rooms.iter().filter_map(|r| r.name.parse().ok()).collect();
        let (mut objects, mut layers, mut faces) = (Vec::new(), Vec::new(), Vec::new());
        for (i, source) in level.map.objects.iter().enumerate().filter(|(i, _)| !placed[*i]) {
            let index = objects.len() as u32;
            let (object, layer) = drawn_object(source, &source.name, None, index, untextured);
            let room = map::object_room(&object.name).filter(|n| numbers.contains(n));
            objects.push(object);
            layers.push(layer);
            object_faces(level, i, index, room, None, &mut faces);
        }

        let portals: Vec<Portal> = level.portals.iter().enumerate().map(|(i, p)| Portal {
            id: i as u32,
            name: p.name.clone(),
            coordinates: p.points.iter().map(|&v| vertex(map4::place(v))).collect(),
            room: p.rooms[0],
            opposite_room: p.rooms[1],
        }).collect();
        let (mut panes, mut listed_doors, mut doors, mut openings) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for entry in &level.entries {
            let tagged = |tag: &str| entry.tags().any(|t| t.eq_ignore_ascii_case(tag));
            if tagged("door") {
                listed_doors.push((entry.name.clone(), map4::place(entry.position)));
            }
            let Some((source_index, source)) = entry.object.and_then(|o| Some((o, level.map.objects.get(o)?))) else { continue };
            let index = objects.len();
            let at = Instance4 { object: source_index, rotation: entry.rotation, position: entry.position };
            if tagged("door") {
                // A leaf that moves is drawn and solid where its door has it, so it is kept in its own space
                let (object, layer) = drawn_object(source, &entry.name, None, index as u32, untextured);
                if let Some((door, within)) = door(entry, &object, index, &portals) {
                    doors.push(door);
                    openings.push(within);
                    objects.push(object);
                    layers.push(layer);
                    continue;
                }
                let room = map::object_room(&entry.name).filter(|n| numbers.contains(n));
                object_faces(level, source_index, index as u32, room, Some(at), &mut faces);
            }
            let (object, layer) = drawn_object(source, &entry.name, Some(at), index as u32, untextured);
            if tagged("glass") {
                let tris: Vec<PaneTri> = object.object_datas.iter().flat_map(|od| {
                    let corner = |i: u16| object.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]);
                    let uv = |t: u16| od.texture_vertices.uv_coords.get(t as usize).map_or([0.0; 2], |u| [u.u, u.v]);
                    od.faces.face_indices.iter().zip(&od.faces.texture_indices).filter_map(move |(f, t)| {
                        Some(PaneTri { p: [corner(f.0)?, corner(f.1)?, corner(f.2)?], uv: [uv(t.0), uv(t.1), uv(t.2)] })
                    })
                }).collect();
                let kind = Kind::of_record(entry.property("penetrationType").unwrap_or(""));
                let material = object.object_datas.first().map_or(untextured, |d| d.material) as usize;
                panes.push(Pane { name: entry.name.clone(), kind, object: index, material, opacity: 1.0, tris });
            }
            objects.push(object);
            layers.push(layer);
        }

        door::pair_leaves(&portals, &mut doors, &openings);

        let listed = graph.as_ref().map(|g| {
            g.sht.rooms.iter().zip(&g.rooms).map(|(r, rest)| (r.name.clone(), rest.floors.iter().map(|f| (f.mesh, f.face as u32)).collect())).collect()
        }).unwrap_or_default();
        LaterLevel {
            source,
            objects,
            layers,
            materials: Materials { id: 0, materials },
            faces,
            panes,
            listed_doors,
            doors,
            rooms: Rooms { section_id: 0, section_name: String::new(), rooms: level.rooms.iter().map(room).collect() },
            portals,
            planning_levels: PlanningLevels {
                section_id: 0,
                section_name: String::new(),
                levels: level.planning_levels.iter().map(|l| PlanningLevel { level_number: l.number, floor_height: l.height * map4::METRE, room_names: l.rooms.clone() }).collect(),
            },
            transitions: level.transitions.iter().map(|t| Transition {
                name: t.name.clone(),
                coords: TransitionCoords { p1: vec3(map4::place(t.ends[0])), p2: vec3(map4::place(t.ends[1])) },
            }).collect(),
            graph: graph.map(|g| g.sht),
            listed,
        }
    }

    /// Whether every corner of the level is finite and near enough the origin to build its collision world from
    fn within_bounds(&self) -> Result<()> {
        let drawn = self.objects.iter().flat_map(|o| &o.vertices).map(|v| [v.x, v.y, v.z]);
        let solid = self.faces.iter().flat_map(|f| f.corners);
        let keys = self.doors.iter().flat_map(|d| d.leaf.track.iter().flat_map(|t| t.places.iter().map(|k| k.1)));
        let doors = self.listed_doors.iter().map(|d| d.1).chain(keys);
        crate::collision::check_extent(drawn.chain(solid).chain(doors))
    }

    /// The level at `map` (a path under the install at `install`) with the walking graph beside it
    pub fn open(install: &Path, map: &Path) -> Result<LaterLevel> {
        let path = install.join(map);
        let level = map4::read_level(&path)?;
        let graph = graph_beside(&path, &level)?;
        let game = crate::gamespec::detect(install).with_context(|| format!("no game at {}", install.display()))?;
        let level = LaterLevel::new(&level, graph, LevelSource { game: game.title.to_string(), mods: Vec::new(), map: map.to_path_buf() });
        level.within_bounds().with_context(|| path.display().to_string())?;
        Ok(level)
    }

    /// By drawn object, then by its batches: what is drawn over each
    pub fn second_layers(&self) -> &[Vec<Option<Layer>>] {
        &self.layers
    }
}

impl Level for LaterLevel {
    /// The later games split their outdoors into several rooms that overlap widely
    fn every_room(&self) -> bool {
        true
    }
    fn drawn(&self) -> DrawnLevel<'_> {
        DrawnLevel { objects: &self.objects, materials: &self.materials }
    }
    fn graph(&self) -> Result<Option<Sht>> {
        Ok(self.graph.clone())
    }
    fn listed_floors(&self, sht: &Sht) -> Vec<(u32, HashSet<(u16, u32)>)> {
        sht.rooms.iter().filter_map(|room| {
            let index = self.objects.iter().position(|o| o.name == room.name)?;
            Some((index as u32, self.listed.get(&room.name)?.clone()))
        }).collect()
    }
    /// The graph of a later level has its floor planes as it is read
    fn set_floor_planes(&self, _sht: &mut Sht) {}
    fn door_places(&self) -> Vec<DoorPlace<'_>> {
        self.listed_doors.iter().map(|(name, at)| DoorPlace { name, room: map::object_room(name), at: *at, locked: false }).collect()
    }
    fn source(&self) -> &LevelSource {
        &self.source
    }
    fn rooms(&self) -> &Rooms {
        &self.rooms
    }
    fn portals(&self) -> &[Portal] {
        &self.portals
    }
    fn planning_levels(&self) -> &PlanningLevels {
        &self.planning_levels
    }
    fn transitions(&self) -> &[Transition] {
        &self.transitions
    }
    fn room_bounds(&self) -> Vec<Outline<'_>> {
        // A leaf is in its own space, and no part of its room's outline
        let leaves: HashSet<usize> = self.doors.iter().map(|d| d.model_index).collect();
        self.objects.iter().enumerate().filter(|(i, _)| !leaves.contains(i)).map(|(_, o)| Outline { name: &o.name, vertices: &o.vertices }).collect()
    }
    fn faces(&self) -> Vec<SolidFace> {
        self.faces.clone()
    }
    fn doors(&self) -> Vec<Door> {
        self.doors.clone()
    }
    fn panes(&self) -> Vec<Pane> {
        self.panes.clone()
    }
    fn touchplates(&self, _doors: &[Door]) -> Vec<Touchplate> {
        Vec::new()
    }
    fn ladders(&self, _ground: &dyn Fn(f32, f32, f32) -> Option<f32>) -> Vec<Ladder> {
        Vec::new()
    }
    fn materials(&self) -> Vec<LevelMaterial<'_>> {
        self.materials.materials.iter().map(|m| LevelMaterial { picture: &m.filename, passes_shots: false, passes_grenades: false, passes_blasts: false }).collect()
    }
    fn picture(&self, material: usize) -> Option<&str> {
        self.materials.materials.get(material).map(|m| m.filename.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::super::map4::tests::later_files;
    use super::super::map4::{Box4, Clip4, Collision4, CollisionMesh4, Entry4, Floor4, Map4, Object4, Part4, PlanningLevel4, Portal4, Room4, Surface4, Transition4};
    use super::*;
    use crate::collision::{Params, Player};
    use crate::level::{cross, sub};

    const IDENTITY: [[f32; 3]; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

    fn surface(flags: u32) -> Surface4 {
        Surface4 { name: "NONE".into(), flags, kind: None }
    }

    /// An object of drawn parts, one face each: its corners (metres, Z up) counterclockwise seen from the side its
    /// normal points to, and its mesh's flags; then the meshes that are only for collision, each with its faces
    fn object(name: &str, parts: &[([[f32; 3]; 3], u32)], meshes: &[(u32, &[[[f32; 3]; 3]])]) -> (Object4, Collision4) {
        let plane = |c: [[f32; 3]; 3]| {
            let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let n = n.map(|v| v / l);
            [n[0], n[1], n[2], -(n[0] * c[0][0] + n[1] * c[0][1] + n[2] * c[0][2])]
        };
        let mut object = Object4 { name: name.into(), vertices: Vec::new(), parts: Vec::new() };
        let mut collision = Collision4::default();
        for &(c, flags) in parts {
            let at = object.vertices.len() as u16;
            object.vertices.extend(c);
            object.parts.push(Part4 {
                texture: Some(0), detail_texture: None, darkmap: Some(1), faces: vec![[at, at + 1, at + 2]], texture_faces: vec![[0, 1, 2]],
                uvs: vec![[0., 0.], [1., 0.], [1., 1.]], darkmap_uvs: vec![[0.25, 0.5], [0.5, 0.75], [0.75, 1.]], colours: vec![], planes: vec![plane(c)],
            });
            collision.parts.push(surface(flags));
        }
        for &(flags, faces) in meshes {
            let mut mesh = CollisionMesh4 { surface: surface(flags), faces: Vec::new() };
            for &c in faces {
                let at = collision.vertices.len() as u16;
                collision.vertices.extend(c);
                mesh.faces.push([at, at + 1, at + 2, collision.planes.len() as u16]);
                collision.planes.push(plane(c));
            }
            collision.meshes.push(mesh);
        }
        (object, collision)
    }

    /// A level of one room "1" from -20 to 20 metres across, with these objects and entries
    fn level(objects: Vec<(Object4, Collision4)>, entries: Vec<Entry4>) -> Level4 {
        let (objects, collision): (Vec<_>, Vec<_>) = objects.into_iter().unzip();
        let boxed = Box4 { rotation: IDENTITY, position: [10., 0., 0.], min: [-30., -20., 0.], max: [10., 20., 4.] };
        let room = Room4 { name: "1".into(), floors: vec![Floor4 { name: "shermanlevel01".into(), boxes: vec![boxed], numbers: vec![1.], unknown: 0 }], heights: vec![(1., 0.5)], unknown: (0, [0; 3]) };
        Level4 {
            map: Map4 { textures: vec!["a.rsb".into(), "dark.rsb".into()], objects, instances: vec![] },
            collision,
            entries,
            portals: vec![Portal4 { name: "p1_2".into(), points: vec![[1., 2., 0.], [1., 3., 0.], [1., 3., 2.], [1., 2., 2.]], rooms: [1, 2], unknown: 0 }],
            rooms: vec![room],
            transitions: vec![Transition4 { name: "shermantransition01".into(), ends: [[1., 2., 3.], [4., 5., 6.]] }],
            planning_levels: vec![PlanningLevel4 { number: 1., height: 0.5, rooms: vec!["1".into()] }],
        }
    }

    fn entry(id: u32, name: &str, properties: &str, position: [f32; 3], object: Option<usize>) -> Entry4 {
        Entry4 { id, name: name.into(), properties: properties.into(), rotation: IDENTITY, position, object, clip: None, unknown: vec![] }
    }

    /// The floor at height `z`, facing up: two triangles over the square of `half` metres round the origin
    fn floor(z: f32, half: f32) -> [[[f32; 3]; 3]; 2] {
        let h = half;
        [[[-h, -h, z], [h, -h, z], [h, h, z]], [[-h, -h, z], [h, h, z], [-h, h, z]]]
    }

    /// A wall across x at `x` metres, facing -x, 3 metres high
    fn wall(x: f32) -> [[[f32; 3]; 3]; 2] {
        [[[x, 10., 0.], [x, -10., 0.], [x, -10., 3.]], [[x, 10., 0.], [x, -10., 3.], [x, 10., 3.]]]
    }

    /// A face over x from 0 to 1 metre that rises `degrees` from level
    fn slope(degrees: f32) -> [[f32; 3]; 3] {
        let (s, c) = degrees.to_radians().sin_cos();
        [[0., -1., 0.], [c * 4., -1., s * 4.], [0., 1., 0.]]
    }

    fn built(parts: &[([[f32; 3]; 3], u32)], meshes: &[(u32, &[[[f32; 3]; 3]])]) -> LaterLevel {
        LaterLevel::new(&level(vec![object("1", parts, meshes)], vec![]), None, LevelSource::default())
    }

    fn world(level: &LaterLevel) -> CollisionWorld {
        let mut w = CollisionWorld::from_level(level, Params::default());
        w.set_original_slopes(true);
        w
    }

    /// The floor at 0 with a mesh of `flags` across x at 3 metres
    fn walled(flags: u32) -> CollisionWorld {
        let [a, b] = floor(0., 10.);
        world(&built(&[(a, 0), (b, 0)], &[(flags, &wall(3.))]))
    }

    #[test]
    fn a_metre_is_a_hundred_units_and_a_floor_faces_up_after_the_change_of_axes() {
        let [a, _] = floor(2., 10.);
        let faces = built(&[(a, 0)], &[]).faces();
        let [f] = &faces[..] else { panic!("one face, not {}", faces.len()) };
        assert!(f.corners.iter().all(|c| c[1] == 200.0), "2 m up is 200 units up: {:?}", f.corners);
        assert_eq!(f.normal, [0.0, 1.0, 0.0]);
        // (x, y, z) m is (100x, 100z, 100y)
        assert!(f.corners.contains(&[1000.0, 200.0, -1000.0]), "{:?}", f.corners);
        // Two corners changed places, so the corners still go round the normal
        let n = cross(sub(f.corners[1], f.corners[0]), sub(f.corners[2], f.corners[0]));
        assert!(n[1] > 0.0, "the corner order is against the normal: {n:?}");
        assert_eq!((f.room, f.rays, f.stops_shots), (Some(1), true, true));
    }

    #[test]
    fn a_part_with_no_texture_coordinates_is_drawn_with_ones_that_are_there() {
        let [a, _] = floor(0., 10.);
        let (mut source, collision) = object("1", &[(a, 0)], &[]);
        source.parts[0].uvs.clear();
        source.parts[0].darkmap_uvs.clear();
        let built = LaterLevel::new(&level(vec![(source, collision)], vec![]), None, LevelSource::default());
        let data = &built.drawn().objects[0].object_datas[0];
        let uvs = data.texture_vertices.uv_coords.len();
        assert!(data.faces.texture_indices.iter().all(|t| [t.0, t.1, t.2].iter().all(|&i| (i as usize) < uvs)), "{uvs} {:?}", data.faces.texture_indices);
    }

    #[test]
    fn a_level_with_huge_or_non_finite_coordinates_is_refused() {
        let [a, _] = floor(0., 10.);
        assert!(built(&[(a, 0)], &[]).within_bounds().is_ok());
        for bad in [f32::NAN, f32::INFINITY, -f32::INFINITY, 1.0e30, -1.0e9] {
            for axis in 0..3 {
                let mut face = a;
                face[1][axis] = bad;
                assert!(built(&[(face, 0)], &[]).within_bounds().is_err(), "{bad} on axis {axis}");
            }
        }
    }

    #[test]
    fn every_later_level_of_the_installs_is_within_bounds() {
        let mut most = 0.0f32;
        for f in later_files("map") {
            // A mod's `.map` files are not all levels
            let Ok(level) = super::super::map4::read_level(&f) else { continue };
            let level = LaterLevel::new(&level, None, LevelSource::default());
            level.within_bounds().unwrap_or_else(|e| panic!("{}: {e:#}", f.display()));
            most = level.faces().iter().flat_map(|f| f.corners).flatten().fold(most, |m, v| m.max(v.abs()));
        }
        eprintln!("EXTENT later {most}");
    }

    #[test]
    fn a_steep_face_of_flag_0x10_is_a_floor_and_one_without_is_a_wall() {
        let ground = built(&[(slope(60.), 0x10)], &[]);
        assert!(world(&ground).ground_at(100.0, 0.0, 1000.0).is_some(), "0x10 at 60 degrees holds a body");
        assert!(ground.faces()[0].any_slope_floor);
        let cliff = built(&[(slope(60.), 0x0)], &[]);
        assert_eq!(world(&cliff).ground_at(100.0, 0.0, 1000.0), None, "0x0 at 60 degrees is no floor");
        assert!(cliff.faces()[0].wall && !cliff.faces()[0].any_slope_floor);
    }

    #[test]
    fn in_a_room_with_a_0x10_mesh_only_those_faces_are_floors() {
        let [a, b] = floor(1., 10.);
        let [c, d] = floor(0., 10.);
        let level = built(&[(a, 0x0), (b, 0x0), (c, 0x10), (d, 0x10)], &[]);
        assert_eq!(world(&level).ground_at(0.0, 0.0, 300.0), Some(0.0));
        assert_eq!(built(&[(a, 0x0), (b, 0x0)], &[]).faces().iter().filter(|f| f.floor).count(), 2, "with no such mesh a flat face is a floor");
    }

    #[test]
    fn a_mesh_of_flag_0x2_is_neither_floor_nor_wall_and_stops_a_shot() {
        let [a, b] = floor(0., 10.);
        let faces = built(&[(a, 0x2), (b, 0x2)], &[]).faces();
        assert!(faces.iter().all(|f| !f.floor && !f.wall && f.stops_shots && f.rays));
    }

    #[test]
    fn a_mesh_of_flag_0x4_without_0x8_stops_a_shot_and_is_not_drawn() {
        let level = built(&[], &[(0x4, &wall(3.))]);
        assert!(level.drawn().objects.iter().all(|o| o.object_datas.is_empty()), "nothing of it is drawn");
        let w = walled(0x4);
        assert_eq!(w.shot_hit([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0).map(|h| h.dist), Some(300.0));
        assert!(w.wall_clearance(&Player::new([295.0, 0.0, 0.0])) < 0.0, "and a man");
    }

    #[test]
    fn a_mesh_of_flags_0xc_stops_a_man_and_not_a_shot() {
        let w = walled(0xc);
        assert!(w.shot_hit([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0).is_none(), "a shot goes through");
        assert_eq!(w.body_raycast([0.0, 100.0, 0.0], [1.0, 0.0, 0.0], 5000.0), Some(300.0));
        assert!(w.wall_clearance(&Player::new([295.0, 0.0, 0.0])) < 0.0, "a man does not stand in it");
    }

    #[test]
    fn rooms_portals_transitions_and_planning_floors_are_in_the_engines_units_and_axes() {
        let [a, _] = floor(0., 10.);
        let level = built(&[(a, 0)], &[]);
        let rooms = level.rooms();
        assert_eq!(rooms.rooms[0].section_name, "1");
        assert_eq!(rooms.rooms[0].floors, [(1.0, 50.0)]);
        assert_eq!(rooms.rooms[0].sherman_levels[0].name, "shermanlevel01");
        // The box runs from -20 to 20 m in x (its place and corners) and in y, and 4 m up
        assert_eq!(rooms.rooms[0].sherman_levels[0].tm_with_aabb[0].bounds(), [-2000.0, 0.0, -2000.0, 2000.0, 400.0, 2000.0]);
        assert_eq!(rooms.locate([0.0, 100.0, 1900.0], None), Some(0));
        let p = &level.portals()[0];
        assert_eq!((p.room, p.opposite_room, p.coordinates[2].x, p.coordinates[2].y, p.coordinates[2].z), (1, 2, 100.0, 200.0, 300.0));
        let t = &level.transitions()[0].coords;
        assert_eq!((t.p2.x, t.p2.y, t.p2.z), (400.0, 600.0, 500.0));
        let l = &level.planning_levels().levels[0];
        assert_eq!((l.level_number, l.floor_height, &l.room_names[..]), (1.0, 50.0, &["1".to_string()][..]));
        assert_eq!(level.room_bounds().iter().map(|o| o.name).collect::<Vec<_>>(), ["1"]);
    }

    #[test]
    fn a_part_keeps_its_picture_coordinates_and_its_light_layer_apart() {
        let [a, _] = floor(0., 10.);
        let level = built(&[(a, 0)], &[]);
        let drawn = level.drawn();
        let od = &drawn.objects[0].object_datas[0];
        assert_eq!(drawn.materials.materials[od.material as usize].filename, "a.rsb");
        let (t0, t1, t2) = od.faces.texture_indices[0];
        assert_eq!([t0, t1, t2], [0, 2, 1], "the coordinates change places with their corners");
        assert_eq!(od.texture_vertices.uv_coords[t1 as usize].u, 1.0);
        let light = level.second_layers()[0][0].as_ref().expect("a light layer");
        assert_eq!((light.material, &light.uvs[..]), (1, &[[0.25, 0.5], [0.5, 0.75], [0.75, 1.0]][..]));
    }

    // A part with no baked light goes by its detail picture, on the second coordinates; with neither, or no second
    // coordinates, there is no second picture
    #[test]
    fn a_part_with_no_baked_light_takes_its_detail_picture() {
        let [a, _] = floor(0., 10.);
        let (mut room, collision) = object("1", &[(a, 0)], &[]);
        let second = |room: &Object4| {
            let level = LaterLevel::new(&level(vec![(room.clone(), collision.clone())], Vec::new()), None, LevelSource::default());
            level.second_layers()[0][0].as_ref().map(|l| l.material)
        };
        (room.parts[0].darkmap, room.parts[0].detail_texture) = (Some(1), Some(2));
        assert_eq!(second(&room), Some(1), "the light first");
        room.parts[0].darkmap = None;
        assert_eq!(second(&room), Some(2));
        room.parts[0].darkmap_uvs.clear();
        assert_eq!(second(&room), None);
    }

    #[test]
    fn a_placed_pane_is_glass_and_a_door_is_listed() {
        let pane = object("glass2", &[([[-1., 0., 0.], [1., 0., 0.], [1., 0., 1.]], 0)], &[]);
        let leaf = object("leaf", &[([[-1., 0., 0.], [1., 0., 0.], [1., 0., 2.]], 0)], &[]);
        let [a, _] = floor(0., 10.);
        let entries = vec![
            entry(47, "1_<glass><n>pane", "model=glass2\r\npenetrationType=safetyGlass", [5., 6., 1.], Some(1)),
            entry(50, "1_<n><door>front", "model=leaf", [0., 0., 0.], Some(2)),
        ];
        let level = LaterLevel::new(&level(vec![object("1", &[(a, 0)], &[]), pane, leaf], entries), None, LevelSource::default());
        assert_eq!(level.faces().len(), 2, "the room's own face, and the door that cannot move");
        let panes = level.panes();
        let [p] = &panes[..] else { panic!("one pane, not {}", panes.len()) };
        assert_eq!((p.name.as_str(), p.kind, p.tris.len()), ("1_<glass><n>pane", crate::glass::Kind::Safety, 1));
        assert!(p.tris[0].p.contains(&[600.0, 100.0, 600.0]), "{:?}", p.tris[0].p);
        assert_eq!(level.drawn().objects[p.object].name, "1_<glass><n>pane");
        let doors = level.door_places();
        assert_eq!(doors.iter().map(|d| (d.name, d.room)).collect::<Vec<_>>(), [("1_<n><door>front", Some(1))]);
        // Its entry has no clip: it stands shut, a part of the level
        assert!(level.doors().is_empty());
        // A template is drawn where its entries put it, never where it is stored
        assert_eq!(level.drawn().objects.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["1", "1_<glass><n>pane", "1_<n><door>front"]);
    }

    /// A door's entry: its properties, the pose it stands at and the keys of its clip, times in ticks of 4800 a second
    fn door_entry(name: &str, position: [f32; 3], positions: Vec<(f32, [f32; 3])>, rotations: Vec<(f32, [f32; 4])>, extra: &str) -> Entry4 {
        let properties = format!("model=leaf\r\npenetrationType=solidThinWood\r\ncollision3d=polygon\r\nstartSound=1:e_wdooro.wav:0:0:None:\r\nstopSound=1:e_wdoorc.wav:0:0:None:\r\n{extra}");
        let mut e = entry(50, name, &properties, position, Some(1));
        e.clip = Some(Clip4 { largest: 0.0, smallest: 0.0, rate: 4800.0, positions, rotations, unknown: ([0; 3], [1, 1, 0]) });
        e
    }

    /// A level with a floor and one door entry, its leaf 1.2 m along x from the hinge and 2.4 m high
    fn doored(e: Entry4) -> LaterLevel {
        let [a, _] = floor(0., 10.);
        let leaf = object("leaf", &[([[0., 0., 0.], [1.2, 0., 0.], [1.2, 0., 2.4]], 0), ([[0., 0., 0.], [1.2, 0., 2.4], [0., 0., 2.4]], 0)], &[]);
        LaterLevel::new(&level(vec![object("1", &[(a, 0)], &[]), leaf], vec![e]), None, LevelSource::default())
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.05)
    }

    /// The quaternion of a turn of `degrees` about the file's up
    fn about_up(degrees: f32) -> [f32; 4] {
        let (s, c) = (degrees.to_radians() / 2.0).sin_cos();
        [0.0, 0.0, s, c]
    }

    const HINGE: [f32; 3] = [2., 3., 0.];

    #[test]
    fn a_swinging_door_goes_from_its_first_key_to_its_last_in_the_clips_time() {
        let level = doored(door_entry("1_<n><door>front", HINGE, vec![], vec![(0.0, about_up(0.0)), (4000.0, about_up(90.0))], ""));
        let doors = level.doors();
        let [d] = &doors[..] else { panic!("one door, not {}", doors.len()) };
        assert!((d.seconds - 4000.0 / 4800.0).abs() < 1e-5, "{}", d.seconds);
        // The leaf's far edge, 1.2 m along x shut, ends 1.2 m along the file's y, the engine's third axis
        assert!(near(d.place([120.0, 0.0, 0.0], 0.0), [320.0, 0.0, 300.0]), "{:?}", d.place([120.0, 0.0, 0.0], 0.0));
        assert!(near(d.place([120.0, 0.0, 0.0], 1.0), [200.0, 0.0, 420.0]), "{:?}", d.place([120.0, 0.0, 0.0], 1.0));
        let half = 120.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(near(d.place([120.0, 0.0, 0.0], 0.5), [200.0 + half, 0.0, 300.0 + half]), "{:?}", d.place([120.0, 0.0, 0.0], 0.5));
        let crate::door::Motion::Swing { angle } = d.motion else { panic!("{:?}", d.motion) };
        assert!((angle.abs() - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{angle}");
        // The engine's own swing by that angle agrees with the keys, so what goes by the angle goes the right way
        let mut plain = d.clone();
        plain.leaf = Default::default();
        assert!(near(plain.place([120.0, 0.0, 0.0], 1.0), d.place([120.0, 0.0, 0.0], 1.0)));
        assert!(near(d.unplace(d.place([10.0, 20.0, 30.0], 0.3), 0.3), [10.0, 20.0, 30.0]));
        assert_eq!((d.rooms.clone(), d.model.as_str(), d.ray_body), (vec![1], "1_<n><door>front", crate::door::RayBody::Polygon));
        assert_eq!(level.drawn().objects[d.model_index].name, d.model);
    }

    #[test]
    fn a_door_of_more_keys_than_two_is_where_each_key_puts_it() {
        let turns = vec![(0.0, about_up(0.0)), (320.0, about_up(10.0)), (2400.0, about_up(110.0)), (2880.0, about_up(108.0))];
        let level = doored(door_entry("1_<n><door>front", HINGE, vec![], turns, ""));
        let d = &level.doors()[0];
        for (ticks, degrees) in [(320.0f32, 10.0f32), (1360.0, 60.0), (2400.0, 110.0), (2880.0, 108.0)] {
            let (s, c) = degrees.to_radians().sin_cos();
            let at = d.place([120.0, 0.0, 0.0], ticks / 2880.0);
            assert!(near(at, [200.0 + 120.0 * c, 0.0, 300.0 + 120.0 * s]), "{ticks}: {at:?}");
        }
        let crate::door::Motion::Swing { angle } = d.motion else { panic!("{:?}", d.motion) };
        assert!((angle.abs().to_degrees() - 108.0).abs() < 0.01);
    }

    #[test]
    fn a_sliding_door_follows_its_position_keys() {
        let ends = vec![(0.0, HINGE), (3200.0, [3.39, 3., 0.])];
        let d = doored(door_entry("1_<n><door>slide", HINGE, ends, vec![], "")).doors().remove(0);
        assert!((d.seconds - 3200.0 / 4800.0).abs() < 1e-5);
        assert!(near(d.place([0.0; 3], 1.0), [339.0, 0.0, 300.0]) && near(d.place([0.0; 3], 0.5), [269.5, 0.0, 300.0]), "{:?}", d.place([0.0; 3], 1.0));
        let crate::door::Motion::Slide { dir, distance } = d.motion else { panic!("{:?}", d.motion) };
        assert!(near(dir, [1.0, 0.0, 0.0]) && (distance - 139.0).abs() < 0.01, "{dir:?} {distance}");
        // A slide that bends goes by its keys, not straight from end to end
        let bent = vec![(0.0, HINGE), (1600.0, [2., 3.5, 0.]), (3200.0, [3., 3.5, 0.])];
        let d = doored(door_entry("1_<n><door>slide", HINGE, bent, vec![], "")).doors().remove(0);
        assert!(near(d.place([0.0; 3], 0.5), [200.0, 0.0, 350.0]), "{:?}", d.place([0.0; 3], 0.5));
    }

    #[test]
    fn a_later_door_keeps_its_sounds_takes_rogue_spears_piercing_and_does_not_break() {
        let d = doored(door_entry("1_<n><door>front", HINGE, vec![], vec![(0.0, about_up(0.0)), (4000.0, about_up(90.0))], "destroycatagory=light")).doors().remove(0);
        assert_eq!((d.open_sound.as_str(), d.close_sound.as_str()), ("e_wdooro.wav", "e_wdooro.wav"), "startSound plays as it starts either way");
        assert_eq!(d.leaf.track.as_ref().map(|t| t.rest_sound.as_str()), Some("e_wdoorc.wav"));
        assert_eq!(d.resistance, crate::door::resistance("solidThinWood"));
        assert_eq!(d.leaf.breaking.toughness, crate::door::Toughness::Indestructible);
        assert!(d.leaf.breaking.debris.is_empty() && !d.auto && !d.start_locked);
    }

    #[test]
    fn a_door_with_no_clip_stands_shut_and_one_with_no_leaf_is_left_out() {
        let mut e = door_entry("1_<n><door>stuck", HINGE, vec![], vec![], "");
        e.clip = None;
        let level = doored(e);
        assert!(level.doors().is_empty());
        let walls = level.faces().into_iter().filter(|f| f.wall && !f.floor).collect::<Vec<_>>();
        assert_eq!(walls.len(), 2, "its two faces are the level's own");
        assert!(walls.iter().flat_map(|f| f.corners).any(|c| near(c, [320.0, 240.0, 300.0])), "where its entry puts it");
        let mut gone = door_entry("1_<n><door>none", HINGE, vec![], vec![(0.0, about_up(0.0)), (4000.0, about_up(90.0))], "");
        gone.object = None;
        assert!(doored(gone).doors().is_empty());
    }

    #[test]
    fn a_door_whose_keys_are_not_numbers_stands_shut() {
        let level = doored(door_entry("1_<n><door>bad", HINGE, vec![], vec![(0.0, about_up(0.0)), (4000.0, [f32::NAN; 4])], ""));
        assert!(level.doors().is_empty() && level.within_bounds().is_ok());
    }

    /// The stock maps of the installs: every door with a leaf and a clip moves, and shut it stands where its entry puts it
    #[test]
    fn the_stock_doors_give_a_motion() {
        let (mut doors, mut entries, mut maps, mut with, mut turned) = (0, 0, 0, 0, 0);
        let mut sides = [0; 3];
        for f in later_files("map") {
            let Ok(level4) = super::super::map4::read_level(&f) else { continue };
            let level = LaterLevel::new(&level4, None, LevelSource::default());
            let listed: Vec<&Entry4> = level4.entries.iter().filter(|e| e.tags().any(|t| t.eq_ignore_ascii_case("door"))).collect();
            let built = level.doors();
            (maps, entries, doors, with) = (maps + 1, entries + listed.len(), doors + built.len(), with + usize::from(!built.is_empty()));
            for d in &built {
                sides[d.rooms.len().min(2)] += 1;
                let e = listed.iter().find(|e| e.name == d.name && near(map4::place(e.position), d.origin)).unwrap_or_else(|| panic!("{}: {} is not where its entry is", f.display(), d.name));
                for p in [[100.0, 0.0, 0.0], [0.0, 0.0, 100.0]] {
                    let file = map4::place(Instance4 { object: 0, rotation: e.rotation, position: e.position }.apply([p[0] / 100.0, p[2] / 100.0, p[1] / 100.0]));
                    if !d.place(p, 0.0).iter().zip(file).all(|(a, b)| (a - b).abs() < 2.0) {
                        eprintln!("{}: {} shuts away from its entry's turn", f.display(), d.name);
                        turned += 1;
                        break;
                    }
                }
                let moved = [[0.0; 3], [100.0, 100.0, 100.0]].iter().any(|&p| !near(d.place(p, 0.0), d.place(p, 1.0)));
                assert!(moved && d.seconds > 0.0, "{}: {} does not move", f.display(), d.name);
            }
        }
        if maps == 51 + 19 {
            // 605 listed: one has no clip, fifteen name no model
            assert_eq!((entries, doors), (605, 589));
            // Shut is the clip's first key: in one door that is not how its entry is turned
            assert_eq!(turned, 1);
        }
        if maps > 0 {
            eprintln!("DOORS {doors} of {entries} listed, in {with} of {maps} maps; with no room, one, two: {sides:?}");
        }
    }

    #[test]
    fn castle_opens_with_its_doors_in_their_doorways() {
        for map in later_files("map").iter().filter(|m| m.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mp_castle.map"))) {
            assert_eq!(walk_refusal_of(map), None);
            let install = map.ancestors().find(|a| a.join("Mods").is_dir()).unwrap();
            let level = LaterLevel::open(install, map.strip_prefix(install).unwrap()).unwrap();
            let doors = level.doors();
            assert_eq!(doors.len(), level.door_places().len(), "every door of Castle moves");
            let dirs = super::env::sound_dirs(install, map);
            for d in &doors {
                let c = d.center(0.0);
                eprintln!("DOORS castle {} at {c:?} normal {:?} portal {:?} rooms {:?} {:?} {}s", d.name, d.normal(), d.portal, d.rooms, d.motion, d.seconds);
                for name in [&d.open_sound, &d.leaf.track.as_ref().unwrap().rest_sound] {
                    assert!(super::env::find_file(&dirs, name).is_some(), "{name}");
                }
            }
            let portals = doors.iter().filter(|d| d.portal.is_some()).count();
            eprintln!("DOORS castle {portals} of {} in a portal, of {}", doors.len(), level.portals().len());
            assert!(portals > 0);
        }
    }

    // (by symbolic links, which the other systems have no call for in the standard library)
    #[cfg(unix)]
    #[test]
    fn a_hunts_mission_must_lie_in_the_install() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("game");
        std::fs::create_dir_all(install.join("Mods")).unwrap();
        std::fs::write(install.join("Mods/a.mis"), "a").unwrap();
        std::fs::write(dir.path().join("out.mis"), "b").unwrap();
        std::os::unix::fs::symlink(dir.path().join("out.mis"), install.join("Mods/link.mis")).unwrap();
        std::os::unix::fs::symlink(&install, dir.path().join("linked")).unwrap();
        let (open, name) = mission_file_of(&dir.path().join("linked"), &install.join("Mods/a.mis"), true).unwrap();
        assert_eq!((open, name), (install.join("Mods/a.mis").canonicalize().unwrap(), PathBuf::from("Mods/a.mis")));
        for outside in [dir.path().join("out.mis"), install.join("Mods/link.mis"), install.join("Mods/../../out.mis")] {
            let why = mission_file_of(&install, &outside, true).unwrap_err().to_string();
            assert!(why.contains("is not in"), "{why}");
            // Walking alone takes any file
            assert!(mission_file_of(&install, &outside, false).is_ok());
        }
    }

    #[test]
    fn a_map_is_hunted_on_only_with_a_zone_and_a_roster() {
        let zoned = r#"<Mission><Shell><Environment>e.env</Environment></Shell><Zone Insertion="1" Pos0="0;0;0" Pos1="1;1;0"/></Mission>"#;
        assert_eq!(mission_refusal(Some(zoned), false), None);
        for text in [None, Some("<Mission/>"), Some("not xml")] {
            assert_eq!(mission_refusal(text, false).unwrap(), "This mission has no insertion zone to start the team in.");
        }
        assert_eq!(mission_refusal(Some(zoned), true).unwrap(), "There are no terrorists to hunt: none of Rogue Spear's or Black Ops's hunt files were found.");
    }

    #[test]
    fn a_hunt_with_nobody_placed_is_not_played() {
        assert_eq!(nobody_to_hunt(1, 20), None);
        assert_eq!(nobody_to_hunt(0, 0).unwrap(), "No terrorist could be placed on this level.");
        assert_eq!(nobody_to_hunt(0, 20).unwrap(), "No terrorist could be placed: the safe distance of 20 m leaves no room on this level.");
    }

    #[test]
    fn a_zone_that_is_not_finite_is_no_zone() {
        let with = |corner: &str| format!(r#"<Mission><Shell><Environment>e.env</Environment></Shell><Zone Insertion="1" Pos0="{corner}" Pos1="1;1;0"/></Mission>"#);
        assert!(mission_start(&with("0;0;0")).is_some());
        for bad in ["nan;0;0", "0;inf;0", "0;0;-inf", "1e38;0;0"] {
            assert!(mission_start(&with(bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_zone_with_no_floor_under_its_middle_is_stood_in_elsewhere() {
        let zone = Zone::new([0.0; 3], [800.0, 0.0, 800.0]);
        let spot = stand_in_by(&zone, |x, _| (x > 650.0).then_some(5.0)).expect("a floor in the zone");
        assert!(spot[0] > 650.0 && spot[0] <= 800.0 && spot[1] == 5.0 && spot[2] == 400.0, "{spot:?}");
        assert_eq!(stand_in_by(&zone, |_, _| Some(1.0)), Some([400.0, 1.0, 400.0]));
        assert_eq!(stand_in_by(&zone, |_, _| None), None);
    }

    #[test]
    fn a_level_with_no_place_for_a_terrorist_says_so_in_plain_words() {
        assert_eq!(hunt_refusal_of_graph(None).unwrap(), "Terrorists have nowhere to start: this level has no walking graph.");
        assert_eq!(hunt_refusal_of_graph(Some(&Sht::default())).unwrap(), "Terrorists have nowhere to start on this level.");
    }

    // Rogue Spear's draw on the level's own graph: the number asked, each at a point of an area, by the seed alone
    #[test]
    fn a_hunt_on_castle_places_the_number_asked_by_its_seed() {
        let roster = crate::mission::borrowed_roster(&crate::gamedata::list("data/mission"));
        if roster.is_empty() {
            return;
        }
        for map in later_files("map").iter().filter(|m| m.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mp_castle.map"))) {
            let install = map.ancestors().find(|a| a.join("Mods").is_dir()).unwrap();
            let level = LaterLevel::open(install, map.strip_prefix(install).unwrap()).unwrap();
            let points = crate::sim::rules::hunt_points_of(&level.graph().unwrap().unwrap());
            let mut drawn = Vec::new();
            for seed in 0..20 {
                let draw = |seed| {
                    let mut teams = roster.clone();
                    let n = crate::mission::place_hunt_with(&mut teams, 15, &level, seed, &Default::default(), &[], crate::mission::Spacing::Scaled, &[], None).unwrap();
                    assert_eq!(n, 15.min(roster.len()));
                    teams.iter().map(|t| t.starts[0].0).collect::<Vec<_>>()
                };
                let starts = draw(seed);
                assert!(starts.iter().all(|at| points.iter().any(|(_, p)| p == at)), "seed {seed}");
                assert_eq!(starts, draw(seed), "the same seed, the same starts");
                assert!(!drawn.contains(&starts), "seed {seed} drew what another did");
                drawn.push(starts);
            }
        }
    }

    #[test]
    fn the_stock_maps_that_can_be_hunted_are_counted() {
        let zones = zones();
        let refused: Vec<_> = later_files("map").iter().filter_map(|m| {
            let mission = zones.iter().find(|z| z.1 == *m).map(|z| z.3.clone()).unwrap_or_default();
            hunt_refusal_of(m, &mission, false).map(|why| (m.file_name().unwrap().to_owned(), why))
        }).collect();
        let maps = later_files("map").len();
        if maps > 0 {
            eprintln!("HUNT {} of {maps} maps; refused {refused:?}", maps - refused.len());
            assert!(refused.len() < maps);
        }
    }

    /// Every stock mission of a later install with an insertion zone: its level and the zone's box in the engine's space
    fn zones() -> Vec<(PathBuf, PathBuf, crate::mission::Zone, PathBuf)> {
        let mut out = Vec::new();
        let (maps, envs) = (later_files("map"), later_files("env"));
        for mission in later_files("mis") {
            let text = String::from_utf8_lossy(&std::fs::read(&mission).unwrap()).into_owned();
            let Some(start) = super::mission_start(&text) else { continue };
            // Its own install's files: the folder that holds Mods
            let install = mission.ancestors().find(|a| a.join("Mods").is_dir()).expect("in an install").to_path_buf();
            let named = |files: &[PathBuf], name: &str| files.iter().find(|f| f.starts_with(&install) && f.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name))).cloned();
            let Some(env) = named(&envs, &start.environment) else { continue };
            let file = env::parse(&String::from_utf8_lossy(&std::fs::read(env).unwrap())).map_file.expect("a map");
            let Some(map) = named(&maps, file.rsplit(['\\', '/']).next().unwrap()) else { continue };
            out.push((install, map, start.zone, mission));
        }
        out
    }

    #[test]
    fn a_man_set_down_in_every_stock_insertion_zone_stands() {
        if later_files("mis").is_empty() {
            return;
        }
        let zones = zones();
        assert!(!zones.is_empty(), "no insertion zone was read");
        let mut without_graph = Vec::new();
        for (install, map, zone, _) in &zones {
            let level = LaterLevel::open(install, map.strip_prefix(install).unwrap()).unwrap_or_else(|e| panic!("{e:#}"));
            let mut w = world(&level);
            match level.planed_graph() {
                Some(sht) => {
                    w.set_listed_floors(&level, &sht);
                    w.set_floor_list(true);
                }
                None => without_graph.push(map.clone()),
            }
            let spot = stand_in(&w, zone);
            assert!(spot.is_some(), "{}: no floor under the zone {:?} {:?}", map.display(), zone.min, zone.max);
        }
        eprintln!("insertion zones {}, maps without a graph {without_graph:?}", zones.len());
        if later_files("mis").len() == 80 {
            assert_eq!(zones.len(), 45 + 18);
        }
    }

    #[test]
    fn the_floors_of_castle_are_the_ones_its_graph_lists() {
        for map in later_files("map").iter().filter(|m| m.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mp_castle.map"))) {
            let install = map.ancestors().find(|a| a.join("Mods").is_dir()).unwrap();
            let level = LaterLevel::open(install, map.strip_prefix(install).unwrap()).unwrap();
            let sht = level.planed_graph().expect("a graph");
            let faces = level.faces();
            let listed = level.listed_floors(&sht);
            assert_eq!(listed.len(), sht.rooms.len());
            let mut floors = 0;
            for (object, listed) in listed {
                let ours: HashSet<(u16, u32)> = faces.iter()
                    .filter(|f| f.place.0 == object && f.floor && (f.any_slope_floor || f.normal[1] >= crate::collision::FLOOR_NORMAL_Y))
                    .map(|f| (f.place.1, f.place.2)).collect();
                let name = &level.drawn().objects[object as usize].name;
                assert_eq!(ours.len(), listed.len(), "room {name}: {:?} only ours, {:?} only listed", ours.difference(&listed).collect::<Vec<_>>(), listed.difference(&ours).collect::<Vec<_>>());
                assert!(ours == listed, "room {name}");
                floors += ours.len();
            }
            assert!(floors > 0);
            assert!(!level.door_places().is_empty(), "Castle's houses have doors");
            assert_eq!(level.source().map, map.strip_prefix(install).unwrap());
            assert_eq!(level.source().game, "Ghost Recon");
        }
    }
}
