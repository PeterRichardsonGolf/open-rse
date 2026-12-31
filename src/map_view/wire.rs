//! The walls of the map window. A level the game ships with a `.sht` beside its `.map` has them
//! there: each room's floor on each planning level holds the room's outline, and the map draws
//! those lines as they are (`baked`). A level without one has them made from its geometry, as the
//! game makes them before it writes a `.sht` (`wire`): each room's upright faces are cut one unit
//! above the room's own floor faces, and each floor belongs to one of the room's levels, so a
//! planning level shows the outlines of its rooms' walls at their feet. Made this way they come
//! close to a shipped file's lines but need not match them line for line. Doors, windows and
//! other objects are not drawn by the original's map, so their lists stay empty.

use std::collections::BTreeMap;

use crate::level::Level;
use crate::map::{Object, Room};
#[cfg(test)]
use crate::map::Map;
use crate::sht::Sht;

type V3 = [f32; 3];
type D3 = [f64; 3];

/// A line of the map, from one world (x, z) point to another
pub type Segment = [[f32; 2]; 2];

/// What the map draws of one planning level
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wire {
    /// The planning level's number, as the room's levels list it (1, 2, a stair's 1.5)
    pub level: f32,
    pub walls: Vec<Segment>,
    /// Not drawn by the original's map: always empty
    pub object_walls: Vec<Segment>,
    /// Not drawn by the original's map: always empty
    pub doors: Vec<Segment>,
    /// Not drawn by the original's map: always empty
    pub windows: Vec<Segment>,
    /// Made from the level's geometry (`wire`), there being no `.sht` the game reads
    pub rebuilt: bool,
}

/// The walls of a level as the map draws them: the lines of the `.sht` beside its `.map` when
/// there is one the game reads (its version), else those made from its geometry
pub fn walls_of_level(level: &dyn Level) -> Vec<Wire> {
    match level.graph() {
        Ok(Some(sht)) => baked(&sht),
        Ok(None) => wire(level),
        // A file that is there but does not read is said, so it is not taken for none
        Err(e) => {
            eprintln!("map: the walls are made from the level's geometry: {e:#}");
            wire(level)
        }
    }
}

/// The walls a `.sht` holds: for each planning level, the outline of each room on it (a room's
/// first floor of that level's number), laid flat, lowest number first
pub fn baked(sht: &Sht) -> Vec<Wire> {
    let mut levels: BTreeMap<i64, Wire> = BTreeMap::new();
    let key = |n: f32| (n * 1000.0).round() as i64;
    for room in &sht.rooms {
        let mut seen = Vec::new();
        for floor in &room.floors {
            if seen.contains(&key(floor.level)) {
                continue;
            }
            seen.push(key(floor.level));
            let w = levels.entry(key(floor.level)).or_insert_with(|| Wire { level: floor.level, ..Wire::default() });
            w.walls.extend(floor.lines.iter().map(|[a, b]| [[a[0], a[2]], [b[0], b[2]]]));
        }
    }
    levels.into_values().collect()
}

/// One floor of one room as the planning map draws it: the planning level's number, its height,
/// the room's outline on it, its windows and doorways, and the floor's faces
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FloorPlan {
    pub level: f32,
    pub height: f32,
    pub walls: Vec<Segment>,
    pub tris: Vec<[V3; 3]>,
    /// The windows the level's `.sht` gives this floor
    pub windows: Vec<Segment>,
    /// The doorways of the room's areas on this level (the `.sht`'s door links), each with whether
    /// its door is locked
    pub doors: Vec<(Segment, bool)>,
    /// The stair and ladder icons the level's `.sht` puts on this floor
    pub icons: Vec<crate::sht::Icon>,
    /// Those of `tris` that no box of a level holds (`floors_beyond_boxes`): a click takes one only where it meets no other
    pub beyond: Vec<[V3; 3]>,
}

/// A room by its name (the number the planning levels list) and its floors, in the file's order
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomPlan {
    pub name: String,
    pub floors: Vec<FloorPlan>,
}

/// Every room's floors for the planning map: the outline of each from the level's `.sht` when
/// the game reads one (else made from the geometry as `wire` does), the faces from the room's
/// geometry, each to the levels `floors_by_level` gives them
pub fn room_plans(level: &dyn Level) -> Vec<RoomPlan> {
    room_plans_with_locks(level, &[])
}

/// Like `room_plans`, also colouring doorways red for doors named in `extra_locked` (from the
/// mission file's `DoorStates` block)
pub fn room_plans_with_locks(level: &dyn Level, extra_locked: &[String]) -> Vec<RoomPlan> {
    let sht = level.graph().ok().flatten();
    let locked = locked_doorway_indices_with(level, extra_locked);
    let key = |n: f32| (n * 1000.0).round() as i64;
    let mut out = Vec::new();
    for room in &level.rooms().rooms {
        let object = level.drawn().objects.iter().find(|o| o.name == room.section_name);
        let mut floors: Vec<FloorPlan> = Vec::new();
        let slot = |floors: &mut Vec<FloorPlan>, n: f32, height: f32| -> usize {
            floors.iter().position(|f| key(f.level) == key(n)).unwrap_or_else(|| {
                floors.push(FloorPlan { level: n, height, ..FloorPlan::default() });
                floors.len() - 1
            })
        };
        let height_of = |n: f32| room.floors.iter().find(|(l, _)| key(*l) == key(n)).map(|(_, h)| *h)
            .or_else(|| level.planning_levels().levels.iter().find(|l| key(l.level_number) == key(n)).map(|l| l.floor_height)).unwrap_or(0.0);
        if let Some(object) = object {
            let wall_faces = walls(object);
            let tagged = floors_tagged(object);
            let all: Vec<Tri> = tagged.iter().map(|f| f.1).collect();
            let walked = sht.as_ref().and_then(|s| s.rooms.iter().find(|r| r.name == room.section_name)).map(walked_faces).unwrap_or_default();
            let beyond = floors_beyond_boxes(room, &tagged, &walked);
            for (k, level_tris) in floors_by_level(room, &all).iter().enumerate() {
                for &n in &room.sherman_levels[k].floors {
                    let i = slot(&mut floors, n, height_of(n));
                    floors[i].tris.extend(level_tris.iter().chain(&beyond[k]).map(|t| t.0));
                    floors[i].beyond.extend(beyond[k].iter().map(|t| t.0));
                    if sht.is_none() {
                        floors[i].walls.extend(cut(&wall_faces, level_tris));
                    }
                }
            }
        }
        if let Some(r) = sht.as_ref().and_then(|s| s.rooms.iter().find(|r| r.name == room.section_name)) {
            // Every floor of a level number gives that level its icons
            for f in &r.floors {
                let i = slot(&mut floors, f.level, f.height);
                floors[i].icons.extend(f.icons.iter().cloned());
            }
            // A room's first floor of a level number is its outline there
            let mut seen = Vec::new();
            for f in &r.floors {
                if seen.contains(&key(f.level)) {
                    continue;
                }
                seen.push(key(f.level));
                let i = slot(&mut floors, f.level, f.height);
                floors[i].height = f.height;
                floors[i].walls = f.lines.iter().map(|[a, b]| [[a[0], a[2]], [b[0], b[2]]]).collect();
                floors[i].windows = f.windows.iter().map(|[a, b]| [[a[0], a[2]], [b[0], b[2]]]).collect();
                // Each doorway link of each of the room's areas on this level, deduplicated and
                // locked when a door of its doorway is
                let sht = sht.as_ref().expect("the room came from it");
                let mut seen_links = Vec::new();
                floors[i].doors = r.areas.iter().filter(|a| a.levels.contains(&f.level))
                    .flat_map(|a| a.links.iter().copied())
                    .filter(|k| {
                        if seen_links.contains(k) {
                            return false;
                        }
                        seen_links.push(*k);
                        true
                    })
                    .map(|k| &sht.links[k])
                    .filter(|l| l.kind == 0)
                    .map(|l| (l.line, link_portal_index(level, &l.name).is_some_and(|idx| locked.contains(&idx))))
                    .collect();
            }
        }
        out.push(RoomPlan { name: room.section_name.clone(), floors });
    }
    out
}

/// A door belongs to a doorway when its start position is this near the doorway's face (squared)
const DOOR_IN_DOORWAY: f32 = 100.0;

/// Split a `.sht` link name into its leading portal index and doorway name (e.g. `"16pd102_01"` -> `(Some(16), "pd102_01")`)
pub fn parse_link_portal(name: &str) -> (Option<usize>, &str) {
    let digits = name.bytes().take_while(|b| b.is_ascii_digit()).count();
    let idx = (digits > 0).then(|| name[..digits].parse::<usize>().ok()).flatten();
    (idx, &name[digits..])
}

/// Match a `.sht` link name to its `.map` portal index by the leading number, checking the portal's name
pub fn link_portal_index(level: &dyn Level, link_name: &str) -> Option<usize> {
    link_portal_index_in(level.portals(), link_name)
}

/// Match a `.sht` link name against a portal slice by its leading number and portal name
pub fn link_portal_index_in(portals: &[crate::map::Portal], link_name: &str) -> Option<usize> {
    let (idx, rest) = parse_link_portal(link_name);
    let idx = idx?;
    let portal = portals.get(idx)?;
    portal.name.eq_ignore_ascii_case(rest).then_some(idx)
}

/// The names of the level's doorways that hold a locked door. A doorway is a portal with a "d" in
/// its name; its doors are those of its two rooms whose start position is within 10 of the
/// portal's face (the nearest point of the face: the point straight across when that lies on it,
/// else the nearest point of its edges); a door is locked when its record's flags have 0x8
pub fn locked_doorways(level: &dyn Level) -> std::collections::HashSet<String> {
    locked_doorways_with(level, &[])
}

/// Like `locked_doorways`, also treating doors whose name appears in `extra_locked` as locked
pub fn locked_doorways_with(level: &dyn Level, extra_locked: &[String]) -> std::collections::HashSet<String> {
    locked_doorway_indices_with(level, extra_locked).into_iter()
        .map(|idx| level.portals()[idx].name.to_ascii_lowercase())
        .collect()
}

/// Indices in `map.portals.portals` of doorways that hold a locked door (or one named in `extra_locked`)
pub fn locked_doorway_indices_with(level: &dyn Level, extra_locked: &[String]) -> std::collections::HashSet<usize> {
    let locked: Vec<(Option<u32>, V3)> = level.door_places().into_iter()
        .filter(|d| d.locked || extra_locked.iter().any(|n| n.eq_ignore_ascii_case(d.name)))
        .map(|d| (d.room, d.at))
        .collect();
    let mut out = std::collections::HashSet::new();
    for (idx, p) in level.portals().iter().enumerate() {
        if !p.name.to_ascii_lowercase().contains('d') {
            continue;
        }
        let face: Vec<V3> = p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
        if locked.iter().any(|&(room, at)| (room == Some(p.room) || room == Some(p.opposite_room)) && stands_in(&face, at)) {
            out.insert(idx);
        }
    }
    out
}

/// Whether a door that starts at `at` stands in the doorway with this face
pub(crate) fn stands_in(face: &[V3], at: V3) -> bool {
    let q = nearest_on_face(face, at);
    (0..3).map(|k| (q[k] - at[k]).powi(2)).sum::<f32>() <= DOOR_IN_DOORWAY
}

/// The nearest point of a flat polygon to `p`: `p` taken straight onto its plane when that lands
/// inside it, else the nearest point of its edges
pub(crate) fn nearest_on_face(face: &[V3], p: V3) -> V3 {
    let sub = |a: V3, b: V3| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    if face.len() < 3 {
        return face.first().copied().unwrap_or(p);
    }
    let n = cross(sub(face[1], face[0]), sub(face[2], face[0]));
    let nn = dot(n, n);
    if nn > 0.0 {
        let t = dot(sub(p, face[0]), n) / nn;
        let q = [p[0] - n[0] * t, p[1] - n[1] * t, p[2] - n[2] * t];
        // Inside when it is on the same side of every edge
        let sides: Vec<f32> = (0..face.len()).map(|i| dot(cross(sub(face[(i + 1) % face.len()], face[i]), sub(q, face[i])), n)).collect();
        if sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0) {
            return q;
        }
    }
    let mut best = (f32::MAX, face[0]);
    for i in 0..face.len() {
        let (a, b) = (face[i], face[(i + 1) % face.len()]);
        let ab = sub(b, a);
        let t = if dot(ab, ab) > 0.0 { (dot(sub(p, a), ab) / dot(ab, ab)).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
        let d = dot(sub(p, q), sub(p, q));
        if d < best.0 {
            best = (d, q);
        }
    }
    best.1
}

/// A face is a wall when the height part of its unit normal is under this (about 53 degrees from
/// upright at most)
pub const UPRIGHT: f32 = 0.7954;
/// A face is a floor when the height part of its unit normal is at least this
pub const FLAT: f32 = 0.7754;
/// A face whose normal has less height than this is no floor, whatever its group says
pub const LEVEL_AT_ALL: f32 = 0.0001;
/// In a room whose groups have no walking-surface flag, a face of a plain group is a floor only
/// when all its corners are within this height of the room's lowest point
pub const NEAR_THE_BOTTOM: f32 = 40.0;
/// The walls are cut this far above the floors
pub const LIFT: f32 = 1.0;
/// Cuts shorter than this are left out
pub const SHORTEST: f32 = 2.0;
/// Collision group flags: groups with these are no walls on the map
pub const NOT_WALLS: u32 = 0x20 | 0x40;
/// Collision group flags: a group with this is no floor
pub const NOT_FLOORS: u32 = 0x2;
/// Collision group flags: every face of a group with this is a floor, however it slopes
pub const ALL_FLOOR: u32 = 0x40;
/// Collision group flags: a walking surface. Where a room has any, only these groups (and those
/// with `ALL_FLOOR`) give floors.
pub const WALKED: u32 = 0x10;
/// Collision groups whose names start so are furniture: neither walls nor floors
pub const FURNITURE: &str = "static";

/// A triangle and its unit normal
pub type Tri = ([V3; 3], V3);

/// One outline per planning level the rooms' levels name, lowest number first, made from the
/// level's geometry
pub fn wire(of: &dyn Level) -> Vec<Wire> {
    let mut levels: BTreeMap<i64, Wire> = BTreeMap::new();
    let key = |n: f32| (n * 1000.0).round() as i64;
    let level = |n: f32| Wire { level: n, rebuilt: true, ..Wire::default() };
    for l in &of.planning_levels().levels {
        levels.entry(key(l.level_number)).or_insert_with(|| level(l.level_number));
    }
    for room in &of.rooms().rooms {
        let Some(object) = of.drawn().objects.iter().find(|o| o.name == room.section_name) else { continue };
        let walls = walls(object);
        for (k, floors) in floors_by_level(room, &floors(object)).iter().enumerate() {
            let cuts = cut(&walls, floors);
            for &n in &room.sherman_levels[k].floors {
                let w = levels.entry(key(n)).or_insert_with(|| level(n));
                w.walls.extend_from_slice(&cuts);
            }
        }
    }
    levels.into_values().collect()
}

/// A face of a room's geometry, with its unit normal and its group's flags
struct Face {
    corners: [V3; 3],
    normal: V3,
    flags: u32,
    /// Its place in the object's `tags`, which the level file's floors name it by
    tag: u16,
}

/// The faces of the room's collision groups, group by group, furniture left out
fn faces(object: &Object) -> Vec<Face> {
    const NOT_DRAWN: u16 = 0xffff;
    let mut out = Vec::new();
    for group in object.collision_groups.iter().filter(|g| !g.name.starts_with(FURNITURE)) {
        for &i in &group.indices {
            let Some(tag) = object.tags.get(i as usize) else { continue };
            let (a, b, c) = tag.coord1;
            let (corners, normal) = if tag.coord2.2 != NOT_DRAWN {
                let normal = object.object_datas.get(tag.coord2.2 as usize).and_then(|d| d.faces.normals.get(tag.face_index_1 as usize)).map(|n| [n.x, n.y, n.z]);
                (corners(&object.vertices, [a, b, c]), normal)
            } else {
                let normal = object.collisions.faces.get(tag.face_index_1 as usize).map(|n| [n.x, n.y, n.z]);
                (corners(&object.collisions.vertices, [a, b, c]), normal)
            };
            let Some(tri) = corners else { continue };
            let Some(n) = normal.and_then(unit).or_else(|| unit(cross(sub(tri[1], tri[0]), sub(tri[2], tri[0])))) else { continue };
            out.push(Face { corners: tri, normal: n, flags: group.flags, tag: i });
        }
    }
    out
}

/// A room's faces that can be walls: upright ones of groups not left out
pub fn walls(object: &Object) -> Vec<Tri> {
    faces(object).into_iter().filter(|f| f.flags & NOT_WALLS == 0 && f.normal[1].abs() < UPRIGHT).map(|f| (f.corners, f.normal)).collect()
}

/// A room's floor faces: flat enough (or of an all-floor group), not of a no-floor group. Where the
/// room has walking-surface groups, only theirs and the all-floor groups'; else the all-floor
/// groups' and those of plain groups lying near the room's lowest point.
pub fn floors(object: &Object) -> Vec<Tri> {
    floors_tagged(object).into_iter().map(|f| f.1).collect()
}

/// `floors`, each with its place in the object's `tags`
fn floors_tagged(object: &Object) -> Vec<(u16, Tri)> {
    let walked = object.collision_groups.iter().any(|g| !g.name.starts_with(FURNITURE) && g.flags & WALKED != 0);
    let vertices = if object.vertices.is_empty() { &object.collisions.vertices } else { &object.vertices };
    let bottom = vertices.iter().map(|v| v.y).fold(f32::MAX, f32::min);
    faces(object).into_iter().filter(|f| {
        let ny = f.normal[1];
        if f.flags & NOT_FLOORS != 0 || !((FLAT..=1.0).contains(&ny) || f.flags & ALL_FLOOR != 0) || ny.abs() < LEVEL_AT_ALL {
            return false;
        }
        if walked {
            f.flags & (WALKED | ALL_FLOOR) != 0
        } else {
            f.flags & ALL_FLOOR != 0 || f.corners.iter().all(|p| p[1] <= bottom + NEAR_THE_BOTTOM)
        }
    }).map(|f| (f.tag, (f.corners, f.normal))).collect()
}

/// The floors of each of the room's levels: all of them for a room of one level, else each to the
/// first level (in the file's order) that holds all three of its corners, in any of its boxes; a
/// floor no level holds is not among them (`floors_beyond_boxes`)
pub fn floors_by_level(room: &Room, floors: &[Tri]) -> Vec<Vec<Tri>> {
    let mut out = vec![Vec::new(); room.sherman_levels.len()];
    if out.len() == 1 {
        out[0] = floors.to_vec();
        return out;
    }
    for f in floors {
        if let Some(k) = holding_level(room, f) {
            out[k].push(*f);
        }
    }
    out
}

/// The first level whose boxes hold all three corners of a floor
fn holding_level(room: &Room, f: &Tri) -> Option<usize> {
    let holds = |k: &usize| f.0.iter().all(|&p| room.sherman_levels[*k].tm_with_aabb.iter().any(|b| b.outside(p) == 0.0));
    (0..room.sherman_levels.len()).find(holds)
}

/// The faces the areas of the level file's room are made of: where the file has men stand
fn walked_faces(room: &crate::sht::Room) -> Vec<u16> {
    room.areas.iter().flat_map(|a| &a.floor_tris).filter_map(|&k| room.floor_tris.get(k as usize)).map(|t| t.face).collect()
}

/// The floors `floors_by_level` leaves out that the level file has men stand on (`walked`), each to the level whose
/// boxes are nearest its corners (their distances summed), the first of equals. The original drops them, so nothing can
/// be planned there: its own bug, fixed by default. The others it leaves out (roofs, tops of things) stay out
pub fn floors_beyond_boxes(room: &Room, floors: &[(u16, Tri)], walked: &[u16]) -> Vec<Vec<Tri>> {
    let mut out = vec![Vec::new(); room.sherman_levels.len()];
    if out.len() < 2 {
        return out;
    }
    let away = |k: usize, f: &Tri| f.0.iter().map(|&p| room.sherman_levels[k].tm_with_aabb.iter().map(|b| b.outside(p)).fold(f32::MAX, f32::min)).sum::<f32>();
    for (_, f) in floors.iter().filter(|(tag, f)| walked.contains(tag) && holding_level(room, f).is_none()) {
        if let Some(k) = (0..out.len()).min_by(|&a, &b| away(a, f).total_cmp(&away(b, f))) {
            out[k].push(*f);
        }
    }
    out
}

/// Where the walls cross the floors raised by `LIFT`, laid flat (x, z), the short ones left out
pub fn cut(walls: &[Tri], floors: &[Tri]) -> Vec<Segment> {
    let bounds = |t: &[V3; 3]| {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in t {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    };
    let walls: Vec<_> = walls.iter().map(|w| (w, bounds(&w.0))).collect();
    let mut out = Vec::new();
    for (corners, normal) in floors {
        let raised = corners.map(|p| [p[0], p[1] + LIFT, p[2]]);
        let (flo, fhi) = bounds(&raised);
        for ((wall, wn), (wlo, whi)) in &walls {
            if (0..3).any(|i| whi[i] < flo[i] || wlo[i] > fhi[i]) {
                continue;
            }
            if let Some([p, q]) = crossing(wall, *wn, &raised, *normal) {
                if dist(p, q) >= SHORTEST as f64 {
                    out.push([[p[0] as f32, p[2] as f32], [q[0] as f32, q[2] as f32]]);
                }
            }
        }
    }
    out
}

/// Where two triangles cross, if they do. A corner lying on the other's plane counts, so a floor
/// whose edge runs along the foot of a wall still meets it.
fn crossing(a: &[V3; 3], na: V3, b: &[V3; 3], nb: V3) -> Option<[D3; 2]> {
    let (a, b) = (a.map(wide), b.map(wide));
    let (na, nb) = (wide(na), wide(nb));
    let line = cross64(na, nb);
    if dot64(line, line) < 1e-12 {
        return None;
    }
    let along = |p: &D3| dot64(line, *p);
    let ends = |pts: Vec<D3>| -> Option<[D3; 2]> {
        let lo = *pts.iter().min_by(|p, q| along(p).total_cmp(&along(q)))?;
        let hi = *pts.iter().max_by(|p, q| along(p).total_cmp(&along(q)))?;
        Some([lo, hi])
    };
    let [a0, a1] = ends(meets(&a, nb, dot64(nb, b[0]))?)?;
    let [b0, b1] = ends(meets(&b, na, dot64(na, a[0]))?)?;
    let (span0, span1) = (along(&a0), along(&a1));
    let (lo, hi) = (span0.max(along(&b0)), span1.min(along(&b1)));
    if hi <= lo || span1 <= span0 {
        return None;
    }
    let at = |t: f64| {
        let f = (t - span0) / (span1 - span0);
        [0, 1, 2].map(|k| a0[k] + (a1[k] - a0[k]) * f)
    };
    Some([at(lo), at(hi)])
}

/// The points where a triangle meets the plane n.p = d: its corners on the plane and where its
/// edges cross it; none for a triangle lying in the plane or off it
fn meets(t: &[D3; 3], n: D3, d: f64) -> Option<Vec<D3>> {
    const ON: f64 = 1e-3;
    let s = t.map(|p| dot64(n, p) - d);
    if s.iter().all(|v| v.abs() <= ON) {
        return None;
    }
    let mut pts: Vec<D3> = (0..3).filter(|&i| s[i].abs() <= ON).map(|i| t[i]).collect();
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        if (s[i] < -ON && s[j] > ON) || (s[i] > ON && s[j] < -ON) {
            let f = s[i] / (s[i] - s[j]);
            pts.push([0, 1, 2].map(|k| t[i][k] + (t[j][k] - t[i][k]) * f));
        }
    }
    (pts.len() >= 2).then_some(pts)
}

fn corners(vertices: &[crate::map::Vertex], i: [u16; 3]) -> Option<[V3; 3]> {
    let v = |k: u16| vertices.get(k as usize).map(|v| [v.x, v.y, v.z]);
    Some([v(i[0])?, v(i[1])?, v(i[2])?])
}

fn wide(v: V3) -> D3 {
    v.map(f64::from)
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: V3) -> Option<V3> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

fn dot64(a: D3, b: D3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross64(a: D3, b: D3) -> D3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dist(a: D3, b: D3) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot64(d, d).sqrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::map::{CollisionGroup, Collisions, FaceNormal, Faces, ObjectData, ShermanLevel, Tag, TextureVertices, TransformationMatrix, TransformationWithAABB, Vec3f, Vertex};
    use std::path::Path;

    fn v(x: f32, y: f32, z: f32) -> Vertex {
        Vertex { x, y, z }
    }

    /// An object of collision faces only (not drawn), each its own group with the flags and name
    /// given: (corners, normal, flags, name)
    fn object(faces: &[([V3; 3], V3, u32, &str)]) -> Object {
        let mut vertices = Vec::new();
        let mut planes = Vec::new();
        let mut tags = Vec::new();
        let mut collision_groups = Vec::new();
        for (k, (c, n, flags, name)) in faces.iter().enumerate() {
            let base = vertices.len() as u16;
            vertices.extend(c.iter().map(|p| v(p[0], p[1], p[2])));
            planes.push(FaceNormal { x: n[0], y: n[1], z: n[2], distance_origin_to_face: 0.0 });
            tags.push(Tag { coord1: (base, base + 1, base + 2), face_index_1: k as u16, coord2: (0, 0xffff, 0xffff), face_index_2: 0xffff });
            collision_groups.push(CollisionGroup { name: name.to_string(), flags: *flags, indices: vec![k as u16] });
        }
        Object {
            id: 0, name: "7".into(), object_id: 0, object_name: "7".into(), vertices: Vec::new(),
            object_datas: vec![ObjectData { material: 0, faces: Faces { normals: Vec::new(), face_indices: Vec::new(), texture_indices: Vec::new() }, texture_vertices: TextureVertices { normals: Vec::new(), uv_coords: Vec::new(), face_colors: Vec::new() } }],
            collisions: Collisions { vertices, faces: planes },
            tags,
            collision_groups,
        }
    }

    const WALL: [V3; 3] = [[5.0, 0.0, 0.0], [5.0, 100.0, 0.0], [5.0, 0.0, 10.0]];
    const ACROSS: V3 = [1.0, 0.0, 0.0];
    const UP: V3 = [0.0, 1.0, 0.0];
    /// A floor at height `y` under x 0..10, z 0..10
    fn floor(y: f32) -> [V3; 3] {
        [[0.0, y, 0.0], [10.0, y, 0.0], [0.0, y, 20.0]]
    }

    #[test]
    fn only_upright_faces_of_kept_groups_are_walls() {
        let one = |flags: u32, name: &str| walls(&object(&[(WALL, ACROSS, flags, name), (floor(50.0), UP, flags, name)])).len();
        assert_eq!(one(0, "NONE"), 1, "the flat face is no wall");
        assert_eq!(one(0x20, "NONE"), 0);
        assert_eq!(one(0x40, "NONE"), 0);
        assert_eq!(one(0x10 | 0x2, "NONE"), 1, "other flags keep the group");
        assert_eq!(one(0, "staticchair_01"), 0);
    }

    #[test]
    fn floors_are_the_rooms_flat_faces_as_its_groups_say() {
        // No walking-surface group: a plain floor counts only near the room's lowest point
        let low = object(&[(floor(0.0), UP, 0, "NONE"), (floor(39.0), UP, 0, "NONE"), (floor(41.0), UP, 0, "NONE"), (floor(300.0), UP, 0x40, "NONE")]);
        let heights: Vec<f32> = floors(&low).iter().map(|f| f.0[0][1]).collect();
        assert_eq!(heights, vec![0.0, 39.0, 300.0], "41 is too high; an all-floor group counts anywhere");
        // With a walking-surface group, only those and the all-floor groups give floors
        let walked = object(&[(floor(0.0), UP, 0, "NONE"), (floor(10.0), UP, 0x10, "NONE"), (floor(20.0), UP, 0x40, "NONE")]);
        let heights: Vec<f32> = floors(&walked).iter().map(|f| f.0[0][1]).collect();
        assert_eq!(heights, vec![10.0, 20.0]);
        // Too steep, of a no-floor group, or furniture: no floor
        let steep = [0.0, 0.7, 0.714];
        let none = object(&[(floor(0.0), steep, 0x10, "NONE"), (floor(0.0), UP, 0x10 | 0x2, "NONE"), (floor(0.0), UP, 0x10, "staticdesk")]);
        assert!(floors(&none).is_empty());
        // A steep face of an all-floor group still counts
        assert_eq!(floors(&object(&[(floor(0.0), steep, 0x40, "NONE")])).len(), 1);
    }

    fn room_level(boxes: &[(V3, V3)], floors: &[f32]) -> ShermanLevel {
        let axis = |x, y, z| Vec3f { x, y, z };
        let tm_with_aabb = boxes.iter().map(|(lo, hi)| TransformationWithAABB {
            tm: TransformationMatrix { x_axis: axis(1.0, 0.0, 0.0), y_axis: axis(0.0, 1.0, 0.0), z_axis: axis(0.0, 0.0, 1.0), position: axis(0.0, 0.0, 0.0) },
            aabb: [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]],
        }).collect();
        ShermanLevel { name: "l".into(), tm_with_aabb, floors: floors.to_vec() }
    }

    fn room(levels: Vec<ShermanLevel>) -> Room {
        let mut r = crate::demo::map().rooms.rooms.remove(0);
        r.sherman_levels = levels;
        r
    }

    #[test]
    fn a_floor_goes_to_the_first_level_that_holds_all_its_corners() {
        let upstairs = room_level(&[([-100.0, 200.0, -100.0], [100.0, 400.0, 100.0])], &[2.0]);
        // The ground floor's two boxes each hold part of the floor at y 0
        let ground = room_level(&[([-100.0, -10.0, -100.0], [5.0, 50.0, 100.0]), ([5.0, -10.0, -100.0], [100.0, 50.0, 100.0])], &[1.0]);
        let also = room_level(&[([-100.0, -10.0, -100.0], [100.0, 50.0, 100.0])], &[1.0]);
        let fl = [(floor(0.0), UP), (floor(300.0), UP), (floor(1000.0), UP)];
        let r = room(vec![upstairs, ground, also]);
        let per = floors_by_level(&r, &fl);
        assert_eq!(per[0].iter().map(|f| f.0[0][1]).collect::<Vec<_>>(), vec![300.0]);
        assert_eq!(per[1].iter().map(|f| f.0[0][1]).collect::<Vec<_>>(), vec![0.0], "its corners in different boxes of one level");
        assert!(per[2].is_empty(), "taken by the level before");
        // The floor at 1000 is in no level: dropped. A room of one level takes every floor.
        let one = room(vec![room_level(&[([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0])], &[1.0])]);
        assert_eq!(floors_by_level(&one, &fl)[0].len(), 3);
    }

    // The level file's floors reach where no box of a level does: those go to the level whose boxes are nearest, and a
    // face the file does not walk (a roof) stays out
    #[test]
    fn a_floor_no_level_holds_goes_to_the_nearest_level_where_the_level_file_walks_it() {
        let low = room_level(&[([-100.0, -10.0, -100.0], [100.0, 50.0, 100.0])], &[1.0]);
        let high = room_level(&[([-100.0, 300.0, -100.0], [100.0, 400.0, 100.0])], &[2.0]);
        // Held by the low level; nearer the low; nearer the high; as near as each; not walked
        let fl = [(3, (floor(0.0), UP)), (4, (floor(100.0), UP)), (5, (floor(280.0), UP)), (6, (floor(175.0), UP)), (7, (floor(500.0), UP))];
        let per = floors_beyond_boxes(&room(vec![low, high]), &fl, &[3, 4, 5, 6]);
        let heights = |k: usize| per[k].iter().map(|f| f.0[0][1]).collect::<Vec<_>>();
        assert_eq!((heights(0), heights(1)), (vec![100.0, 175.0], vec![280.0]));
    }

    // TM02's room 100 has floor the file walks outside every box of its levels
    #[test]
    fn on_tm02_the_planning_map_has_the_floor_no_box_holds() {
        let Some(map) = level("tm02") else { return };
        let rooms = room_plans(&map);
        let floors = &rooms.iter().find(|r| r.name == "100").unwrap().floors;
        assert!(floors.iter().any(|f| !f.beyond.is_empty()));
        assert!(floors.iter().all(|f| f.beyond.iter().all(|t| f.tris.contains(t))));
    }

    #[test]
    fn a_wall_is_cut_one_unit_above_each_floor_under_it() {
        let w = [(WALL, ACROSS)];
        let cuts = cut(&w, &[(floor(0.0), UP)]);
        assert_eq!(cuts.len(), 1, "{cuts:?}");
        let s = cuts[0];
        assert!((s[0][0] - 5.0).abs() < 1e-3 && (s[1][0] - 5.0).abs() < 1e-3, "{s:?}");
        // The wall at y 1 runs z 0..9.9, the floor at x 5 covers z 0..10
        let (a, b) = (s[0][1].min(s[1][1]), s[0][1].max(s[1][1]));
        assert!(a.abs() < 1e-3 && (b - 9.9).abs() < 1e-2, "{s:?}");
        // A floor the wall does not reach gives nothing
        assert!(cut(&w, &[(floor(200.0), UP)]).is_empty());
        // A floor whose edge runs along the wall's foot still meets it
        let edge = [[5.0, 0.0, 0.0], [20.0, 0.0, 0.0], [5.0, 0.0, 10.0]];
        assert_eq!(cut(&w, &[(edge, UP)]).len(), 1);
    }

    #[test]
    fn a_cut_shorter_than_two_units_is_left_out() {
        let small = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 3.0]];
        // The floor reaches 1.5 units along the wall at x 5
        assert!(cut(&[(WALL, ACROSS)], &[(small, UP)]).is_empty());
    }

    fn sht(floors: &[Vec<(f32, f32, Vec<crate::sht::Line>)>]) -> Sht {
        let rooms: Vec<(&str, Vec<Vec<(V3, Vec<u32>)>>)> = (0..floors.len()).map(|_| ("r", vec![vec![]])).collect();
        crate::sht::parse(&crate::sht::tests::file_with_floors(&rooms, &[], 0, floors), 0).unwrap()
    }

    #[test]
    fn a_sht_gives_each_level_the_outlines_of_its_rooms_floors() {
        let line = |x: f32, y: f32| [[x, y, 0.0], [x, y, 10.0]];
        let level = sht(&[
            vec![(1.0, 0.0, vec![line(1.0, 0.0), line(2.0, 0.0)]), (2.0, 300.0, vec![line(3.0, 300.0)]), (1.0, 0.0, vec![line(9.0, 0.0)])],
            vec![(1.0, 5.0, vec![line(4.0, 5.0)])],
        ]);
        let wires = baked(&level);
        assert_eq!(wires.iter().map(|w| w.level).collect::<Vec<_>>(), vec![1.0, 2.0]);
        // Laid flat (x, z); a room's second floor of the same level is not drawn
        assert_eq!(wires[0].walls, vec![[[1.0, 0.0], [1.0, 10.0]], [[2.0, 0.0], [2.0, 10.0]], [[4.0, 0.0], [4.0, 10.0]]]);
        assert_eq!(wires[1].walls, vec![[[3.0, 0.0], [3.0, 10.0]]]);
        assert!(wires.iter().all(|w| !w.rebuilt && w.object_walls.is_empty() && w.doors.is_empty() && w.windows.is_empty()));
    }

    #[test]
    fn a_level_without_a_sht_has_its_walls_made_from_its_geometry() {
        let mut map = crate::demo::map();
        map.source.map = "no such folder/demo.map".into();
        let made = walls_of_level(&map);
        assert_eq!(made, wire(&map));
        assert!(made.iter().all(|w| w.rebuilt));
        // A .sht that is there but cut short or of another version is not read either
        let dir = tempfile::tempdir().unwrap();
        let good = crate::sht::tests::file_with_floors(&[("1", vec![vec![]])], &[], map.portals.portals.len(), &[vec![(1.0, 0.0, vec![[[0.0; 3], [1.0, 0.0, 0.0]]])]]);
        let mut other = good.clone();
        other[0] ^= 1;
        for bytes in [&good[..good.len() - 3], &other[..]] {
            std::fs::write(dir.path().join("demo.sht"), bytes).unwrap();
            map.source.map = dir.path().join("demo.map");
            assert_eq!(walls_of_level(&map), wire(&map));
        }
        // and a whole one is
        std::fs::write(dir.path().join("demo.sht"), &good).unwrap();
        let read = walls_of_level(&map);
        assert_eq!(read.len(), 1);
        assert!(!read[0].rebuilt);
    }

    /// The ground floor of cl01 as the original's full map shows it, from the level's `.sht`: the
    /// near face of the garden wall from the lower pillar to the building, the far face only as a
    /// stub at the building and one inside the top pillar, and past the top pillar one line
    #[test]
    fn cl01s_ground_floor_is_the_lines_its_sht_holds() {
        let Some(map) = level("cl01") else { return };
        let path = Path::new("data/map/cl01/cl01.map");
        let wires = walls_of_level(&map);
        let ground = wires.iter().find(|w| w.level == 1.0).expect("level 1");
        assert!(!ground.rebuilt);
        let sht = crate::sht::read(path, map.portals.portals.len()).unwrap();
        let room: Vec<Segment> = sht.rooms.iter().find(|r| r.name == "1").unwrap().floors[0].lines.iter().map(|[a, b]| [[a[0], a[2]], [b[0], b[2]]]).collect();
        assert_eq!(room.len(), 1809);
        assert!(room.iter().all(|s| ground.walls.contains(s)), "room 1's lines are all on level 1");
        let total: usize = sht.rooms.iter().filter_map(|r| r.floors.iter().find(|f| f.level == 1.0)).map(|f| f.lines.len()).sum();
        assert_eq!(ground.walls.len(), total);
        // Lines along x at depth z, by their x span
        let at = |z: f32| -> Vec<[f32; 2]> {
            let mut v: Vec<[f32; 2]> = room.iter().filter(|s| (s[0][1] - z).abs() < 0.1 && (s[1][1] - z).abs() < 0.1)
                .map(|s| [s[0][0].min(s[1][0]), s[0][0].max(s[1][0])]).collect();
            v.sort_by(|a, b| a[0].total_cmp(&b[0]));
            v
        };
        let near = |v: &[[f32; 2]], want: [f32; 2]| v.iter().any(|s| (s[0] - want[0]).abs() < 0.1 && (s[1] - want[1]).abs() < 0.1);
        let near_face = at(33748.6);
        assert!(near(&near_face, [24283.0, 24467.5]), "{near_face:?}");
        assert!(near(&near_face, [23816.7, 23953.0]), "past the top pillar: {near_face:?}");
        let far_face = at(33778.3);
        for stub in [[24041.4, 24057.3], [24443.4, 24457.7], [24458.5, 24467.7]] {
            assert!(near(&far_face, stub), "{stub:?} in {far_face:?}");
        }
        assert!(far_face.iter().all(|s| s[1] <= 24320.0 || s[0] >= 24440.0), "nothing from the lower pillar to the stub: {far_face:?}");
        // Past the top pillar (x under 24030.9) the band of the garden wall has that one line only
        let past: Vec<_> = room.iter().filter(|s| s.iter().all(|p| p[0] < 24030.0 && (33730.0..33800.0).contains(&p[1]))).collect();
        assert_eq!(past.len(), 1, "{past:?}");
    }

    /// Reads a level of the game's data, or says why the test does nothing: it fails instead when
    /// RR_REQUIRE_SCENES=1
    pub(crate) fn level(name: &str) -> Option<Map> {
        let path = format!("data/map/{name}/{name}.map");
        if !Path::new(&path).exists() {
            println!("SKIPPED: no game data ({path})");
            assert!(std::env::var_os("RR_REQUIRE_SCENES").is_none_or(|v| v != "1"), "RR_REQUIRE_SCENES=1 and {path} is not there");
            return None;
        }
        Some(crate::map::read(Path::new(&path)).unwrap())
    }

    // CL01: its doors flagged locked (bit 0x8 of the record's flags) sit in doorways, which the
    // planning map draws in the locked colour; a door's start position is its record's place (a
    // door sound was measured at (27361, 32767, 32927) in the original)
    #[test]
    fn cl01s_locked_doors_lock_their_doorways() {
        let Some(map) = level("cl01") else { return };
        use crate::map::DynamicObjectKind;
        let records: Vec<(String, u32, [f32; 3])> = map.dynamic_objects.dynamic_objects.iter().filter_map(|d| match &d.kind {
            DynamicObjectKind::RepeatableTouchplate { common, .. } => Some((d.section_name.clone(), common.unknown1, [d.tm.position.x, d.tm.position.y, d.tm.position.z])),
            _ => None,
        }).collect();
        assert!(records.iter().any(|r| (r.2[0] - 27361.0).abs() < 1.0 && (r.2[2] - 32927.0).abs() < 1.0), "no door at the measured place");
        let flagged: Vec<&(String, u32, [f32; 3])> = records.iter().filter(|r| r.1 & 0x8 != 0).collect();
        let locked = locked_doorways(&map);
        println!("CL01 flagged {:?}", flagged.iter().map(|r| &r.0).collect::<Vec<_>>());
        println!("CL01 locked doorways {locked:?}");
        assert_eq!(flagged.len(), 8);
        assert!(!locked.is_empty() && locked.iter().all(|n| n.to_ascii_lowercase().contains('d')));
        let plans = room_plans(&map);
        let red = plans.iter().flat_map(|r| &r.floors).flat_map(|f| &f.doors).filter(|d| d.1).count();
        println!("CL01 locked doorway lines {red}");
        assert!(red > 0);
    }

    #[test]
    fn a_level_holds_only_its_rooms_walls() {
        for name in ["rm05", "cl01"] {
            let Some(map) = level(name) else { return };
            let wires = wire(&map);
            for l in &map.planning_levels.levels {
                let w = wires.iter().find(|w| w.level == l.level_number).unwrap_or_else(|| panic!("{name}: no outline for level {}", l.level_number));
                assert!(!w.walls.is_empty(), "{name}: level {} has no walls", l.level_number);
            }
            for w in &wires {
                // The floor plans of the rooms on this level, a little wider for rounding
                let rooms: Vec<[f32; 4]> = map.rooms.rooms.iter().filter(|r| r.sherman_levels.iter().any(|s| s.floors.contains(&w.level)))
                    .filter_map(|r| map.geometries.objects.iter().find(|o| o.name == r.section_name)).map(plan).collect();
                for s in &w.walls {
                    for p in s {
                        assert!(rooms.iter().any(|b| p[0] >= b[0] - 0.5 && p[0] <= b[2] + 0.5 && p[1] >= b[1] - 0.5 && p[1] <= b[3] + 0.5), "{name}: level {}: {s:?} lies outside its rooms", w.level);
                    }
                }
                assert!(w.object_walls.is_empty() && w.doors.is_empty() && w.windows.is_empty());
            }
        }
    }

    #[test]
    fn every_wall_segment_lies_inside_the_maps_bounds() {
        for name in ["rm05", "cl01"] {
            let Some(map) = level(name) else { return };
            // The floor plan of all the level's geometry
            let b = map.geometries.objects.iter().map(plan).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, e| [b[0].min(e[0]), b[1].min(e[1]), b[2].max(e[2]), b[3].max(e[3])]);
            let wires = wire(&map);
            let n: usize = wires.iter().map(|w| w.walls.len()).sum();
            assert!(n > 100, "{name}: {n} wall lines");
            for s in wires.iter().flat_map(|w| &w.walls) {
                for p in s {
                    assert!(p[0].is_finite() && p[1].is_finite());
                    assert!(p[0] >= b[0] - 0.5 && p[0] <= b[2] + 0.5 && p[1] >= b[1] - 0.5 && p[1] <= b[3] + 0.5, "{name}: {s:?} outside {b:?}");
                }
            }
        }
    }

    /// An object's floor plan: (min x, min z, max x, max z) of its corners
    fn plan(o: &Object) -> [f32; 4] {
        o.vertices.iter().chain(&o.collisions.vertices).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, v| [b[0].min(v.x), b[1].min(v.z), b[2].max(v.x), b[3].max(v.z)])
    }

    /// The ground floor of cl01 as the original's full map shows it: the facade's foot, the plinth
    /// in front of it (10 units out), stands on the ground and is drawn; the walls of the rooms
    /// inside stand on their own floors and are drawn too
    #[test]
    fn cl01s_ground_floor_has_the_facades_foot_and_the_rooms_inside() {
        let Some(map) = level("cl01") else { return };
        let wires = wire(&map);
        let ground = wires.iter().find(|w| w.level == 1.0).unwrap();
        // Lines along z at x, at least so many units of them in all
        let along = |x: f32, long: f32| ground.walls.iter().filter(|s| (s[0][0] - x).abs() < 0.5 && (s[1][0] - x).abs() < 0.5).map(|s| (s[0][1] - s[1][1]).abs()).sum::<f32>() >= long;
        assert!(along(24457.4, 1000.0), "the plinth");
        assert!(along(24467.5, 1000.0), "the facade");
        assert!(along(24499.0, 500.0), "the rooms inside, behind the facade");
    }

    /// Pictures of every level's outline, for checking by eye against the original's map: written
    /// only when RR_MAP_PROOF names a folder
    #[test]
    fn pictures_of_the_outlines() {
        let Some(dir) = std::env::var_os("RR_MAP_PROOF") else { return };
        for name in ["rm05", "cl01"] {
            let Some(map) = level(name) else { return };
            let wires = walls_of_level(&map);
            let pts: Vec<[f32; 2]> = wires.iter().flat_map(|w| &w.walls).flat_map(|s| s.iter().copied()).collect();
            let (x0, z0) = (pts.iter().map(|p| p[0]).fold(f32::MAX, f32::min), pts.iter().map(|p| p[1]).fold(f32::MAX, f32::min));
            let (x1, z1) = (pts.iter().map(|p| p[0]).fold(f32::MIN, f32::max), pts.iter().map(|p| p[1]).fold(f32::MIN, f32::max));
            let size = 1400.0;
            let k = (size - 20.0) / (x1 - x0).max(z1 - z0);
            for w in &wires {
                let mut img = Picture::new(size as usize, size as usize, [0, 20, 30]);
                for s in &w.walls {
                    let at = |p: [f32; 2]| [10.0 + (p[0] - x0) * k, 10.0 + (z1 - p[1]) * k];
                    img.line(at(s[0]), at(s[1]), [110, 110, 110]);
                }
                img.save(&Path::new(&dir).join(format!("wire-{name}-level{}.png", w.level)));
            }
        }
        // The ground floor of cl01 as the full-screen map shows it at the place and facing of a
        // picture of the original's full map (found by matching its lines), to set side by side:
        // the walls the map draws (the level's .sht), and those made from the geometry
        let Some(map) = level("cl01") else { return };
        let view = super::super::MapView { centre: [24418.6, 33839.7], zoom: super::super::DEFAULT_ZOOM, turn: 264.14f32.to_radians(), levels: vec![1.0], team: 0, selected: false, pixel: 1.0 };
        let rect = [0.0, 0.0, 1920.0, 1080.0];
        for (name, wires) in [("sht", walls_of_level(&map)), ("cut", wire(&map))] {
            let mut img = Picture::new(1920, 1080, [0, 20, 30]);
            for w in wires.iter().filter(|w| w.level == 1.0) {
                for s in &w.walls {
                    img.line(view.project(rect, s[0]), view.project(rect, s[1]), [110, 110, 110]);
                }
            }
            img.save(&Path::new(&dir).join(format!("wire-cl01-{name}-at-the-picture.png")));
        }
    }

    /// A plain picture to draw lines on, for the proofs
    pub(crate) struct Picture {
        w: usize,
        h: usize,
        rgb: Vec<u8>,
    }

    impl Picture {
        pub(crate) fn new(w: usize, h: usize, fill: [u8; 3]) -> Picture {
            Picture { w, h, rgb: fill.iter().copied().cycle().take(w * h * 3).collect() }
        }

        pub(crate) fn dot(&mut self, x: f32, y: f32, c: [u8; 3]) {
            let (x, y) = (x.floor(), y.floor());
            if x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h {
                let i = (y as usize * self.w + x as usize) * 3;
                self.rgb[i..i + 3].copy_from_slice(&c);
            }
        }

        pub(crate) fn line(&mut self, a: [f32; 2], b: [f32; 2], c: [u8; 3]) {
            let n = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0) as usize;
            for i in 0..=n {
                let t = i as f32 / n as f32;
                self.dot(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, c);
            }
        }

        pub(crate) fn save(&self, path: &Path) {
            crate::png::write_png(path, self.w as u32, self.h as u32, &self.rgb).unwrap();
        }
    }

    #[test]
    fn mission_door_states_colour_locked_and_jammed_doorways_red() {
        let Ok(map) = crate::map::read(Path::new("data/map/rm06/rm06.map")) else { return };
        let Some(mis) = crate::util::find_named(Path::new("data/mission"), "RM06.mis") else { return };
        let base = locked_doorways(&map);
        let extra: Vec<String> = crate::mission::layout(&mis).door_states.into_iter()
            .filter(|(_, k)| matches!(k, crate::mission::DoorStateKind::Locked | crate::mission::DoorStateKind::Jammed))
            .map(|(n, _)| n)
            .collect();
        let with_mis = locked_doorways_with(&map, &extra);
        assert!(with_mis.len() > base.len(), "RM06 DoorStates should add locked doorways: base={base:?}, with={with_mis:?}");
    }

    #[test]
    fn sht_link_matches_portal_by_leading_index_and_name() {
        use crate::map::Portal;
        assert_eq!(parse_link_portal("16pd102_01"), (Some(16), "pd102_01"));
        assert_eq!(parse_link_portal("0pd102_101"), (Some(0), "pd102_101"));
        assert_eq!(parse_link_portal("pd102_01"), (None, "pd102_01"));
        // Two portals sharing the same name "pd110_105" at indices 0 and 1
        let portals = vec![
            Portal { id: 0, name: "pd110_105".into(), coordinates: vec![], room: 110, opposite_room: 105 },
            Portal { id: 1, name: "pd110_105".into(), coordinates: vec![], room: 110, opposite_room: 105 },
        ];
        assert_eq!(link_portal_index_in(&portals, "0pd110_105"), Some(0));
        assert_eq!(link_portal_index_in(&portals, "1PD110_105"), Some(1));
        assert_eq!(link_portal_index_in(&portals, "1other"), None);
        assert_eq!(link_portal_index_in(&portals, "2pd110_105"), None);
        assert_eq!(link_portal_index_in(&portals, "pd110_105"), None);
    }

    #[test]
    fn recheck_eleven_maps_sht_link_indices_with_real_reader() {
        let base = Path::new("data/map");
        if !base.is_dir() {
            return;
        }
        let eleven = ["BT07", "CL08", "CL13", "Cl02", "cl11", "ep04", "k01", "mp07", "rm04", "rm15", "tm01"];
        let mut tested = 0usize;
        let mut mismatches = Vec::new();
        for name in eleven {
            let Some(dir) = crate::util::find_named(base, name) else { continue };
            let Some(map_path) = crate::util::find_named(&dir, &format!("{name}.map")) else { continue };
            let Ok(map) = crate::map::read(&map_path) else { continue };
            let Ok(sht) = crate::sht::read(&map_path, map.portals.portals.len()) else { continue };
            tested += 1;
            let mut bad = Vec::new();
            for l in sht.links.iter().filter(|l| l.kind == 0) {
                if link_portal_index(&map, &l.name).is_none() {
                    let (idx, rest) = parse_link_portal(&l.name);
                    let got = idx.and_then(|i| map.portals.portals.get(i)).map(|p| p.name.as_str());
                    bad.push(format!("{} (idx={idx:?} rest={rest:?} portal={got:?})", l.name));
                }
            }
            if !bad.is_empty() {
                mismatches.push(format!("{name}: {}/{} mismatched: {:?}", bad.len(), sht.links.iter().filter(|l| l.kind == 0).count(), &bad[..bad.len().min(5)]));
            }
        }
        println!("11-map sht link check: tested={tested}, mismatches={}", mismatches.len());
        for m in &mismatches {
            println!("  {m}");
        }
        assert!(tested > 0, "expected at least one of the 11 maps in data/map");
    }
}
