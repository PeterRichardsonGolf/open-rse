//! Level files of the later Red Storm engine (Ghost Recon, The Sum of All Fears): what is drawn (`parse`), and the whole level
//! with its rooms, portals, collision data and object entries (`parse_level`).
//! Layout: little-endian; a string is a u32 length then that many bytes; every section starts with a
//! header (size, id, "Version" string, version value, name) whose size counts from the end of the header.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};

/// A level: its texture names and its objects
#[derive(Clone, Debug)]
pub struct Map4 {
    pub textures: Vec<String>,
    pub objects: Vec<Object4>,
    /// The level's object list: where each placed object stands. An object named by an entry is drawn once per
    /// entry, at the entry's place; every other object is drawn as it is.
    pub instances: Vec<Instance4>,
}

/// One placed object: an index into `Map4::objects` and the entry's transform (row-vector convention: a local
/// vertex v goes to v * rotation + position)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance4 {
    pub object: usize,
    pub rotation: [[f32; 3]; 3],
    pub position: [f32; 3],
}

impl Instance4 {
    pub fn apply(&self, v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|c| (0..3).map(|r| v[r] * self.rotation[r][c]).sum::<f32>() + self.position[c])
    }
}

impl Map4 {
    /// What to draw: each object with its transform (None = as stored). Objects an entry places are left out of
    /// the plain list and appear once per entry.
    pub fn placed(&self) -> Vec<(&Object4, Option<Instance4>)> {
        let mut named = vec![false; self.objects.len()];
        for i in &self.instances {
            named[i.object] = true;
        }
        let plain = self.objects.iter().zip(named).filter(|(_, named)| !named).map(|(o, _)| (o, None));
        let placed = self.instances.iter().map(|i| (&self.objects[i.object], Some(*i)));
        plain.chain(placed).collect()
    }
}

/// One object: shared vertices (Z up, metres) and the parts drawn from them
#[derive(Clone, Debug)]
pub struct Object4 {
    pub name: String,
    pub vertices: Vec<[f32; 3]>,
    pub parts: Vec<Part4>,
}

/// One part of an object, with its texture layers
#[derive(Clone, Debug)]
pub struct Part4 {
    /// Index into `Map4::textures`
    pub texture: Option<usize>,
    pub detail_texture: Option<usize>,
    /// Baked lighting texture index into `Map4::textures`
    pub darkmap: Option<usize>,
    /// Vertex indices into `Object4::vertices`
    pub faces: Vec<[u16; 3]>,
    /// Indices into this part's own UV sets and colours
    pub texture_faces: Vec<[u16; 3]>,
    /// The base texture UVs, one per part vertex
    pub uvs: Vec<[f32; 2]>,
    /// The baked lighting UVs, or the second set if there is no darkmap
    pub darkmap_uvs: Vec<[f32; 2]>,
    pub colours: Vec<[f32; 4]>,
    /// Each face's plane: its normal n and a distance d, with n . p + d = 0 on the face
    pub planes: Vec<[f32; 4]>,
}

/// Rogue Spear's units in one unit of a later game's level, which is a metre
pub const METRE: f32 = 100.0;

/// A place of a later level (metres, Z up) in the engine's level space (Rogue Spear's units, Y up)
pub fn place(p: [f32; 3]) -> [f32; 3] {
    [p[0] * METRE, p[2] * METRE, p[1] * METRE]
}

/// A whole level: what `Map4` holds, and what play needs beside it. Lengths and axes are the file's own (metres, Z up).
#[derive(Clone, Debug)]
pub struct Level4 {
    pub map: Map4,
    /// The collision data of each of the map's objects, in the same order
    pub collision: Vec<Collision4>,
    /// The object list, in the file's order
    pub entries: Vec<Entry4>,
    pub portals: Vec<Portal4>,
    pub rooms: Vec<Room4>,
    pub transitions: Vec<Transition4>,
    pub planning_levels: Vec<PlanningLevel4>,
}

/// One face of an object: its corners, and its plane as in `Part4::planes`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face4 {
    pub corners: [[f32; 3]; 3],
    pub plane: [f32; 4],
}

impl Level4 {
    /// Face `face` of mesh `mesh` of the object `object`. An object's meshes are its drawn parts, then its collision-only
    /// meshes, each in the file's order.
    pub fn face(&self, object: usize, mesh: usize, face: usize) -> Option<Face4> {
        let (o, c) = (self.map.objects.get(object)?, self.collision.get(object)?);
        let (vertices, corners, plane) = match mesh.checked_sub(o.parts.len()) {
            None => {
                let part = &o.parts[mesh];
                (&o.vertices, *part.faces.get(face)?, *part.planes.get(face)?)
            }
            Some(k) => {
                let [i, j, l, plane] = *c.meshes.get(k)?.faces.get(face)?;
                (&c.vertices, [i, j, l], *c.planes.get(plane as usize)?)
            }
        };
        let [i, j, l] = corners.map(|k| vertices.get(k as usize).copied());
        Some(Face4 { corners: [i?, j?, l?], plane })
    }
}

/// What a mesh of an object is to collision
#[derive(Clone, Debug, PartialEq)]
pub struct Surface4 {
    pub name: String,
    pub flags: u32,
    /// The surface type's number, if it has one
    pub kind: Option<u32>,
}

/// The collision data of one object
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collision4 {
    /// Its light halos: a name and where it is placed
    pub halos: Vec<(String, [f32; 12])>,
    /// The corners and the planes of the collision-only meshes
    pub vertices: Vec<[f32; 3]>,
    pub planes: Vec<[f32; 4]>,
    /// One for each of the object's drawn parts, in the same order
    pub parts: Vec<Surface4>,
    pub meshes: Vec<CollisionMesh4>,
}

/// A mesh that is only for collision and never drawn
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionMesh4 {
    pub surface: Surface4,
    /// Three indices into `Collision4::vertices`, then one into `Collision4::planes`
    pub faces: Vec<[u16; 4]>,
}

/// An opening between two rooms
#[derive(Clone, Debug, PartialEq)]
pub struct Portal4 {
    pub name: String,
    pub points: Vec<[f32; 3]>,
    /// The two rooms' numbers, each a room's name in the room list
    pub rooms: [u32; 2],
    pub unknown: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room4 {
    /// The room's number as text
    pub name: String,
    pub floors: Vec<Floor4>,
    /// The planning floors the room is on: number and height
    pub heights: Vec<(f32, f32)>,
    pub unknown: (u8, [u32; 3]),
}

/// A floor, landing, stair or ramp of a room
#[derive(Clone, Debug, PartialEq)]
pub struct Floor4 {
    pub name: String,
    pub boxes: Vec<Box4>,
    /// The planning floor's number; two for a stair or ramp between two floors
    pub numbers: Vec<f32>,
    pub unknown: u8,
}

/// A turned box: `min` and `max` are corners in its own axes
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub rotation: [[f32; 3]; 3],
    pub position: [f32; 3],
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// A line where one floor passes into the next
#[derive(Clone, Debug, PartialEq)]
pub struct Transition4 {
    pub name: String,
    pub ends: [[f32; 3]; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanningLevel4 {
    pub number: f32,
    pub height: f32,
    /// The names of the rooms on it
    pub rooms: Vec<String>,
}

/// An entry of the object list
#[derive(Clone, Debug, PartialEq)]
pub struct Entry4 {
    /// The entry's id, which says what sort of entry it is
    pub id: u32,
    pub name: String,
    /// Lines of `key=value`
    pub properties: String,
    pub rotation: [[f32; 3]; 3],
    pub position: [f32; 3],
    /// The object it places: an index into `Map4::objects`
    pub object: Option<usize>,
    pub clip: Option<Clip4>,
    /// The entry's bytes after what is read
    pub unknown: Vec<u8>,
}

impl Entry4 {
    /// The words in angle brackets in its name (`door` of "gate<door>")
    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.name.split('<').skip(1).filter_map(|s| s.split_once('>')).map(|(tag, _)| tag)
    }

    /// The value of one of its property lines, whatever the key's case
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim())
    }
}

/// An entry's animation. Its keys are whole poses in the level's own space; a time is in ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip4 {
    pub largest: f32,
    pub smallest: f32,
    /// Ticks per second
    pub rate: f32,
    pub positions: Vec<(f32, [f32; 3])>,
    /// Quaternions x, y, z, w
    pub rotations: Vec<(f32, [f32; 4])>,
    pub unknown: ([u32; 3], [u8; 3]),
}

/// Reads a whole level. Where `parse` gives what can be drawn of a file that breaks off after its geometry, this one
/// gives an error for it.
pub fn parse_level(bytes: &[u8]) -> Result<Level4> {
    let mut c = Cursor { b: bytes, at: 0 };
    ensure!(c.string()? == "BeginMapv4.0", "not a later-engine level file");
    c.skip(W32)?; // date
    let mut collision = Vec::new();
    let (textures, objects) = geometry(&mut c, true, Some(&mut collision))?;
    for o in &objects {
        let corners = o.parts.iter().flat_map(|p| p.faces.iter().flatten());
        ensure!(corners.into_iter().all(|&i| (i as usize) < o.vertices.len()), "object {} has a face of a missing corner", o.name);
    }
    let mut portals = None;
    let entries = loop {
        let (size, name) = c.header()?;
        let end = c.end_of(size)?;
        match name.as_str() {
            "PortalList" => portals = Some(c.items(HEADER, portal).context("the portals")?),
            "ObjectList" => {
                let entries = raw_entries(&mut c)?.into_iter().map(|e| entry(e, &objects)).collect::<Result<Vec<_>>>()?;
                c.ends_at(end, &name)?;
                break entries;
            }
            _ => c.at = end, // light, fog and what hides what is behind it: not read here
        }
        c.ends_at(end, &name)?;
    };
    let portals = portals.context("the level has no portal list")?;
    let rooms = c.last_section("RoomList", ROOM, room)?;
    let transitions = c.last_section("TransitionLineList", W32 + 2 * VERTEX, |c| Ok(Transition4 { name: c.string()?, ends: [c.v3()?, c.v3()?] }))?;
    let planning_levels = c.last_section("PlanningLevelList", W32 + W32 + W32, |c| {
        Ok(PlanningLevel4 { number: c.f32()?, height: c.f32()?, rooms: c.items(W32, Cursor::string)? })
    })?;
    c.ends_at(bytes.len(), "the file")?;
    let instances = entries.iter().filter_map(|e| e.object.map(|object| Instance4 { object, rotation: e.rotation, position: e.position })).collect();
    Ok(Level4 { map: Map4 { textures, objects, instances }, collision, entries, portals, rooms, transitions, planning_levels })
}

pub fn read_level(path: &Path) -> Result<Level4> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse_level(&bytes).with_context(|| path.display().to_string())
}

pub fn read(path: &Path) -> Result<Map4> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&bytes).with_context(|| path.display().to_string())
}

/// Width of a u32 or f32 in bytes
const W32: usize = 4;
/// Width of a u16 in bytes
const W16: usize = 2;
/// A material after its header: f32, u32, 12 f32, f32, u8
const MATERIAL_BODY: usize = W32 + W32 + 12 * W32 + W32 + 1;
/// A texture after its name: u32, u32, f32
const TEXTURE_TAIL: usize = W32 + W32 + W32;
/// A face normal: 4 f32
const NORMAL: usize = 4 * W32;
/// Three f32 make a vertex
const VERTEX: usize = 3 * W32;
const PART_TEXTURE_WORDS: usize = 6;
const NO_DARKMAP: u32 = 0xFFFFFFFF;
/// The least a section header takes: size, id, "Version" and its value, and the name's length
const HEADER: usize = 5 * W32;
/// The least a room takes: its own header, a byte, and six counts and words
const ROOM: usize = HEADER + 1 + 6 * W32;
/// The least a floor of a room takes: its name's length, two counts and a byte
const FLOOR: usize = 3 * W32 + 1;
/// A box of a floor: a turn, a place and two corners
const BOX: usize = 6 * VERTEX;
/// A light halo's placement
const PLACEMENT: usize = 4 * VERTEX;
/// The first object version whose collision data starts with the light halos
const HALOS_SINCE: u32 = 5;
/// The id of an object list entry that can have a clip
const PLACED: u32 = 50;
/// A position key of a clip, and a rotation key: the key's type, a word, its time, then its values
const POSITION_KEY: (u32, usize) = (3, 3 * W32 + VERTEX);
const ROTATION_KEY: (u32, usize) = (4, 3 * W32 + VERTEX + 4 * W32);

pub(super) struct Cursor<'a> {
    pub(super) b: &'a [u8],
    pub(super) at: usize,
}

impl<'a> Cursor<'a> {
    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len());
        let Some(end) = end else { bail!("needs {n} bytes at {} of {}", self.at, self.b.len()) };
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    pub(super) fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    pub(super) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(W32)?.try_into()?))
    }
    /// A count of items of `size` bytes each, which must fit in what is left
    pub(super) fn count(&mut self, size: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        ensure!(n.saturating_mul(size) <= self.b.len() - self.at, "count {n} at {} is larger than the file", self.at);
        Ok(n)
    }
    pub(super) fn string(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        let s = self.take(n)?;
        let s = s.split(|&c| c == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(s).into_owned())
    }
    /// A section header: the size of what follows it and the section's name
    fn header(&mut self) -> Result<(usize, String)> {
        self.full_header().map(|h| (h.size, h.name))
    }
    fn full_header(&mut self) -> Result<Header> {
        let size = self.u32()? as usize;
        let id = self.u32()?;
        self.string()?;
        let version = self.u32()?;
        Ok(Header { size, id, version, name: self.string()? })
    }
    pub(super) fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub(super) fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(W16)?.try_into()?))
    }
    /// So many f32 one after another
    pub(super) fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        Ok(self.f32s::<N>(1)?[0])
    }
    pub(super) fn v3(&mut self) -> Result<[f32; 3]> {
        self.floats()
    }
    /// A count, then so many items of at least `least` bytes each
    pub(super) fn items<T>(&mut self, least: usize, mut item: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.count(least)?;
        (0..n).map(|i| item(self).with_context(|| format!("item {i} of {n}"))).collect()
    }
    /// Where the `size` bytes from here end, which must be in the file
    pub(super) fn end_of(&self, size: usize) -> Result<usize> {
        self.at.checked_add(size).filter(|&e| e <= self.b.len()).with_context(|| format!("{size} bytes at {} run past the end", self.at))
    }
    pub(super) fn ends_at(&self, end: usize, what: &str) -> Result<()> {
        ensure!(self.at == end, "{what} ends at {}, not {end}", self.at);
        Ok(())
    }
    /// One of the sections after the object list, whose header has no version: a list of items
    fn last_section<T>(&mut self, name: &str, least: usize, item: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let size = self.u32()? as usize;
        self.skip(W32)?; // id
        let found = self.string()?;
        ensure!(found == name, "a section {found} where {name} belongs");
        let end = self.end_of(size)?;
        let list = self.items(least, item).with_context(|| name.to_string())?;
        self.ends_at(end, name)?;
        Ok(list)
    }
    pub(super) fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(W32)?.try_into()?))
    }
    fn index(&mut self) -> Result<usize> {
        Ok(self.u32()? as usize)
    }
    fn f32s<const N: usize>(&mut self, n: usize) -> Result<Vec<[f32; N]>> {
        let bytes = self.take(n * N * W32)?;
        Ok(bytes.chunks_exact(N * W32).map(|c| std::array::from_fn(|i| f32::from_le_bytes(c[i * W32..(i + 1) * W32].try_into().unwrap()))).collect())
    }
    fn u16s(&mut self, n: usize) -> Result<Vec<[u16; 3]>> {
        let bytes = self.take(n * 3 * W16)?;
        Ok(bytes.chunks_exact(3 * W16).map(|c| std::array::from_fn(|i| u16::from_le_bytes([c[i * W16], c[i * W16 + 1]]))).collect())
    }
}

struct Header {
    size: usize,
    id: u32,
    version: u32,
    name: String,
}

pub fn parse(bytes: &[u8]) -> Result<Map4> {
    let mut c = Cursor { b: bytes, at: 0 };
    ensure!(c.string()? == "BeginMapv4.0", "not a later-engine level file");
    c.skip(W32)?; // date
    body(&mut c, true)
}

/// A separate model (.pob): "BeginPOB", two f32, then "BeginModel" and a level's own layout without the date
pub fn parse_pob(bytes: &[u8]) -> Result<Map4> {
    let mut c = Cursor { b: bytes, at: 0 };
    ensure!(c.string()? == "BeginPOB", "not a later-engine model file");
    c.skip(2 * W32)?;
    ensure!(c.string()? == "BeginModel", "not a later-engine model file");
    body(&mut c, true)
}

/// A separate model of either kind: a .pob ("BeginPOB" header first) or a .qob (the "BeginModel" body directly)
pub fn parse_model(bytes: &[u8]) -> Result<Map4> {
    let mut c = Cursor { b: bytes, at: 0 };
    match c.string()?.as_str() {
        "BeginPOB" => {
            c.skip(2 * W32)?;
            ensure!(c.string()? == "BeginModel", "not a later-engine model file");
            body(&mut c, true)
        }
        "BeginModel" => body(&mut c, false),
        _ => bail!("not a later-engine model file"),
    }
}

pub fn read_model(path: &Path) -> Result<Map4> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse_model(&bytes).with_context(|| path.display().to_string())
}

pub fn read_pob(path: &Path) -> Result<Map4> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    parse_pob(&bytes).with_context(|| path.display().to_string())
}

/// `second_header`: each object has a second section header before its vertices (levels and .pob models; a .qob has none)
fn body(c: &mut Cursor, second_header: bool) -> Result<Map4> {
    let (textures, objects) = geometry(c, second_header, None)?;
    let instances = object_list(c, &objects).unwrap_or_default();
    Ok(Map4 { textures, objects, instances })
}

/// The materials (not kept), the texture names and the objects; with `collision`, each object's collision data too, which
/// must then end where the object does
fn geometry(c: &mut Cursor, second_header: bool, mut collision: Option<&mut Vec<Collision4>>) -> Result<(Vec<String>, Vec<Object4>)> {
    let bytes = c.b;
    c.header()?;
    let n = c.count(MATERIAL_BODY)?;
    for _ in 0..n {
        c.header()?;
        c.skip(MATERIAL_BODY)?;
    }
    let n = c.count(HEADER)?;
    let mut textures = Vec::with_capacity(n);
    for _ in 0..n {
        c.header()?;
        c.skip(1)?;
        textures.push(c.string()?);
        c.skip(TEXTURE_TAIL)?;
    }
    c.header()?;
    let n = c.count(HEADER)?;
    let mut objects = Vec::with_capacity(n);
    for i in 0..n {
        let (size, name) = c.header()?;
        let end = c.at.checked_add(size).filter(|&e| e <= bytes.len());
        let Some(end) = end else { bail!("object {i} runs past the end") };
        let (object, version) = object(c, name, textures.len(), second_header).with_context(|| format!("object {i}"))?;
        if let Some(collision) = collision.as_deref_mut() {
            collision.push(object_collision(c, version, object.parts.len()).with_context(|| format!("collision data of object {i}"))?);
            c.ends_at(end, &object.name)?;
        }
        objects.push(object);
        c.at = end;
    }
    Ok((textures, objects))
}

/// What stands after an object's `parts` drawn parts
fn object_collision(c: &mut Cursor, version: u32, parts: usize) -> Result<Collision4> {
    let surface = |c: &mut Cursor| -> Result<Surface4> {
        let (name, flags, kind) = (c.string()?, c.u32()?, c.u32()?);
        Ok(Surface4 { name, flags, kind: (kind != u32::MAX).then_some(kind) })
    };
    let halos = if version >= HALOS_SINCE { c.items(W32 + PLACEMENT, |c| Ok((c.string()?, c.floats()?)))? } else { Vec::new() };
    let n = c.count(VERTEX)?;
    let vertices = c.f32s::<3>(n)?;
    let n = c.count(NORMAL)?;
    let planes = c.f32s::<4>(n)?;
    let total = c.index()?;
    let drawn = c.items(3 * W32, surface)?;
    let meshes = c.items(4 * W32, |c| {
        let surface = surface(c)?;
        let faces = c.items(4 * W16, |c| Ok([c.u16()?, c.u16()?, c.u16()?, c.u16()?]))?;
        Ok(CollisionMesh4 { surface, faces })
    })?;
    ensure!(drawn.len() == parts && total == parts + meshes.len(), "{total} meshes, {} of them drawn, for {parts} parts", drawn.len());
    for &[i, j, k, plane] in meshes.iter().flat_map(|m| &m.faces) {
        ensure!([i, j, k].iter().all(|&v| (v as usize) < vertices.len()) && (plane as usize) < planes.len(), "a face of a missing corner or plane");
    }
    Ok(Collision4 { halos, vertices, planes, parts: drawn, meshes })
}

fn portal(c: &mut Cursor) -> Result<Portal4> {
    let (size, name) = c.header()?;
    let end = c.end_of(size)?;
    let n = c.count(VERTEX)?;
    let points = c.f32s::<3>(n)?;
    let portal = Portal4 { points, rooms: [c.u32()?, c.u32()?], unknown: c.u8()?, name };
    c.ends_at(end, &portal.name)?;
    Ok(portal)
}

fn room(c: &mut Cursor) -> Result<Room4> {
    c.skip(W32)?; // id
    ensure!(c.string()? == "Version", "not a room");
    c.skip(W32)?;
    let name = c.string()?;
    let (byte, word) = (c.u8()?, c.u32()?);
    let floors = c.items(FLOOR, |c| {
        let name = c.string()?;
        let boxes = c.items(BOX, |c| Ok(Box4 { rotation: [c.v3()?, c.v3()?, c.v3()?], position: c.v3()?, min: c.v3()?, max: c.v3()? }))?;
        Ok(Floor4 { name, boxes, numbers: c.items(W32, Cursor::f32)?, unknown: c.u8()? })
    })?;
    let heights = c.items(2 * W32, |c| Ok((c.f32()?, c.f32()?)))?;
    Ok(Room4 { name, floors, heights, unknown: (byte, [word, c.u32()?, c.u32()?]) })
}

/// An object list entry as far as every sort of entry is alike
struct RawEntry<'a> {
    id: u32,
    name: String,
    properties: String,
    rotation: [[f32; 3]; 3],
    position: [f32; 3],
    rest: &'a [u8],
}

impl RawEntry<'_> {
    /// The object it places: its "model=" line names it; without one it places the object of its own name
    fn object(&self, objects: &[Object4]) -> Option<usize> {
        let model = self.properties.lines().find_map(|l| l.trim().strip_prefix("model=")).unwrap_or(&self.name);
        objects.iter().position(|o| o.name.eq_ignore_ascii_case(model.trim()))
    }
}

/// The entries of the object list, from their count on
fn raw_entries<'a>(c: &mut Cursor<'a>) -> Result<Vec<RawEntry<'a>>> {
    c.items(HEADER, |c| {
        let head = c.full_header()?;
        let end = c.end_of(head.size)?;
        let (_, name) = c.header()?;
        let properties = c.string()?;
        let rotation = [c.v3()?, c.v3()?, c.v3()?];
        let position = c.v3()?;
        let rest = c.b.get(c.at..end).context("an object entry is longer than its size")?;
        c.at = end;
        Ok(RawEntry { id: head.id, name, properties, rotation, position, rest })
    })
}

fn entry(raw: RawEntry, objects: &[Object4]) -> Result<Entry4> {
    let object = raw.object(objects);
    let mut c = Cursor { b: raw.rest, at: 0 };
    let clip = if raw.id == PLACED { clip(&mut c).with_context(|| format!("the clip of {}", raw.name))? } else { None };
    let unknown = c.b[c.at..].to_vec();
    let RawEntry { id, name, properties, rotation, position, .. } = raw;
    Ok(Entry4 { id, name, properties, rotation, position, object, clip, unknown })
}

fn clip(c: &mut Cursor) -> Result<Option<Clip4>> {
    match c.u32()? {
        0 => return Ok(None),
        1 => {}
        n => bail!("{n} clips, which no level has"),
    }
    let words = [c.u32()?, c.u32()?];
    let [largest, smallest, rate] = c.floats()?;
    let unknown = ([words[0], words[1], c.u32()?], [c.u8()?, c.u8()?, c.u8()?]);
    let key = |c: &mut Cursor, kind: u32| -> Result<f32> {
        let found = c.u32()?;
        ensure!(found == kind, "a key of type {found}, not {kind}");
        c.skip(W32)?;
        c.f32()
    };
    let positions = c.items(POSITION_KEY.1, |c| Ok((key(c, POSITION_KEY.0)?, c.v3()?)))?;
    let rotations = c.items(ROTATION_KEY.1, |c| {
        let time = key(c, ROTATION_KEY.0)?;
        c.skip(VERTEX)?; // not used
        Ok((time, c.floats()?))
    })?;
    Ok(Some(Clip4 { largest, smallest, rate, positions, rotations, unknown }))
}

/// The sections after the geometry list, up to the object list (each header's size counts what follows it); the
/// entries after it are not read. A file that stops or breaks here simply has no placements.
fn object_list(c: &mut Cursor, objects: &[Object4]) -> Result<Vec<Instance4>> {
    loop {
        let (size, name) = c.header()?;
        if name == "ObjectList" {
            break;
        }
        c.skip(size)?;
    }
    let entries = raw_entries(c)?;
    Ok(entries.iter().filter_map(|e| e.object(objects).map(|object| Instance4 { object, rotation: e.rotation, position: e.position })).collect())
}

/// An object up to its collision data, with its version (0 where it has no header of its own)
fn object(c: &mut Cursor, name: String, textures: usize, second_header: bool) -> Result<(Object4, u32)> {
    let version = if second_header { c.full_header()?.version } else { 0 };
    c.skip(2)?;
    let n = c.count(VERTEX)?;
    let vertices = c.f32s::<3>(n)?;
    let n = c.count(1)?;
    let mut parts = Vec::with_capacity(n);
    for i in 0..n {
        parts.push(part(c, textures).with_context(|| format!("part {i}"))?);
    }
    Ok((Object4 { name, vertices, parts }, version))
}

fn part(c: &mut Cursor, textures: usize) -> Result<Part4> {
    c.skip(2)?;
    c.skip(1)?; // the third header byte adds a white colour attribute
    c.skip(W32)?;
    let textured = c.u32()?;
    // One texture index per layer: the first is the base, the second the detail layer
    let count = textured as usize;
    ensure!(count.saturating_mul(W32) <= c.b.len() - c.at, "{count} texture indices are larger than the file");
    let mut indices = Vec::with_capacity(count);
    for _ in 0..count {
        indices.push(c.index()?);
    }
    let (texture, detail_texture) = (indices.first().copied(), indices.get(1).copied());
    c.skip(W32)?;
    let darkmap_word = c.u32()?;
    c.skip((PART_TEXTURE_WORDS - 2) * W32)?;
    let faces_n = c.count(NORMAL + 2 * 3 * W16)?;
    let planes = c.f32s::<4>(faces_n)?;
    let faces = c.u16s(faces_n)?;
    let texture_faces = c.u16s(faces_n)?;
    let vc = c.count(1)?;
    let tc = c.count(1)?;
    let darkmap = (tc >= 2 && darkmap_word != NO_DARKMAP && (darkmap_word as usize) < textures)
        .then_some(darkmap_word as usize);
    ensure!(vc.saturating_mul(VERTEX + tc * 2 * W32 + 4 * W32) <= c.b.len() - c.at, "{vc} part vertices are larger than the file");
    c.skip(vc * VERTEX)?;
    let first_uvs = if tc > 0 { c.f32s::<2>(vc)? } else { Vec::new() };
    let second_uvs = if tc >= 2 { c.f32s::<2>(vc)? } else { Vec::new() };
    c.skip(vc * 2 * W32 * tc.saturating_sub(2))?;
    // A darkmapped part stores the atlas coordinates before the base coordinates.
    let (uvs, darkmap_uvs) = if darkmap.is_some() {
        (second_uvs, first_uvs)
    } else {
        (first_uvs, second_uvs)
    };
    // A part may have no coordinates at all; one that has some must have every one its faces name
    ensure!(uvs.is_empty() || texture_faces.iter().flatten().all(|&i| (i as usize) < uvs.len()), "a face of a missing texture coordinate");
    let colours = c.f32s::<4>(vc)?;
    Ok(Part4 { texture, detail_texture, darkmap, faces, texture_faces, uvs, darkmap_uvs, colours, planes })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn u32s(b: &mut Vec<u8>, v: u32) {
        b.extend(v.to_le_bytes());
    }
    fn f32s(b: &mut Vec<u8>, v: &[f32]) {
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    fn string(b: &mut Vec<u8>, s: &str) {
        u32s(b, s.len() as u32 + 1);
        b.extend(s.as_bytes());
        b.push(0);
    }
    /// A section header whose size is `size`
    fn head(b: &mut Vec<u8>, size: usize, name: &str) {
        head_of(b, size, 7, 1, name);
    }
    fn head_of(b: &mut Vec<u8>, size: usize, id: u32, version: u32, name: &str) {
        u32s(b, size as u32);
        u32s(b, id);
        string(b, "Version");
        u32s(b, version);
        string(b, name);
    }
    fn part(textured: u32, detail: u8, darkmap: u32, uv_sets: u32) -> Vec<u8> {
        let mut p = vec![0, 0, detail];
        u32s(&mut p, 0);
        u32s(&mut p, textured);
        for index in 0..textured {
            u32s(&mut p, index);
        }
        for word in [0, darkmap, 0, 0, 0, 0] {
            u32s(&mut p, word);
        }
        u32s(&mut p, 1); // one face
        f32s(&mut p, &[0.0, 0.0, 1.0, 0.0]);
        for i in [0u16, 1, 2, 2, 1, 0] {
            p.extend(i.to_le_bytes());
        }
        u32s(&mut p, 3); // part vertices
        u32s(&mut p, uv_sets);
        f32s(&mut p, &[0.0; 9]);
        let base_uvs = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0];
        let atlas_uvs = [0.25, 0.5, 0.5, 0.75, 0.75, 1.0];
        if darkmap == 1 && uv_sets >= 2 {
            f32s(&mut p, &atlas_uvs);
            f32s(&mut p, &base_uvs);
            for _ in 2..uv_sets {
                f32s(&mut p, &[0.0; 6]);
            }
        } else {
            f32s(&mut p, &base_uvs);
            for _ in 1..uv_sets {
                f32s(&mut p, &atlas_uvs);
            }
        }
        f32s(&mut p, &[1.0, 0.5, 0.25, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        p
    }
    fn map(part: &[u8], trailing: usize) -> Vec<u8> {
        map_of(part, &vec![0u8; trailing], 1)
    }
    /// A level of one object "wall", of the object version `version`, whose bytes after its one part are `tail`
    fn map_of(part: &[u8], tail: &[u8], version: u32) -> Vec<u8> {
        let mut b = Vec::new();
        string(&mut b, "BeginMapv4.0");
        u32s(&mut b, 0);
        head(&mut b, 0, "file");
        u32s(&mut b, 1); // materials
        head(&mut b, 0, "mat");
        b.extend([0u8; 61]);
        u32s(&mut b, 2); // textures
        for n in ["a.rsb", "b.rsb"] {
            head(&mut b, 0, "tex");
            b.push(0);
            string(&mut b, n);
            b.extend([0u8; 12]);
        }
        head(&mut b, 0, "geometry");
        u32s(&mut b, 1);
        let mut body = Vec::new();
        head_of(&mut body, 0, 7, version, "inner");
        body.extend([0u8, 0]);
        u32s(&mut body, 3);
        f32s(&mut body, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
        u32s(&mut body, 1);
        body.extend(part);
        body.extend(tail);
        head(&mut b, body.len(), "wall");
        b.extend(body);
        b
    }

    #[test]
    fn a_pob_model_reads_like_a_level_without_the_date() {
        let level = map(&part(1, 0, u32::MAX, 1), 0);
        // "BeginMapv4.0" + date become "BeginPOB", two f32s and "BeginModel"
        let mut pob = Vec::new();
        string(&mut pob, "BeginPOB");
        f32s(&mut pob, &[1.0, 0.5]);
        string(&mut pob, "BeginModel");
        let skip = 4 + 13 + 4;
        pob.extend(&level[skip..]);
        let m = parse_pob(&pob).unwrap();
        assert_eq!(m.textures, ["a.rsb", "b.rsb"]);
        assert_eq!(m.objects[0].parts[0].faces, [[0, 1, 2]]);
        assert!(parse_pob(&level).is_err());
        assert!(parse(&pob).is_err());
    }

    #[test]
    fn a_pob_cut_short_is_an_error_not_a_panic() {
        let level = map(&part(1, 0, u32::MAX, 1), 0);
        let mut pob = Vec::new();
        string(&mut pob, "BeginPOB");
        f32s(&mut pob, &[1.0, 0.5]);
        string(&mut pob, "BeginModel");
        pob.extend(&level[4 + 13 + 4..]);
        for n in 0..pob.len() {
            assert!(parse_pob(&pob[..n]).is_err(), "cut at {n}");
        }
    }

    #[test]
    fn a_textured_part_reads_every_field() {
        let m = parse(&map(&part(1, 0, 1, 2), 0)).unwrap();
        assert_eq!(m.textures, ["a.rsb", "b.rsb"]);
        let o = &m.objects[0];
        assert_eq!(o.name, "wall");
        assert_eq!(o.vertices, [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]);
        let p = &o.parts[0];
        assert_eq!((p.texture, p.detail_texture), (Some(0), None));
        assert_eq!(p.faces, [[0, 1, 2]]);
        assert_eq!(p.texture_faces, [[2, 1, 0]]);
        assert_eq!(p.uvs, [[0., 0.], [1., 0.], [1., 1.]]);
        assert_eq!(p.darkmap, Some(1));
        assert_eq!(p.darkmap_uvs, [[0.25, 0.5], [0.5, 0.75], [0.75, 1.0]]);
        assert_eq!(p.colours, [[1.0, 0.5, 0.25, 1.0], [0.; 4], [1.0; 4]]);
        assert_eq!(p.planes, [[0.0, 0.0, 1.0, 0.0]]);
    }

    #[test]
    fn absent_darkmaps_and_extra_uv_sets_are_handled() {
        for index in [u32::MAX, 2] {
            let m = parse(&map(&part(1, 0, index, 3), 0)).unwrap();
            let p = &m.objects[0].parts[0];
            assert_eq!(p.darkmap, None);
            assert_eq!(p.darkmap_uvs, [[0.25, 0.5], [0.5, 0.75], [0.75, 1.0]]);
            assert_eq!(p.colours[0], [1.0, 0.5, 0.25, 1.0]);
        }
        let m = parse(&map(&part(1, 0, 1, 1), 0)).unwrap();
        let p = &m.objects[0].parts[0];
        assert_eq!(p.darkmap, None);
        assert!(p.darkmap_uvs.is_empty());
    }

    #[test]
    fn the_second_texture_index_is_the_detail_texture_whatever_the_third_byte_says() {
        for byte in [0, 1] {
            let m = parse(&map(&part(2, byte, u32::MAX, 2), 0)).unwrap();
            assert_eq!((m.objects[0].parts[0].texture, m.objects[0].parts[0].detail_texture), (Some(0), Some(1)));
        }
        // the third byte alone does not make a second index: the part's own count says how many there are
        let m = parse(&map(&part(1, 1, u32::MAX, 1), 0)).unwrap();
        assert_eq!((m.objects[0].parts[0].texture, m.objects[0].parts[0].detail_texture), (Some(0), None));
    }

    fn with_object_list(level: &mut Vec<u8>, entries: &[(&str, &str, [f32; 12])]) {
        // an empty section to skip, then the object list
        head(level, 4, "PortalList");
        u32s(level, 0);
        let mut list = Vec::new();
        u32s(&mut list, entries.len() as u32);
        for (name, properties, floats) in entries {
            let mut inner = Vec::new();
            string(&mut inner, properties);
            f32s(&mut inner, floats);
            let mut entry = Vec::new();
            head(&mut entry, inner.len(), name);
            entry.extend(inner);
            head(&mut list, entry.len(), name);
            list.extend(entry);
        }
        head(level, list.len(), "ObjectList");
        level.extend(list);
    }

    #[test]
    fn an_object_list_entry_places_its_object_by_its_own_name_or_its_model_line() {
        let mut level = map(&part(1, 0, u32::MAX, 1), 0);
        // the object is named "wall"
        let turn = [0., -1., 0., 1., 0., 0., 0., 0., 1., 10., 20., 30.];
        let mut slide = [0.; 12];
        slide[0] = 1.;
        slide[4] = 1.;
        slide[8] = 1.;
        slide[9] = 5.;
        with_object_list(&mut level, &[("Wall", "a=b\r\n", turn), ("copy", "x=y\r\nmodel=WALL\r\n", slide), ("nobody", "", slide)]);
        let m = parse(&level).unwrap();
        assert_eq!(m.instances.len(), 2);
        assert_eq!(m.instances[0].position, [10., 20., 30.]);
        // v * rotation + position: (1, 0, 0) lands on the second row, (0, 1, 0) on the first, negated
        assert_eq!(m.instances[0].apply([1., 0., 0.]), [10., 19., 30.]);
        assert_eq!(m.instances[0].apply([0., 1., 0.]), [11., 20., 30.]);
        let placed = m.placed();
        assert_eq!(placed.len(), 2, "an object an entry names is not drawn as well as placed");
        assert!(placed.iter().all(|(o, at)| o.name == "wall" && at.is_some()));
        // without an entry the object is drawn as stored
        let m = parse(&map(&part(1, 0, u32::MAX, 1), 0)).unwrap();
        assert!(m.instances.is_empty());
        assert_eq!(m.placed().len(), 1);
        assert!(m.placed()[0].1.is_none());
    }

    #[test]
    fn a_broken_object_list_gives_no_placements_not_an_error() {
        let mut level = map(&part(1, 0, u32::MAX, 1), 0);
        with_object_list(&mut level, &[("wall", "", [0.; 12])]);
        for cut in 0..40 {
            let m = parse(&level[..level.len() - cut]);
            assert!(m.is_ok(), "cut {cut}");
        }
    }

    /// The collision data of an object of one drawn part: a halo (object versions that have them), four corners, two
    /// planes, and one collision-only mesh of the face `face`
    fn collision(halos: bool, face: [u16; 4]) -> Vec<u8> {
        let mut b = Vec::new();
        if halos {
            u32s(&mut b, 1);
            string(&mut b, "glow");
            f32s(&mut b, &[1., 0., 0., 0., 1., 0., 0., 0., 1., 7., 8., 9.]);
        }
        u32s(&mut b, 4);
        f32s(&mut b, &[0., 0., 5., 1., 0., 5., 0., 1., 5., 1., 1., 5.]);
        u32s(&mut b, 2);
        f32s(&mut b, &[0., 0., 1., -5., 0., 0., -1., 5.]);
        u32s(&mut b, 2); // both meshes
        u32s(&mut b, 1);
        string(&mut b, "NONE");
        u32s(&mut b, 0x12);
        u32s(&mut b, 6);
        u32s(&mut b, 1);
        string(&mut b, "staticfoliage");
        u32s(&mut b, 0x8e);
        u32s(&mut b, u32::MAX);
        u32s(&mut b, 1);
        for i in face {
            b.extend(i.to_le_bytes());
        }
        b
    }

    /// The header of the sections after the object list, which has no version
    fn short(b: &mut Vec<u8>, id: u32, name: &str, body: &[u8]) {
        u32s(b, body.len() as u32);
        u32s(b, id);
        string(b, name);
        b.extend(body);
    }

    fn clip() -> Vec<u8> {
        let mut b = Vec::new();
        for w in [1, 0, 0] {
            u32s(&mut b, w);
        }
        f32s(&mut b, &[9600., 0., 4800.]);
        u32s(&mut b, 0);
        b.extend([1, 1, 3]);
        u32s(&mut b, 1);
        u32s(&mut b, 3);
        u32s(&mut b, 0);
        f32s(&mut b, &[0., 10., 20., 30.]);
        u32s(&mut b, 2);
        for (time, turn) in [(0., [0., 0., 0., 1.]), (9600., [0., 0., 1., 0.])] {
            u32s(&mut b, 4);
            u32s(&mut b, 0);
            f32s(&mut b, &[time, 0., 0., 0.]);
            f32s(&mut b, &turn);
        }
        b
    }

    fn portals() -> Vec<u8> {
        let mut portal = Vec::new();
        u32s(&mut portal, 4);
        f32s(&mut portal, &[0., 0., 0., 1., 0., 0., 1., 0., 2., 0., 0., 2.]);
        u32s(&mut portal, 20);
        u32s(&mut portal, 1);
        portal.push(9);
        let mut b = Vec::new();
        u32s(&mut b, 1);
        head_of(&mut b, portal.len(), 0, 2, "p20_01");
        b.extend(portal);
        b
    }

    fn entries() -> Vec<u8> {
        let mut b = Vec::new();
        u32s(&mut b, 3);
        let still = [0u8; 4]; // no clip
        for (id, name, properties, tail) in [
            (50, "gate<door><wood>", "model=WALL\r\nhitSound = thud.wav\r\n", [clip(), vec![5, 6]].concat()),
            (50, "wall", "", still.to_vec()),
            (47, "pane", "", vec![2, 0, 0, 0, 8]),
        ] {
            let mut inner = Vec::new();
            string(&mut inner, properties);
            f32s(&mut inner, &[0., -1., 0., 1., 0., 0., 0., 0., 1., 10., 20., 30.]);
            inner.extend(tail);
            let mut entry = Vec::new();
            head_of(&mut entry, inner.len(), id, 1, name);
            entry.extend(inner);
            head_of(&mut b, entry.len(), id, 1, name);
            b.extend(entry);
        }
        b
    }

    fn rooms() -> Vec<u8> {
        let mut b = Vec::new();
        u32s(&mut b, 2);
        for (name, floors) in [("1", 0), ("20", 1)] {
            u32s(&mut b, 12);
            string(&mut b, "Version");
            u32s(&mut b, 3);
            string(&mut b, name);
            b.push(0);
            u32s(&mut b, 0);
            u32s(&mut b, floors);
            for _ in 0..floors {
                string(&mut b, "shermanlevel01_1.25ramp");
                u32s(&mut b, 1);
                f32s(&mut b, &[0., 1., 0., -1., 0., 0., 0., 0., 1., 4., 5., 6., -1., -2., -3., 1., 2., 3.]);
                u32s(&mut b, 2);
                f32s(&mut b, &[1.0, 1.5]);
                b.push(0);
            }
            u32s(&mut b, 1);
            f32s(&mut b, &[1.0, 11.5]);
            u32s(&mut b, 0);
            u32s(&mut b, 0);
        }
        b
    }

    fn transitions() -> Vec<u8> {
        let mut b = Vec::new();
        u32s(&mut b, 1);
        string(&mut b, "shermantransition01");
        f32s(&mut b, &[1., 2., 3., 4., 5., 6.]);
        b
    }

    fn planning() -> Vec<u8> {
        let mut b = Vec::new();
        u32s(&mut b, 1);
        f32s(&mut b, &[1.5, 12.5]);
        u32s(&mut b, 2);
        string(&mut b, "1");
        string(&mut b, "20");
        b
    }

    /// A made level with one of each
    fn level_with(tail: &[u8], object_version: u32, portals: &[u8], entries: &[u8], rooms: &[u8]) -> Vec<u8> {
        let mut b = map_of(&part(1, 0, u32::MAX, 1), tail, object_version);
        head(&mut b, portals.len(), "PortalList");
        b.extend(portals);
        head(&mut b, 4, "LightList");
        u32s(&mut b, 0);
        head(&mut b, entries.len(), "ObjectList");
        b.extend(entries);
        short(&mut b, 11, "RoomList", rooms);
        short(&mut b, 34, "TransitionLineList", &transitions());
        short(&mut b, 24, "PlanningLevelList", &planning());
        b
    }
    fn whole_level() -> Vec<u8> {
        level_with(&collision(true, [0, 1, 2, 1]), 8, &portals(), &entries(), &rooms())
    }

    #[test]
    fn a_level_gives_its_portals() {
        let m = parse_level(&whole_level()).unwrap();
        let points = vec![[0., 0., 0.], [1., 0., 0.], [1., 0., 2.], [0., 0., 2.]];
        assert_eq!(m.portals, [Portal4 { name: "p20_01".into(), points, rooms: [20, 1], unknown: 9 }]);
    }

    #[test]
    fn a_level_gives_its_rooms_with_their_floors_and_boxes() {
        let m = parse_level(&whole_level()).unwrap();
        assert_eq!(m.rooms.iter().map(|r| (r.name.as_str(), r.floors.len())).collect::<Vec<_>>(), [("1", 0), ("20", 1)]);
        let room = &m.rooms[1];
        assert_eq!(room.heights, [(1.0, 11.5)]);
        let floor = &room.floors[0];
        assert_eq!((floor.name.as_str(), &floor.numbers[..]), ("shermanlevel01_1.25ramp", &[1.0, 1.5][..]));
        let rotation = [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
        assert_eq!(floor.boxes, [Box4 { rotation, position: [4., 5., 6.], min: [-1., -2., -3.], max: [1., 2., 3.] }]);
    }

    #[test]
    fn a_level_gives_its_transition_lines_and_planning_levels() {
        let m = parse_level(&whole_level()).unwrap();
        assert_eq!(m.transitions, [Transition4 { name: "shermantransition01".into(), ends: [[1., 2., 3.], [4., 5., 6.]] }]);
        assert_eq!(m.planning_levels, [PlanningLevel4 { number: 1.5, height: 12.5, rooms: vec!["1".into(), "20".into()] }]);
    }

    #[test]
    fn a_level_gives_each_objects_collision_data() {
        let m = parse_level(&whole_level()).unwrap();
        assert_eq!(m.collision.len(), m.map.objects.len());
        let c = &m.collision[0];
        assert_eq!(c.halos, [("glow".to_string(), [1., 0., 0., 0., 1., 0., 0., 0., 1., 7., 8., 9.])]);
        assert_eq!(c.vertices.len(), 4);
        assert_eq!(c.planes, [[0., 0., 1., -5.], [0., 0., -1., 5.]]);
        assert_eq!(c.parts, [Surface4 { name: "NONE".into(), flags: 0x12, kind: Some(6) }]);
        let surface = Surface4 { name: "staticfoliage".into(), flags: 0x8e, kind: None };
        assert_eq!(c.meshes, [CollisionMesh4 { surface, faces: vec![[0, 1, 2, 1]] }]);
    }

    #[test]
    fn an_object_older_than_the_halos_has_no_count_of_them() {
        let old = level_with(&collision(false, [0, 1, 2, 1]), 4, &portals(), &entries(), &rooms());
        let m = parse_level(&old).unwrap();
        assert!(m.collision[0].halos.is_empty());
        assert_eq!(m.collision[0].vertices.len(), 4);
    }

    #[test]
    fn a_face_is_named_by_its_mesh_the_drawn_parts_first() {
        let m = parse_level(&whole_level()).unwrap();
        let drawn = Face4 { corners: [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], plane: [0., 0., 1., 0.] };
        let hidden = Face4 { corners: [[0., 0., 5.], [1., 0., 5.], [0., 1., 5.]], plane: [0., 0., -1., 5.] };
        assert_eq!(m.face(0, 0, 0), Some(drawn));
        assert_eq!(m.face(0, 1, 0), Some(hidden));
        for (object, mesh, face) in [(1, 0, 0), (0, 2, 0), (0, 0, 1), (0, 1, 1)] {
            assert_eq!(m.face(object, mesh, face), None);
        }
    }

    #[test]
    fn an_entry_gives_its_tags_properties_and_clip() {
        let m = parse_level(&whole_level()).unwrap();
        assert_eq!(m.entries.len(), 3);
        let gate = &m.entries[0];
        assert_eq!((gate.id, gate.name.as_str(), gate.object), (50, "gate<door><wood>", Some(0)));
        assert_eq!(gate.tags().collect::<Vec<_>>(), ["door", "wood"]);
        assert_eq!((gate.property("Model"), gate.property("hitsound"), gate.property("debris")), (Some("WALL"), Some("thud.wav"), None));
        assert_eq!((gate.rotation[0], gate.position), ([0., -1., 0.], [10., 20., 30.]));
        let clip = gate.clip.as_ref().unwrap();
        assert_eq!((clip.largest, clip.smallest, clip.rate), (9600., 0., 4800.));
        assert_eq!(clip.positions, [(0., [10., 20., 30.])]);
        assert_eq!(clip.rotations, [(0., [0., 0., 0., 1.]), (9600., [0., 0., 1., 0.])]);
        assert_eq!(clip.unknown, ([0, 0, 0], [1, 1, 3]));
        assert_eq!(gate.unknown, [5, 6], "what stands after the clip");
        assert_eq!((m.entries[1].clip.is_none(), m.entries[1].object), (true, Some(0)));
        assert_eq!((m.entries[2].clip.is_none(), &m.entries[2].unknown[..]), (true, &[2, 0, 0, 0, 8][..]), "another sort of entry");
    }

    #[test]
    fn a_level_cut_short_or_with_bytes_over_is_an_error() {
        let mut full = whole_level();
        for n in 0..full.len() {
            assert!(parse_level(&full[..n]).is_err(), "cut at {n}");
        }
        full.push(0);
        assert!(parse_level(&full).is_err());
    }

    #[test]
    fn a_level_with_a_wrong_word_anywhere_never_panics() {
        let full = whole_level();
        for at in 0..full.len() - 3 {
            for word in [u32::MAX, 0x7fff_ffff, 0x0100_0000, 40, 0] {
                let mut bad = full.clone();
                bad[at..at + 4].copy_from_slice(&word.to_le_bytes());
                let _ = parse_level(&bad);
            }
        }
    }

    #[test]
    fn a_section_that_does_not_end_on_its_size_is_an_error() {
        let long = |mut b: Vec<u8>| {
            b.push(0);
            b
        };
        let c = collision(true, [0, 1, 2, 1]);
        for bad in [
            level_with(&long(c.clone()), 8, &portals(), &entries(), &rooms()),
            level_with(&c, 8, &long(portals()), &entries(), &rooms()),
            level_with(&c, 8, &portals(), &long(entries()), &rooms()),
            level_with(&c, 8, &portals(), &entries(), &long(rooms())),
        ] {
            assert!(parse_level(&bad).is_err());
        }
    }

    #[test]
    fn a_collision_face_of_a_missing_corner_or_plane_is_an_error() {
        for face in [[0, 1, 4, 0], [0, 1, 2, 2]] {
            assert!(parse_level(&level_with(&collision(true, face), 8, &portals(), &entries(), &rooms())).is_err(), "{face:?}");
        }
    }

    /// The installs named by RR_LATER_GAME and RR_LATER_GAME2, and every file in them with the ending `ending`
    pub(crate) fn later_files(ending: &str) -> Vec<std::path::PathBuf> {
        let mut dirs: Vec<_> = ["RR_LATER_GAME", "RR_LATER_GAME2"].iter().filter_map(std::env::var_os).map(std::path::PathBuf::from).filter(|d| d.is_dir()).collect();
        if dirs.is_empty() {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
        }
        let mut files = Vec::new();
        while let Some(d) = dirs.pop() {
            for p in std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()) {
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ending)) {
                    files.push(p);
                }
            }
        }
        files.sort();
        files
    }

    /// Counted on the 51 stock maps of Ghost Recon and its two expansions and the 19 of The Sum of All Fears
    #[test]
    fn every_later_engine_level_reads_to_its_last_byte() {
        let (mut portals, mut doors, mut doors_with_clip, mut doors_without_object, mut castles) = (0, 0, 0, 0, 0);
        let files = later_files("map");
        for f in &files {
            let m = read_level(f).unwrap_or_else(|e| panic!("{e:#}"));
            portals += m.portals.len();
            for p in &m.portals {
                assert_eq!(p.points.len(), 4);
                assert!(p.rooms.iter().all(|n| m.rooms.iter().any(|r| r.name == n.to_string())), "{}: {}", f.display(), p.name);
            }
            for l in &m.planning_levels {
                assert!(l.rooms.iter().all(|n| m.rooms.iter().any(|r| r.name == *n)), "{}", f.display());
            }
            for e in m.entries.iter().filter(|e| e.tags().any(|t| t == "door")) {
                doors += 1;
                // Some have no model line and no object of their own name
                doors_without_object += e.object.is_none() as usize;
                let Some(clip) = &e.clip else { continue };
                doors_with_clip += 1;
                assert_eq!(clip.rate, 4800.0);
                if let Some((_, at)) = clip.positions.first() {
                    assert!((0..3).all(|k| (at[k] - e.position[k]).abs() < 0.01), "{}: {}", f.display(), e.name);
                }
            }
            for (o, c) in m.map.objects.iter().zip(&m.collision) {
                for p in &o.parts {
                    for (face, n) in p.faces.iter().zip(&p.planes) {
                        let v = o.vertices[face[0] as usize];
                        // a large level's own coordinates are only this exact
                        let off = n[0] * v[0] + n[1] * v[1] + n[2] * v[2] + n[3];
                        assert!(off.abs() < 0.05, "{}: {} {off}", f.display(), o.name);
                    }
                }
                assert_eq!(c.parts.len(), o.parts.len());
            }
            if f.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mp_castle.map")) {
                castles += 1;
                let boxes: usize = m.rooms.iter().flat_map(|r| &r.floors).map(|l| l.boxes.len()).sum();
                assert_eq!((m.rooms.len(), m.portals.len(), boxes, m.transitions.len(), m.planning_levels.len()), (19, 30, 43, 11, 4));
            }
        }
        eprintln!("levels {}, portals {portals}, doors {doors} ({doors_with_clip} with a clip, {doors_without_object} without an object)", files.len());
        if files.len() == 70 {
            assert_eq!((portals, doors, doors_with_clip, doors_without_object, castles), (1739, 163 + 442, 163 + 442 - 1, 15, 1));
        }
    }

    #[test]
    fn an_object_resumes_at_the_end_of_its_size() {
        let untextured = part(0, 0, u32::MAX, 1);
        assert!(parse(&map(&untextured, 40)).is_ok());
        assert_eq!(parse(&map(&untextured, 0)).unwrap().objects[0].parts[0].texture, None);
    }

    #[test]
    fn a_texture_coordinate_index_past_the_parts_coordinates_is_an_error() {
        let good = part(1, 0, u32::MAX, 1);
        let mut bad = good.clone();
        // The face's corners, then its coordinates'
        let corners: Vec<u8> = [0u16, 1, 2, 2, 1, 0].iter().flat_map(|i| i.to_le_bytes()).collect();
        let at = bad.windows(corners.len()).position(|w| w == corners).unwrap();
        bad[at + 6] = 3;
        assert!(parse(&map(&good, 0)).is_ok());
        assert!(parse(&map(&bad, 0)).is_err());
    }

    #[test]
    fn bad_input_is_an_error() {
        let full = map(&part(1, 0, 1, 2), 0);
        for n in 0..full.len() {
            assert!(parse(&full[..n]).is_err(), "cut at {n}");
        }
        let mut wrong = full.clone();
        wrong[4] = b'X';
        assert!(parse(&wrong).is_err());
    }

    /// Measured on Training: each glass pane's corners, placed, land on the vertices of the window frame
    #[test]
    fn training_glass_panes_land_on_their_window_frames() {
        let Some(root) = std::env::var_os("RR_LATER_GAME").map(std::path::PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let Some(path) = ["Mods/Origmiss/Map/Training/training.map"].iter().map(|p| root.join(p)).find(|p| p.is_file()) else {
            eprintln!("SKIPPED: not the Sum of All Fears install");
            return;
        };
        let m = read(&path).unwrap();
        let placed = m.placed();
        let frame: Vec<[f32; 3]> =
            placed.iter().filter(|(_, at)| at.is_none()).flat_map(|(o, _)| o.vertices.iter().copied()).collect();
        let (mut panes, mut landed) = (0, 0);
        for (o, at) in &placed {
            let Some(at) = at.filter(|_| o.name.contains("glass")) else { continue };
            panes += 1;
            for v in &o.vertices {
                let w = at.apply(*v);
                landed += frame.iter().any(|f| (0..3).all(|k| (f[k] - w[k]).abs() < 0.03)) as usize;
            }
        }
        assert_eq!((panes, landed), (8, 32), "8 panes, 4 corners each");
    }

    /// Every .pob model and every groundcover .qob of an install reads (a few weapon .qob files have another layout, not read)
    #[test]
    fn every_later_engine_model_reads() {
        let Some(root) = std::env::var_os("RR_LATER_GAME").map(std::path::PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let mut dirs = vec![root];
        let (mut read, mut bad) = (0, Vec::new());
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pob"))
                    || p.extension().is_some_and(|x| x.eq_ignore_ascii_case("qob"))
                        && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().contains("groundcover"))
                {
                    match read_model(&p) {
                        Ok(_) => read += 1,
                        Err(error) => bad.push(format!("{error:#}")),
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{read} read, unreadable: {bad:#?}");
    }

    #[test]
    fn every_later_engine_map_reads() {
        let Some(root) = std::env::var_os("RR_LATER_GAME").map(std::path::PathBuf::from).filter(|d| d.is_dir()) else {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        };
        let mut files = Vec::new();
        let mut dirs = vec![root];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                    files.push(p);
                }
            }
        }
        let (mut read, mut bad) = (0, Vec::new());
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            if bytes.get(4..16) != Some(&b"BeginMapv4.0"[..]) {
                continue;
            }
            match parse(&bytes) {
                Ok(m) => {
                    read += 1;
                    for o in &m.objects {
                        for p in &o.parts {
                            assert!(p.faces.iter().flatten().all(|&i| (i as usize) < o.vertices.len()), "{}", f.display());
                            if !p.uvs.is_empty() {
                                assert!(p.texture_faces.iter().flatten().all(|&i| (i as usize) < p.uvs.len()), "{}", f.display());
                            }
                            for t in [p.texture, p.detail_texture, p.darkmap].into_iter().flatten() {
                                assert!(t < m.textures.len(), "{}", f.display());
                            }
                            if p.darkmap.is_some() || !p.darkmap_uvs.is_empty() {
                                assert_eq!(p.darkmap_uvs.len(), p.uvs.len(), "{}", f.display());
                            }
                        }
                    }
                }
                Err(e) => bad.push(format!("{}: {e:#}", f.display())),
            }
        }
        eprintln!("maps read {read}, failed {}", bad.len());
        let mut placed = 0;
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            if let Ok(m) = parse(&bytes) {
                for i in &m.instances {
                    placed += 1;
                    assert!(i.object < m.objects.len());
                    for row in i.rotation {
                        // measured: every matrix row of every entry has length 1
                        let length = row.iter().map(|x| x * x).sum::<f32>().sqrt();
                        assert!((length - 1.0).abs() < 0.01, "{}: row {row:?}", f.display());
                    }
                }
            }
        }
        eprintln!("object placements {placed}");
        assert!(bad.is_empty(), "{bad:#?}");
        assert!(read >= 15, "{read} maps");
    }
}
