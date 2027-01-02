//! The walking graph (`.sht`) beside a level of the later Red Storm engine (Ghost Recon, The Sum of All Fears), given as Rogue
//! Spear's own `sht::Sht` in the engine's units and axes: rooms, areas, floor triangles, nodes, floors and links.
//!
//! Little-endian; a string is a u32 length then that many bytes. Two f32, then three sections, each a u32 size that counts
//! from the end of the name that follows it: the rooms, the links, and the links of each area. The rooms are the level's own
//! (`Level4::rooms`) in an order of their own, and are matched by the name their areas carry.
//!
//! What a `sht::Sht` cannot hold is in `RoomRest`, raw, and never put under one of Rogue Spear's names.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

use super::map4::{Cursor, Level4, METRE, place};
use crate::sht::{Area, Floor, FloorTri, Grid, Link, Node, Room, Sht, Wall};

/// The versions the file starts with: Ghost Recon and The Sum of All Fears, and Island Thunder
const VERSIONS: [f32; 2] = [2.907, 2.908];

/// A level's walking graph
#[derive(Clone, Debug)]
pub struct Graph29 {
    pub version: f32,
    /// The rooms in this file's order. A floor triangle's `face` counts within its mesh, which `RoomRest::floors` names; its
    /// plane is set. The walls have no flags and no `normal`, the areas no cover points, and their grids list neither.
    pub sht: Sht,
    /// The rest of each room, in the order of `Sht::rooms`
    pub rooms: Vec<RoomRest>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomRest {
    /// One for each of the room's floor triangles
    pub floors: Vec<FaceName>,
    /// A second list of faces of the same kind, kept raw: nothing reads it
    pub unknown_faces: Vec<FaceName>,
    /// One for each of the room's wall strips
    pub walls: Vec<WallRest>,
    /// The cover points of each of the room's areas
    pub cover: Vec<Vec<CoverRest>>,
}

/// A face of the level's object of the room's name, as `Level4::face` takes it
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceName {
    pub mesh: u16,
    pub face: u16,
    pub flags: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WallRest {
    /// The file's own word, kept raw: it is not the word `Wall::flags` holds
    pub flags: u16,
    /// The record's last two numbers
    pub unknown: [f32; 2],
}

/// A cover point: its place in the engine's level space, and the rest of its record as it stands
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverRest {
    pub at: [f32; 3],
    pub unknown: [f32; 4],
    pub unknown_bytes: [u8; 7],
}

/// Reads the walking graph of `level`
pub fn parse(bytes: &[u8], level: &Level4) -> Result<Graph29> {
    let mut c = Cursor { b: bytes, at: 0 };
    let version = c.f32()?;
    ensure!(VERSIONS.contains(&version), "version {version}, not one of {VERSIONS:?}");
    c.skip(W32)?;
    let end = section(&mut c, "RoomData")?;
    let mut sht = Sht::default();
    let mut rests = Vec::new();
    while c.at < end {
        let size = c.u32()? as usize;
        let room_end = c.end_of(size)?;
        let (room, rest) = room(&mut c, level).with_context(|| format!("room {} of the file", rests.len()))?;
        c.ends_at(room_end, &room.name)?;
        ensure!(sht.rooms.iter().all(|r| r.name != room.name), "two rooms {}", room.name);
        sht.rooms.push(room);
        rests.push(rest);
    }
    c.ends_at(end, "the rooms")?;

    let end = section(&mut c, "TransitionLineData")?;
    let areas: Areas = sht.rooms.iter().enumerate()
        .flat_map(|(r, room)| room.areas.iter().enumerate().map(move |(a, area)| ((room.name.clone(), area.name.clone()), ((r, a), area.nodes.len()))))
        .collect();
    let mut ids = HashMap::new();
    sht.links = c.items(LINK, |c| {
        let size = c.u32()? as usize;
        let link_end = c.end_of(size)?;
        let (id, link) = link(c, &areas)?;
        c.ends_at(link_end, &link.name)?;
        ids.insert(id, ids.len());
        Ok(link)
    }).context("the links")?;
    ensure!(ids.len() == sht.links.len(), "two links of one id");
    c.ends_at(end, "the links")?;

    let end = section(&mut c, "RoomTransitionLineData")?;
    for room in &mut sht.rooms {
        let size = c.u32()? as usize;
        let room_end = c.end_of(size)?;
        for area in &mut room.areas {
            area.links = c.items(W32, |c| {
                let id = c.u32()?;
                ids.get(&id).copied().with_context(|| format!("no link {id}"))
            }).with_context(|| format!("the links of area {} of room {}", area.name, room.name))?;
        }
        c.ends_at(room_end, "a room's links")?;
    }
    c.ends_at(end, "the areas' links")?;
    c.ends_at(bytes.len(), "the file")?;
    Ok(Graph29 { version, sht, rooms: rests })
}

/// Width of a u32 or f32, and of a u16, in bytes
const W32: usize = 4;
const W16: usize = 2;
/// A floor face: its number, two heights, flags, three edges, a side of each and its mesh
const FLOOR: usize = 55;
/// A face whose normal points up by no more than this is no floor to stand on, though a few such are in the lists
const LEAST_UP: f32 = 0.0001;
/// A wall strip: its flags and 24 f32
const WALL: usize = 98;
/// A record of a room that nothing here uses: three f32 and three words
const UNKNOWN_RECORD: usize = 24;
/// Less than any area takes: two names' lengths and two boxes
const AREA: usize = 2 * W32 + 2 * 6 * W32;
/// The lists of an area's grid cell
const CELL_LISTS: usize = 6;
/// A cover point: its place, two pairs of f32, and seven bytes
const COVER: usize = 35;
/// Less than any link takes: its size, its kind, its name's length and its id
const LINK: usize = 4 * W32;

/// The start of the section `name`; gives where it ends
fn section(c: &mut Cursor, name: &str) -> Result<usize> {
    let size = c.u32()? as usize;
    let found = c.string()?;
    ensure!(found == name, "a section {found} where {name} belongs");
    c.end_of(size)
}

/// Reads past a u32 count and so many items of `each` bytes
fn skip_list(c: &mut Cursor, each: usize) -> Result<()> {
    let n = c.count(each)?;
    c.skip(n * each)
}

/// Reads past a list of a room grid's cell: a u16 count, then so many items of `each` bytes
fn skip_short_list(c: &mut Cursor, each: usize) -> Result<()> {
    let n = c.u16()? as usize;
    c.skip(n * each)
}

/// A place across the floor
fn across(p: [f32; 2]) -> [f32; 2] {
    p.map(|v| v * METRE)
}

/// A box: its lowest corner, then its highest
fn bounds(c: &mut Cursor) -> Result<[f32; 6]> {
    let ([a, b, d], [e, f, g]) = (place(c.v3()?), place(c.v3()?));
    Ok([a, b, d, e, f, g])
}

/// A floor face, its plane not set yet
fn floor(c: &mut Cursor) -> Result<(FloorTri, FaceName)> {
    let face = c.u16()?;
    let (top, bottom, flags) = (c.f32()? * METRE, c.f32()? * METRE, c.u32()?);
    // The line a x + b y + c = 0 in metres is a x + b y + 100 c = 0 in the engine's units
    let mut edge = || c.v3().map(|[a, b, d]| [a, b, d * METRE]);
    let edges = [edge()?, edge()?, edge()?];
    let sides = [c.u8()? != 0, c.u8()? != 0, c.u8()? != 0];
    let mesh = c.u16()?;
    Ok((FloorTri { face, top, bottom, edges, sides, plane: None }, FaceName { mesh, face, flags }))
}

fn wall(c: &mut Cursor) -> Result<(Wall, WallRest)> {
    let flags = c.u16()?;
    let b = bounds(c)?;
    let (from, to) = (across(c.floats()?), across(c.floats()?));
    c.skip((2 + 3 + 4 + 3) * W32)?; // the step along the line, three f32, the plane, and three more
    Ok((Wall { flags: 0, bottom: b[1], top: b[4], from, to, normal: [0.0; 2] }, WallRest { flags, unknown: c.floats()? }))
}

fn room(c: &mut Cursor, level: &Level4) -> Result<(Room, RoomRest)> {
    let (mut floor_tris, floors): (Vec<_>, Vec<_>) = c.items(FLOOR, floor).context("the floor faces")?.into_iter().unzip();
    let unknown_faces = c.items(FLOOR, |c| Ok(floor(c)?.1)).context("the second faces")?;
    let (walls, wall_rests) = c.items(WALL, wall).context("the walls")?.into_iter().unzip();
    skip_list(c, UNKNOWN_RECORD)?;
    let read = c.items(AREA, |c| area(c, floor_tris.len())).context("the areas")?;
    let name = read.first().map(|a| a.room.clone()).context("a room with no area has no name")?;
    ensure!(read.iter().all(|a| a.room == name), "the areas of room {name} name another room");
    ensure!(level.rooms.iter().any(|r| r.name == name), "the level has no room {name}");
    let (areas, cover) = read.into_iter().map(|a| (a.area, a.cover)).unzip();
    let floors_of_room = c.items(2 * W32 + 1, |c| {
        let floor = Floor { level: c.f32()?, height: c.f32()? * METRE, ..Default::default() };
        c.skip(1)?;
        Ok(floor)
    })?;
    // The room's own grid: cells along x, y and z, its box, then each cell's faces with their meshes, a list, a list of
    // pairs and two f32
    let cells = [c.u32()?, c.u32()?, c.u32()?];
    let room_bounds = bounds(c)?;
    let n = cells.iter().try_fold(1usize, |n, &k| n.checked_mul(k as usize)).context("a room grid too big")?;
    for _ in 0..n {
        skip_short_list(c, 2 * W16)?;
        skip_short_list(c, W16)?;
        skip_short_list(c, 2 * W16)?;
        c.skip(2 * W32)?;
    }
    c.skip(1)?;
    if let Some(object) = level.map.objects.iter().position(|o| o.name == name) {
        for (tri, at) in floor_tris.iter_mut().zip(&floors) {
            // The plane a x + b y + c z + d = 0 in metres, as the engine's height over its floor
            tri.plane = level.face(object, at.mesh as usize, at.face as usize).map(|f| f.plane)
                .filter(|p| p[2] > LEAST_UP).map(|[a, b, up, d]| [-a / up, -b / up, -d / up * METRE]);
        }
    }
    let mut room = Room { name, floor_tris, walls, areas, floors: floors_of_room, bounds: room_bounds, cells: [cells[0], cells[2], cells[1]].map(|n| n as usize) };
    room.list_floors();
    Ok((room, RoomRest { floors, unknown_faces, walls: wall_rests, cover }))
}

struct ReadArea {
    area: Area,
    room: String,
    cover: Vec<CoverRest>,
}

/// An area of a room of `floors` floor faces
fn area(c: &mut Cursor, floors: usize) -> Result<ReadArea> {
    let (name, room) = (c.string()?, c.string()?);
    let area_bounds = bounds(c)?;
    c.skip(6 * W32)?; // a second box
    let levels = c.items(W32, Cursor::f32)?;
    let floor_tris = c.items(W16, Cursor::u16)?;
    ensure!(floor_tris.iter().all(|&t| (t as usize) < floors), "area {name} has a floor face its room does not have");
    skip_list(c, W16)?;
    skip_list(c, W16)?;
    // The grid: its corners across the floor, a cell's size, the cells along x and y, whether it is built, then each
    // cell's lists and four f32
    let (min, max) = (across(c.floats()?), across(c.floats()?));
    c.skip(2 * W32)?;
    let cells = [c.u32()? as usize, c.u32()? as usize];
    c.skip(1)?;
    for _ in 0..cells[0].checked_mul(cells[1]).context("an area grid too big")? {
        for _ in 0..CELL_LISTS {
            skip_list(c, W16)?;
        }
        c.skip(4 * W32)?;
    }
    let nodes = c.items(4 * W32, |c| {
        let pos = place(c.v3()?);
        // A step costs its length
        Ok(Node { pos, edges: c.items(2 * W32, |c| Ok((c.u32()?, c.f32()? * METRE)))? })
    })?;
    ensure!(nodes.iter().flat_map(|n| &n.edges).all(|&(to, _)| (to as usize) < nodes.len()), "area {name} has an edge to no node");
    let cover = c.items(COVER, |c| Ok(CoverRest { at: place(c.v3()?), unknown: c.floats()?, unknown_bytes: c.take(4 + 3)?.try_into()? }))?;
    let n = c.count(4 * W32)?;
    for _ in 0..n {
        skip_list(c, W32)?;
        c.skip(3 * W32)?;
    }
    let grid = Grid { min, max, cells, ..Default::default() };
    let area = Area { name, bounds: area_bounds, levels, nodes, floor_tris, grid, ..Default::default() };
    Ok(ReadArea { area, room, cover })
}

/// Each area by its room's name and its own: where it is in `Sht::rooms`, and how many nodes it has
type Areas = HashMap<(String, String), ((usize, usize), usize)>;

/// A link with its id
fn link(c: &mut Cursor, areas: &Areas) -> Result<(u32, Link)> {
    let (kind, name, id) = (c.u32()?, c.string()?, c.u32()?);
    let height = c.f32()? * METRE;
    c.skip(1)?;
    let line = [across(c.floats()?), across(c.floats()?)];
    let mut end = || {
        let (area, room) = (c.string()?, c.string()?);
        match areas.get(&(room, area)) {
            Some(&at) => Ok(at),
            None => bail!("link {name} ends in an area the file does not have"),
        }
    };
    let [(a, nodes_a), (b, nodes_b)] = [end()?, end()?];
    c.skip(3 * W32)?; // the line's own a, b and c
    let normal = c.floats()?;
    let points = [place(c.v3()?), place(c.v3()?)];
    let nodes = [c.u32()?, c.u32()?];
    let there = |n: u32, of: usize| n == u32::MAX || (n as usize) < of;
    ensure!(there(nodes[0], nodes_a) && there(nodes[1], nodes_b), "link {name} ends at a node its area does not have");
    Ok((id, Link { kind, name, ends: [a, b], nodes, line, height, normal, points }))
}

pub fn read(path: &Path, level: &Level4) -> Result<Graph29> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&bytes, level).with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::super::map4::tests::later_files;
    use super::super::map4::{Collision4, CollisionMesh4, Map4, Object4, Part4, Room4, Surface4, read_level};
    use super::*;

    fn u32s(b: &mut Vec<u8>, v: &[u32]) {
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    fn u16s(b: &mut Vec<u8>, v: &[u16]) {
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    fn f32s(b: &mut Vec<u8>, v: &[f32]) {
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    fn string(b: &mut Vec<u8>, s: &str) {
        u32s(b, &[s.len() as u32 + 1]);
        b.extend(s.as_bytes());
        b.push(0);
    }
    fn sized(b: &mut Vec<u8>, body: &[u8]) {
        u32s(b, &[body.len() as u32]);
        b.extend(body);
    }

    /// A level of the rooms 20 and 1. Room 20's object has a drawn triangle that climbs half a metre for each metre of y, and
    /// a collision-only one level at 3 metres; both cover the same ground.
    fn level() -> Level4 {
        let part = Part4 {
            texture: None,
            detail_texture: None,
            darkmap: None,
            faces: vec![[0, 1, 2]],
            texture_faces: vec![],
            uvs: vec![],
            darkmap_uvs: vec![],
            colours: vec![],
            planes: vec![[0., -0.5, 1., 0.]],
        };
        let object = Object4 { name: "20".into(), vertices: vec![[0., 0., 0.], [4., 0., 0.], [0., 4., 2.]], parts: vec![part] };
        let surface = Surface4 { name: "NONE".into(), flags: 0, kind: None };
        let collision = Collision4 {
            vertices: vec![[0., 0., 3.], [4., 0., 3.], [0., 4., 3.]],
            planes: vec![[0., 0., 1., -3.]],
            parts: vec![surface.clone()],
            meshes: vec![CollisionMesh4 { surface, faces: vec![[0, 1, 2, 0]] }],
            ..Default::default()
        };
        let room = |name: &str| Room4 { name: name.into(), floors: vec![], heights: vec![], unknown: (0, [0; 3]) };
        Level4 {
            map: Map4 { textures: vec![], objects: vec![object], instances: vec![] },
            collision: vec![collision],
            entries: vec![],
            portals: vec![],
            rooms: vec![room("1"), room("20")],
            transitions: vec![],
            planning_levels: vec![],
        }
    }

    /// A floor face over the triangle (0, 0), (4, 0), (0, 4) across the floor
    fn floor(b: &mut Vec<u8>, mesh: u16, top: f32, bottom: f32) {
        u16s(b, &[0]);
        f32s(b, &[top, bottom]);
        u32s(b, &[0x11]);
        f32s(b, &[1., 0., 0., 0., 1., 0., 1., 1., -4.]);
        b.extend([1, 1, 0]);
        u16s(b, &[mesh]);
    }

    /// An area of a 1 by 2 grid, with `floors` as its floor faces and the nodes and edges given
    fn area(b: &mut Vec<u8>, name: &str, room: &str, floors: &[u16], nodes: &[([f32; 3], &[(u32, f32)])]) {
        string(b, name);
        string(b, room);
        f32s(b, &[0., 1., 2., 4., 5., 6.]);
        f32s(b, &[9.; 6]);
        u32s(b, &[1]);
        f32s(b, &[1.5]);
        for list in [floors, &[7, 8], &[]] {
            u32s(b, &[list.len() as u32]);
            u16s(b, list);
        }
        f32s(b, &[0., 1., 4., 5., 4., 2.]);
        u32s(b, &[1, 2]);
        b.push(1);
        for _ in 0..2 {
            for list in 0..6 {
                u32s(b, &[1]);
                u16s(b, &[list]);
            }
            f32s(b, &[0.; 4]);
        }
        u32s(b, &[nodes.len() as u32]);
        for (at, edges) in nodes {
            f32s(b, at);
            u32s(b, &[edges.len() as u32]);
            for (to, cost) in *edges {
                u32s(b, &[*to]);
                f32s(b, &[*cost]);
            }
        }
        u32s(b, &[1]); // a cover point
        f32s(b, &[1., 2., 3., 0., 1., 1., 0.]);
        b.extend([1, 2, 3, 4, 5, 6, 7]);
        u32s(b, &[1, 2, 5, 6, 0, 0, 0]);
    }

    fn room(name: &str, floors: &[(u16, f32, f32)], area_floors: &[u16], nodes: &[([f32; 3], &[(u32, f32)])]) -> Vec<u8> {
        let mut b = Vec::new();
        u32s(&mut b, &[floors.len() as u32]);
        for &(mesh, top, bottom) in floors {
            floor(&mut b, mesh, top, bottom);
        }
        u32s(&mut b, &[1]);
        floor(&mut b, 1, 3., 3.);
        u32s(&mut b, &[1]); // a wall strip
        u16s(&mut b, &[0x5001]);
        f32s(&mut b, &[0., 0., 1., 4., 0., 2.5]);
        f32s(&mut b, &[0., 1., 4., 2., 1., 0.]);
        f32s(&mut b, &[0.; 10]);
        f32s(&mut b, &[0., -1.]);
        u32s(&mut b, &[1]);
        b.extend([0; 24]);
        u32s(&mut b, &[1]);
        area(&mut b, &format!("shermanlevel{name}"), name, area_floors, nodes);
        u32s(&mut b, &[1]);
        f32s(&mut b, &[1., 11.5]);
        b.push(0);
        u32s(&mut b, &[1, 2, 1]);
        f32s(&mut b, &[-1., -2., -3., 40., 50., 60.]);
        for _ in 0..2 {
            u16s(&mut b, &[1, 0, 0]);
            u16s(&mut b, &[1, 9]);
            u16s(&mut b, &[1, 3, 4]);
            f32s(&mut b, &[0., 0.]);
        }
        b.push(1);
        b
    }

    struct Made {
        area_floors: Vec<u16>,
        edge: u32,
        first_room: &'static str,
        link_room: &'static str,
        link_id: u32,
        link_node: u32,
        room_over: bool,
    }
    const GOOD: Made = Made { area_floors: Vec::new(), edge: 0, first_room: "20", link_room: "1", link_id: 7, link_node: 1, room_over: false };

    fn graph(made: &Made) -> Vec<u8> {
        let floors: &[u16] = if made.area_floors.is_empty() { &[0, 1] } else { &made.area_floors };
        let mut b = Vec::new();
        f32s(&mut b, &[2.907, 1.0]);
        let mut rooms = Vec::new();
        let mut first = room(made.first_room, &[(0, 2., 0.), (1, 3., 3.)], floors, &[([1., 2., 1.], &[(1, 1.5)]), ([1., 0.5, 0.25], &[(made.edge, 1.5)])]);
        if made.room_over {
            first.push(0);
        }
        sized(&mut rooms, &first);
        sized(&mut rooms, &room("1", &[], &[], &[]));
        let section = |b: &mut Vec<u8>, name: &str, body: &[u8]| {
            u32s(b, &[body.len() as u32]);
            string(b, name);
            b.extend(body);
        };
        section(&mut b, "RoomData", &rooms);
        let mut link = Vec::new();
        u32s(&mut link, &[2]);
        string(&mut link, "shermantransition01");
        u32s(&mut link, &[7]);
        f32s(&mut link, &[1.25]);
        link.push(0);
        f32s(&mut link, &[0., 1., 2., 1.]);
        for s in [&format!("shermanlevel{}", made.first_room)[..], made.first_room, "shermanlevel1", made.link_room] {
            string(&mut link, s);
        }
        f32s(&mut link, &[0., 1., -1.]);
        f32s(&mut link, &[0., 1.]);
        f32s(&mut link, &[1., 1.5, 0.75, 1., 0.5, 0.25]);
        u32s(&mut link, &[made.link_node, u32::MAX]);
        let mut links = Vec::new();
        u32s(&mut links, &[1]);
        sized(&mut links, &link);
        section(&mut b, "TransitionLineData", &links);
        let mut ids = Vec::new();
        for _ in 0..2 {
            u32s(&mut ids, &[8, 1, made.link_id]);
        }
        section(&mut b, "RoomTransitionLineData", &ids);
        b
    }

    fn good() -> Graph29 {
        parse(&graph(&GOOD), &level()).unwrap()
    }

    #[test]
    fn the_rooms_keep_the_files_order_and_take_their_names_from_their_areas() {
        let g = good();
        assert_eq!(g.version, 2.907);
        assert_eq!(g.sht.rooms.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["20", "1"]);
        assert_eq!(g.rooms.len(), 2);
        let room = &g.sht.rooms[0];
        assert_eq!(room.bounds, [-100., -300., -200., 4000., 6000., 5000.], "y is up");
        assert_eq!(room.cells, [1, 1, 2], "along x, y and z, y up");
        assert_eq!(room.floors, [Floor { level: 1.0, height: 1150.0, ..Default::default() }]);
    }

    #[test]
    fn an_area_gives_its_box_levels_floors_and_nodes_in_engine_units() {
        let g = good();
        let area = &g.sht.rooms[0].areas[0];
        assert_eq!((area.name.as_str(), &area.levels[..], &area.floor_tris[..]), ("shermanlevel20", &[1.5][..], &[0, 1][..]));
        assert_eq!(area.bounds, [0., 200., 100., 400., 600., 500.]);
        let nodes = [Node { pos: [100., 100., 200.], edges: vec![(1, 150.)] }, Node { pos: [100., 25., 50.], edges: vec![(0, 150.)] }];
        assert_eq!(area.nodes, nodes);
        assert_eq!((area.grid.min, area.grid.max, area.grid.cells), ([0., 100.], [400., 500.], [1, 2]));
    }

    #[test]
    fn a_floor_triangle_has_its_height_and_edges_from_the_file_and_its_plane_from_the_level() {
        let g = good();
        let [slope, flat] = &g.sht.rooms[0].floor_tris[..] else { panic!("two floors") };
        assert_eq!((slope.top, slope.bottom, flat.top), (200., 0., 300.));
        assert!(slope.holds(100., 100.) && !slope.holds(300., 300.) && !slope.holds(-1., 100.));
        assert_eq!(slope.height_at(100., 100.), Some(50.));
        assert_eq!(flat.plane, Some([0., 0., 300.]), "a collision-only face");
        assert_eq!(g.sht.area_of([100., 60., 100.]), Some((0, 0)));
        assert_eq!(g.sht.floor_of([100., 60., 100.]).unwrap().1, 50.);
        assert_eq!(g.sht.floor_of([100., 310., 100.]).unwrap().1, 300.);
        assert_eq!(g.sht.area_of([300., 60., 300.]), None);
    }

    #[test]
    fn a_floor_triangle_on_its_edge_has_no_plane() {
        for up in [0., 0.0001, -1.] {
            let mut level = level();
            level.map.objects[0].parts[0].planes[0] = [1., 0., up, 0.];
            let g = parse(&graph(&GOOD), &level).unwrap();
            let slope = &g.sht.rooms[0].floor_tris[0];
            assert_eq!((slope.plane, slope.height_at(100., 100.)), (None, None), "{up}");
        }
    }

    #[test]
    fn a_link_joins_two_areas_and_each_area_lists_it() {
        let g = good();
        let link = Link {
            kind: 2,
            name: "shermantransition01".into(),
            ends: [(0, 0), (1, 0)],
            nodes: [1, u32::MAX],
            line: [[0., 100.], [200., 100.]],
            height: 125.,
            normal: [0., 1.],
            points: [[100., 75., 150.], [100., 25., 50.]],
        };
        assert_eq!(g.sht.links, [link]);
        assert!(g.sht.rooms.iter().all(|r| r.areas[0].links == [0]));
    }

    #[test]
    fn what_is_not_known_is_kept_apart_and_never_under_rogue_spears_names() {
        let g = good();
        let rest = &g.rooms[0];
        assert_eq!(rest.floors, [FaceName { mesh: 0, face: 0, flags: 0x11 }, FaceName { mesh: 1, face: 0, flags: 0x11 }]);
        assert_eq!(rest.unknown_faces, [FaceName { mesh: 1, face: 0, flags: 0x11 }]);
        assert_eq!(rest.walls, [WallRest { flags: 0x5001, unknown: [0., -1.] }]);
        assert_eq!(rest.cover, [[CoverRest { at: [100., 300., 200.], unknown: [0., 1., 1., 0.], unknown_bytes: [1, 2, 3, 4, 5, 6, 7] }]]);
        let room = &g.sht.rooms[0];
        assert_eq!(room.walls, [Wall { flags: 0, bottom: 100., top: 250., from: [0., 100.], to: [400., 200.], normal: [0.; 2] }]);
        assert_eq!(g.sht.ladder_walls().count(), 0, "a flag bit that would be a ladder in Rogue Spear");
        assert!(room.areas[0].cover.is_empty() && room.areas[0].grid.cover_in(0, 1).is_empty() && room.areas[0].grid.walls_in(0, 1).is_empty());
    }

    #[test]
    fn a_file_cut_short_or_with_bytes_over_is_an_error() {
        let mut full = graph(&GOOD);
        for n in 0..full.len() {
            assert!(parse(&full[..n], &level()).is_err(), "cut at {n}");
        }
        full.push(0);
        assert!(parse(&full, &level()).is_err());
    }

    #[test]
    fn a_wrong_word_anywhere_never_panics() {
        let (full, level) = (graph(&GOOD), level());
        for at in 0..full.len() - 3 {
            for word in [u32::MAX, 0x7fff_ffff, 0x0100_0000, 40, 0] {
                let mut bad = full.clone();
                bad[at..at + 4].copy_from_slice(&word.to_le_bytes());
                let _ = parse(&bad, &level);
            }
        }
    }

    #[test]
    fn a_number_that_names_nothing_is_an_error() {
        assert!(parse(&graph(&Made { area_floors: vec![2], ..GOOD }), &level()).is_err(), "a floor the room does not have");
        assert!(parse(&graph(&Made { edge: 2, ..GOOD }), &level()).is_err(), "an edge to no node");
        assert!(parse(&graph(&Made { link_id: 8, ..GOOD }), &level()).is_err(), "a link that is not there");
        assert!(parse(&graph(&Made { link_node: 2, ..GOOD }), &level()).is_err(), "a link to a node its area does not have");
        assert!(parse(&graph(&Made { link_room: "20", ..GOOD }), &level()).is_err(), "a link to an area that room does not have");
        assert!(parse(&graph(&Made { first_room: "21", ..GOOD }), &level()).is_err(), "a room the level does not have");
        assert!(parse(&graph(&Made { first_room: "1", ..GOOD }), &level()).is_err(), "the same room twice");
        assert!(parse(&graph(&Made { room_over: true, ..GOOD }), &level()).is_err(), "a room longer than what is read of it");
        let mut other = graph(&GOOD);
        other[..4].copy_from_slice(&1.84f32.to_le_bytes());
        assert!(parse(&other, &level()).is_err(), "another version");
    }

    /// Counted on the 48 stock files of Ghost Recon and its two expansions and the 18 of The Sum of All Fears
    #[test]
    fn every_later_engine_walking_graph_reads_and_fits_its_level() {
        let maps = later_files("map");
        let files = later_files("sht");
        let (mut rooms, mut areas, mut nodes, mut links, mut floors, mut castles) = (0, 0, 0, 0, 0, 0);
        // Nodes that stand over a floor of their own area
        let (mut over, mut on_edge, mut beside_plane) = (0, 0, 0);
        // Links whose line is as high as one of the points beside it
        let mut level_links = 0;
        for f in &files {
            let beside = |m: &&std::path::PathBuf| m.parent() == f.parent() && m.file_stem().unwrap().eq_ignore_ascii_case(f.file_stem().unwrap());
            let level = read_level(maps.iter().find(beside).unwrap_or_else(|| panic!("no map beside {}", f.display()))).unwrap();
            let g = read(f, &level).unwrap_or_else(|e| panic!("{e:#}"));
            assert_eq!(g.sht.rooms.len(), level.rooms.len(), "{}", f.display());
            rooms += g.sht.rooms.len();
            links += g.sht.links.len();
            for l in &g.sht.links {
                level_links += l.points.iter().any(|p| (p[1] - l.height).abs() < 50.0) as usize;
                for ((r, a), n) in l.ends.into_iter().zip(l.nodes) {
                    assert!(n == u32::MAX || (n as usize) < g.sht.rooms[r].areas[a].nodes.len(), "{}: {}", f.display(), l.name);
                }
            }
            for (room, rest) in g.sht.rooms.iter().zip(&g.rooms) {
                let of_level = level.rooms.iter().find(|r| r.name == room.name).unwrap();
                let names = |a: &[Area]| a.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
                assert_eq!(names(&room.areas), of_level.floors.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), "{}", f.display());
                assert_eq!(room.floors.iter().map(|l| (l.level, l.height)).collect::<Vec<_>>(), of_level.heights.iter().map(|&(n, h)| (n, h * METRE)).collect::<Vec<_>>());
                areas += room.areas.len();
                floors += room.floor_tris.len();
                let object = level.map.objects.iter().position(|o| o.name == room.name).unwrap();
                for (tri, name) in room.floor_tris.iter().zip(&rest.floors) {
                    let face = level.face(object, name.mesh as usize, name.face as usize).unwrap();
                    let heights = face.corners.map(|c| c[2]);
                    let (top, bottom) = (heights.into_iter().fold(f32::MIN, f32::max), heights.into_iter().fold(f32::MAX, f32::min));
                    assert!((tri.top / METRE - top).abs() < 0.01 && (tri.bottom / METRE - bottom).abs() < 0.01, "{}: room {} {name:?}", f.display(), room.name);
                    // A few stand on their edge
                    let Some([a, b, c]) = tri.plane else {
                        on_edge += 1;
                        continue;
                    };
                    let off = face.corners.map(|p| (a * place(p)[0] + b * place(p)[2] + c - place(p)[1]).abs()).into_iter().fold(0.0, f32::max);
                    assert!(off < 50.0, "{}: room {} {name:?} is {off} off its plane", f.display(), room.name);
                    beside_plane += (off > 1.0) as usize;
                }
                for area in &room.areas {
                    nodes += area.nodes.len();
                    let b = area.bounds;
                    for n in &area.nodes {
                        assert!((0..3).all(|k| b[k] - 5.0 <= n.pos[k] && n.pos[k] <= b[k + 3] + 5.0), "{}: {}", f.display(), area.name);
                        over += area.floor_tris.iter().map(|&t| &room.floor_tris[t as usize])
                            .any(|t| t.holds(n.pos[0], n.pos[2]) && t.height_at(n.pos[0], n.pos[2]).is_some_and(|y| (y - n.pos[1]).abs() < 5.0)) as usize;
                    }
                }
            }
            if f.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mp_castle.sht")) {
                castles += 1;
                // The middle of a building's room, as the .map names and places it, is in that room's area
                let floor = &level.rooms.iter().find(|r| r.name == "20").unwrap().floors[0];
                let b = &floor.boxes[0];
                let local: [f32; 3] = std::array::from_fn(|k| (b.min[k] + b.max[k]) / 2.0);
                let middle = std::array::from_fn(|c| (0..3).map(|r| local[r] * b.rotation[r][c]).sum::<f32>() + b.position[c]);
                let (r, a) = g.sht.area_of(place(middle)).expect("a floor under the middle of room 20");
                assert_eq!((g.sht.rooms[r].name.as_str(), &g.sht.rooms[r].areas[a].name), ("20", &floor.name));
            }
        }
        eprintln!("graphs {}, rooms {rooms}, areas {areas}, nodes {nodes} ({over} on a floor of their area), links {links} ({level_links} as high as a point beside them), floors {floors} ({on_edge} on edge, {beside_plane} more than a hundredth of a metre off their plane)", files.len());
        if files.len() == 66 {
            assert_eq!((rooms, areas, nodes, links, castles, on_edge), (1088, 1297, 61070, 1975, 1, 47));
        }
        assert!(level_links * 100 >= links * 99, "{level_links} of {links} links are as high as a point beside them");
        assert!(over * 100 >= nodes * 99, "{over} of {nodes} nodes stand on a floor of their area");
    }
}
