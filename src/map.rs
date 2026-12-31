use std::io::{BufReader, Cursor, Read};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use byteorder::{LE, ReadBytesExt};
#[cfg(feature = "get-size")]
use get_size::GetSize;
#[cfg(feature = "serde")]
use serde::{Serialize, Deserialize};

const MAGIC: &[u8] = b"BeginMapv2.1";
const END: &[u8] = b"EndMap";

/// RSE "MAP" format reader that is known to work with Rogue Spear, Urban Ops
/// and Covert Ops maps. Each section of the MAP format is represented with its
/// own structure that knows how to parse itself and its children completely.
///
/// The `Map` type does not represent the on-disk format exactly. Where the
/// on-disk format has list lengths, the in-memory `Map` type uses `Vec<T>` and
/// omits the explicit length.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Map {
    pub header: MapHeader,
    pub materials: Materials,
    pub geometries: Geometries,
    pub portals: Portals,
    pub lights: Lights,
    pub dynamic_objects: DynamicObjects,
    pub rooms: Rooms,
    pub transitions: Transitions,
    pub planning_levels: PlanningLevels,
    /// Where the level was read from: not part of the file
    pub source: crate::level::LevelSource,
}

impl Map {
    pub(crate) fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let header = MapHeader::read(buf).context("MAP Header")?;
        let materials = Materials::read(buf).context("Materials List")?;
        let geometries = Geometries::read(buf).context("Geometry List")?;
        let portals = Portals::read(buf).context("Portal List")?;
        let lights = Lights::read(buf).context("Light List")?;
        let dynamic_objects = DynamicObjects::read(buf)
            .context("Dynamic Object List")?;
        let rooms = Rooms::read(buf).context("Rooms List")?;
        let transitions = Transitions::read(buf).context("Transition List")?;
        let planning_levels = PlanningLevels::read(buf)
            .context("Planning Levels List")?;

        ensure!(buf.read_cstring().context("end")? == END, "missing MAP end");

        Ok(Self {
            header,
            materials,
            geometries,
            portals,
            lights,
            dynamic_objects,
            rooms,
            transitions,
            planning_levels,
            source: Default::default(),
        })
    }
}

/// A standalone object model (`.qob`/`.rob`/`.sob`), such as a weapon: the
/// same material and geometry sections as a MAP, wrapped in
/// `BeginModel`/`EndModel` instead of the MAP header.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Model {
    pub materials: Materials,
    pub geometries: Geometries,
}

/// Read a standalone model file
pub fn read_model(filename: &Path) -> anyhow::Result<Model> {
    read_model_counted(filename).map(|(model, _)| model)
}

/// `read_model`, with the number of bytes at the end of the file that the reader does not use
pub fn read_model_counted(filename: &Path) -> anyhow::Result<(Model, usize)> {
    read_model_parts(filename, false)
}

/// `read_model`, with the collision faces and groups of a `.rob` file's objects as well
pub fn read_model_grouped(filename: &Path) -> anyhow::Result<Model> {
    read_model_parts(filename, true).map(|(model, _)| model)
}

fn read_model_parts(filename: &Path, grouped: bool) -> anyhow::Result<(Model, usize)> {
    let bytes = crate::gamedata::read(filename).context("could not read model file")?;
    let mut buf = Cursor::new(bytes);
    let magic = buf.read_cstring().context("model magic")?;
    ensure!(magic == b"BeginModel", "not a model file: '{}'", String::from_utf8_lossy(&magic));
    let from = buf.position();
    // The `.sob` files (grenades, sensors) keep their colors as whole numbers and their geometry
    // in another layout, so those are read their own way
    if filename.extension().is_some_and(|e| e.eq_ignore_ascii_case("sob")) {
        buf.set_position(from);
        let model = read_sob(&mut buf).context("solid object model")?;
        return Ok((model, buf.get_ref().len().saturating_sub(buf.position() as usize)));
    }
    let materials = Materials::read(&mut buf).context("Materials List")?;
    // A `.rob` object has a second header after its own (RSE-file-formats ROB.bt), then the same
    // vertices and meshes as a `.qob`'s
    let rob = filename.extension().is_some_and(|e| e.eq_ignore_ascii_case("rob"));
    let geometries = Geometries::read_in_model(&mut buf, rob, rob && grouped).context("Geometry List")?;
    let unused = buf.get_ref().len().saturating_sub(buf.position() as usize);
    Ok((Model { materials, geometries }, unused))
}

/// A `.sob` after its `BeginModel`: materials whose colors are three numbers each, and objects
/// with a list of vertices, a list of their normals, uvs and colors, the faces (a corner's vertex
/// and its entry in that list, the face's normal and its material) and meshes this reads past.
fn read_sob(buf: &mut Cursor<Vec<u8>>) -> Result<Model> {
    let (id, _) = section_header(buf).context("material list header")?;
    let n = buf.read_u32::<LE>().context("material count")?;
    let mut materials = Vec::new();
    for i in 0..n {
        let (id, name) = section_header(buf).with_context(|| format!("material {i} header"))?;
        let filename = buf.read_cstring().context("texture filename")?;
        let (opacity, emissive_strength) = (buf.read_f32::<LE>()?, buf.read_f32::<LE>()?);
        let address_mode = match buf.read_u32::<LE>()? {
            0 => TextureAddressMode::Opaque,
            1 => TextureAddressMode::Wrap,
            _ => TextureAddressMode::Clamp,
        };
        let color = |buf: &mut Cursor<Vec<u8>>| -> Result<Color4f> {
            let (r, g, b) = (buf.read_u32::<LE>()?, buf.read_u32::<LE>()?, buf.read_u32::<LE>()?);
            Ok(Color4f { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 })
        };
        let (ambient, diffuse, specular) = (color(buf)?, color(buf)?, color(buf)?);
        let specular_level = buf.read_f32::<LE>()?;
        let two_sided = buf.read_bool()?;
        materials.push(Material { id, filename: latin1_to_utf8(&filename), name, opacity, emissive_strength, address_mode, ambient, diffuse, specular, specular_level, two_sided });
    }
    let materials = Materials { id, materials };

    let (id, _) = section_header(buf).context("geometry list header")?;
    let n = buf.read_u32::<LE>().context("object count")?;
    let mut objects = Vec::new();
    for _ in 0..n {
        let start = buf.position() as usize;
        let size = buf.get_ref().get(start..start + 4).context("object size")?.try_into().map(u32::from_le_bytes).unwrap_or(0) as usize;
        buf.set_position((start + 4) as u64);
        let (oid, name, version) = section_header_short(buf).context("object header")?;
        // An object with a version has a second header, without a name, before its vertices
        if version > 0 {
            buf.set_position(buf.position() + 8);
        }
        let n = buf.read_u32::<LE>().context("vertex count")?;
        let mut vertices = Vec::new();
        for _ in 0..n {
            vertices.push(Vertex::read(buf)?);
        }
        let n = buf.read_u32::<LE>().context("vertex data count")?;
        let mut uv_coords = Vec::new();
        let mut normals = Vec::new();
        for _ in 0..n {
            let (x, y, z) = buf.read_f32_xyz()?;
            let (u, v) = buf.read_f32_xy()?;
            let _unknown = buf.read_f32::<LE>()?;
            buf.set_position(buf.position() + 12);
            normals.push(NormalCoord { x, y, z });
            uv_coords.push(UvCoord { u, v });
        }
        let n = buf.read_u32::<LE>().context("face count")?;
        let mut by_material: std::collections::BTreeMap<u32, Faces> = std::collections::BTreeMap::new();
        for _ in 0..n {
            let mut idx = [0u32; 6];
            for v in &mut idx {
                *v = buf.read_u32::<LE>()?;
            }
            let (nx, ny, nz) = buf.read_f32_xyz()?;
            let _unknown = buf.read_u32::<LE>()?;
            let material = buf.read_i32::<LE>()?.max(0) as u32;
            let f = by_material.entry(material).or_insert_with(|| Faces { normals: Vec::new(), face_indices: Vec::new(), texture_indices: Vec::new() });
            f.normals.push(FaceNormal { x: nx, y: ny, z: nz, distance_origin_to_face: 0.0 });
            f.face_indices.push((idx[0] as u16, idx[1] as u16, idx[2] as u16));
            f.texture_indices.push((idx[3] as u16, idx[4] as u16, idx[5] as u16));
        }
        let object_datas = by_material.into_iter().map(|(material, faces)| ObjectData {
            material,
            faces,
            texture_vertices: TextureVertices { normals: normals.clone(), uv_coords: uv_coords.clone(), face_colors: Vec::new() },
        }).collect();
        // The meshes after the faces are not needed
        buf.set_position((start + 4 + size) as u64);
        objects.push(Object {
            id: oid, object_id: oid, object_name: name.clone(), name, vertices, object_datas,
            collisions: Collisions { vertices: Vec::new(), faces: Vec::new() }, tags: Vec::new(), collision_groups: Vec::new(),
        });
    }
    Ok(Model { materials, geometries: Geometries { id, objects } })
}

// TODO replace or remove
/// Utility function for driving the IO. Should be replaced or moved.
/// How much of the floor plan `inner` (from `Room::footprints`) lies inside `outer`'s
pub fn nested_fraction(inner: &[[f32; 4]], outer: &[[f32; 4]]) -> f32 {
    let (mut inside, mut total) = (0.0, 0.0);
    for r in inner {
        let area = (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
        let best = outer.iter().map(|o| {
            (r[2].min(o[2]) - r[0].max(o[0])).max(0.0) * (r[3].min(o[3]) - r[1].max(o[1])).max(0.0)
        }).fold(0.0, f32::max);
        inside += best;
        total += area;
    }
    if total > 0.0 { inside / total } else { 0.0 }
}

/// The room number an object belongs to, from the start of its name: "204" and
/// "20_doormetal" give 204 and 20, while "glass" gives none.
pub fn object_room(name: &str) -> Option<u32> {
    let digits: String = name.chars().take_while(|c| c.is_ascii_digit()).collect();
    // A few names have a stray space before the underscore ("219 _glassext01" on rm11)
    let rest = name[digits.len()..].trim_start_matches(' ');
    if digits.is_empty() || !(rest.is_empty() || rest.starts_with('_')) {
        return None;
    }
    digits.parse().ok()
}

pub fn read(filename: &Path) -> anyhow::Result<Map> {
    read_counted(filename).map(|(map, _)| map)
}

/// `read`, with the number of bytes at the end of the file that the reader does not use
pub fn read_counted(filename: &Path) -> anyhow::Result<(Map, usize)> {
    let file = crate::gamedata::open(filename).context("could not open MAP file")?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).context("failed to read MAP file")?;
    let mut buf = Cursor::new(buf);
    let mut map = Map::read(&mut buf)?;
    crate::collision::check_extent(map.geometries.objects.iter().flat_map(|o| &o.vertices).map(|v| [v.x, v.y, v.z]))?;
    map.source = crate::level::LevelSource::of(filename);
    for problem in map.problems() {
        eprintln!("warning: {}: {problem}", filename.display());
    }
    crate::smear::repair(&mut map);
    let unused = buf.get_ref().len().saturating_sub(buf.position() as usize);
    Ok((map, unused))
}

impl Map {
    /// What the level's faces and records refer to that is not there, each with where it is: a
    /// face's normal or texture corners missing, a corner past the object's vertices, a glass
    /// record naming no object. The level still loads: a face without its normal takes it from
    /// its corners, one without texture corners is drawn without, one with a corner missing is
    /// left out, and so is a pane without its object; this says so, so that a hole is not a
    /// mystery. Empty for every level the game ships.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for o in &self.geometries.objects {
            for (g, d) in o.object_datas.iter().enumerate() {
                let f = &d.faces;
                let n = f.face_indices.len();
                let at = format!("object {:?}, group {g}", o.name);
                if f.normals.len() != n {
                    out.push(format!("{at}: {} face normals for {n} faces (a face without one takes it from its corners)", f.normals.len()));
                }
                if f.texture_indices.len() != n {
                    out.push(format!("{at}: {} faces' texture corners for {n} faces (a face without them is drawn without)", f.texture_indices.len()));
                }
                let past = |indices: &[(u16, u16, u16)], count: usize| -> Option<(usize, u16, usize)> {
                    let bad = |&(a, b, c): &(u16, u16, u16)| [a, b, c].into_iter().find(|&v| v as usize >= count);
                    let (first, v) = indices.iter().enumerate().find_map(|(i, t)| bad(t).map(|v| (i, v)))?;
                    Some((first, v, indices.iter().filter(|t| bad(t).is_some()).count()))
                };
                if let Some((i, v, many)) = past(&f.face_indices, o.vertices.len()) {
                    out.push(format!("{at}: face {i} uses vertex {v}, past its {} vertices ({many} faces so, left out)", o.vertices.len()));
                }
                let uvs = d.texture_vertices.uv_coords.len();
                if let Some((i, t, many)) = past(&f.texture_indices, uvs) {
                    out.push(format!("{at}: face {i} uses texture corner {t}, past its {uvs} ({many} faces so, drawn without)"));
                }
            }
        }
        for d in &self.dynamic_objects.dynamic_objects {
            if matches!(d.kind, DynamicObjectKind::Glass { .. }) && !self.geometries.objects.iter().any(|o| o.name == d.name) {
                out.push(format!("glass {:?} names no object (the pane is left out)", d.name));
            }
        }
        out
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct MapHeader {
    /// Unix timestamp of when the MAP file was created
    pub timestamp: u32,
}

impl MapHeader {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let magic = buf.read_cstring().context("missing magic")?;
        if magic != MAGIC {
            anyhow::bail!("incorrect magic: '{magic:?}'");
        }

        let timestamp = buf.read_u32::<LE>()
            .context("failed to read file creation timestamp")?;

        Ok(Self { timestamp })
    }
}

/// List of all `Material`s for the level
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Materials {
    pub id: u32,
    pub materials: Vec<Material>,
}

impl Materials {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, _material_list) = section_header(buf)
            .context("material list section header")?;

        let n = buf.read_u32::<LE>().context("missing number of materials")?;
        let mut materials = buf.vec_for(n);
        for i in 0..n {
            materials.push(Material::read(buf)
                .with_context(|| format!("material section header {i}"))?);
        }

        Ok(Self {
            id,
            materials,
        })

    }
}

/// Texture material reference and rendering parameters
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Material {
    pub id: u32,
    pub filename: String,
    pub name: String,
    pub opacity: f32,
    pub emissive_strength: f32,
    pub address_mode: TextureAddressMode,
    pub ambient: Color4f,
    pub diffuse: Color4f,
    pub specular: Color4f,
    pub specular_level: f32,
    pub two_sided: bool,
}

impl Material {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf)
            .context("material section header")?;

        let filename = buf.read_cstring().context("texture filename")?;

        let opacity = buf.read_f32::<LE>().context("opacity")?;
        let emissive_strength = buf.read_f32::<LE>()
            .context("emissive strength")?;

        let address_mode = TextureAddressMode::read(buf)?;

        let ambient = Color4f::read(buf).context("ambient")?;
        let diffuse = Color4f::read(buf).context("diffuse")?;
        let specular = Color4f::read(buf).context("specular")?;
        let specular_level = buf.read_f32::<LE>().context("specular level")?;
        let two_sided = buf.read_bool().context("two sided")?;

        Ok(Self {
            id,
            filename: latin1_to_utf8(&filename),
            name,
            opacity,
            emissive_strength,
            address_mode,
            ambient,
            diffuse,
            specular,
            specular_level,
            two_sided,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub enum TextureAddressMode {
    Opaque,
    Wrap,
    Clamp,
    /// The file's value 2, drawn as the default addressing (`Wrap`)
    Value2,
}

impl TextureAddressMode {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let address_mode = buf.read_u32::<LE>()
            .context("texture address mode")?;
        Ok(match address_mode {
            0 => Self::Opaque,
            1 => Self::Wrap,
            2 => Self::Value2,
            3 => Self::Clamp,
            e => bail!("unknown texture mode address value: {e}"),
        })
    }
}


#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Color4f {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color4f {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let r = buf.read_f32::<LE>().context("red")?;
        let g = buf.read_f32::<LE>().context("green")?;
        let b = buf.read_f32::<LE>().context("blue")?;
        let a = buf.read_f32::<LE>().context("alpha")?;
        Ok(Self { r, g, b, a })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Geometries {
    pub id: u32,
    pub objects: Vec<Object>,
}

impl Geometries {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, _material_list) = section_header(buf)
            .context("geometry list section header")?;

        let n = buf.read_u32::<LE>().context("missing number of objects")?;
        let mut objects = buf.vec_for(n);
        for _ in 0..n {
            objects.push(Object::read(buf)?);
        }

        Ok(Self {
            id,
            objects,
        })
    }
}

impl Geometries {
    fn read_in_model(buf: &mut Cursor<Vec<u8>>, rob: bool, grouped: bool) -> Result<Self> {
        let (id, _name) = section_header(buf)
            .context("geometry list section header")?;

        let n = buf.read_u32::<LE>().context("missing number of objects")?;
        let mut objects = buf.vec_for(n);
        for _ in 0..n {
            objects.push(Object::read_in_model(buf, rob, grouped)?);
        }
        Ok(Self { id, objects })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Object {
    pub id: u32,
    pub name: String,
    pub object_id: u32,
    pub object_name: String,
    pub vertices: Vec<Vertex>,
    // TODO: bad name
    pub object_datas: Vec<ObjectData>,
    /// Vertices and planes of the collision faces that are not drawn
    pub collisions: Collisions,
    /// The collision faces, drawn or not
    pub tags: Vec<Tag>,
    /// The collision faces in groups, each with flags
    pub collision_groups: Vec<CollisionGroup>,
}

impl Object {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf)
            .context("section header")?;

        // Not sure why there are two section headers for Objects
        let (object_id, object_name) = section_header(buf)
            .context("object section header")?;

        Self::read_body(buf, id, name, object_id, object_name)
    }

    /// Objects in standalone model files have a single section header and
    /// no readable collision data after the faces, so only the geometry is
    /// read and the rest of the object is skipped by its size.
    fn read_in_model(buf: &mut Cursor<Vec<u8>>, rob: bool, grouped: bool) -> Result<Self> {
        let start = buf.position() as usize;
        let size = buf.get_ref().get(start..start + 4)
            .context("model object size")?
            .try_into().map(u32::from_le_bytes).unwrap_or(0) as usize;
        let (id, name) = section_header(buf).context("model object section header")?;
        if rob {
            section_header(buf).context("model object's second section header")?;
        }

        let n = buf.read_u32::<LE>().context("vertex count")?;
        let mut vertices = buf.vec_for(n);
        for _ in 0..n {
            vertices.push(Vertex::read(buf)?);
        }

        let n = buf.read_u32::<LE>().context("objects data count")?;
        let mut object_datas = buf.vec_for(n);
        for _ in 0..n {
            object_datas.push(ObjectData::read(buf)?);
        }

        // Asked for only: what reads a model for its looks must not change by them
        let (collisions, tags, collision_groups) = grouped.then(|| Self::read_collisions(buf).ok()).flatten()
            .unwrap_or_else(|| (Collisions { vertices: Vec::new(), faces: Vec::new() }, Vec::new(), Vec::new()));
        buf.set_position((start + 4 + size) as u64);
        Ok(Self {
            id,
            object_id: id,
            object_name: name.clone(),
            name,
            vertices,
            object_datas,
            collisions,
            tags,
            collision_groups,
        })
    }

    /// An object's collision faces and their groups, which follow its meshes
    fn read_collisions(buf: &mut Cursor<Vec<u8>>) -> Result<(Collisions, Vec<Tag>, Vec<CollisionGroup>)> {
        let collisions = Collisions::read(buf)?;

        let n = buf.read_u32::<LE>().context("object tag count")?;
        let mut tags = buf.vec_for(n);
        for _ in 0..n {
            tags.push(Tag::read(buf)?);
        }

        let n = buf.read_u32::<LE>().context("collision group count")?;
        let mut collision_groups = buf.vec_for(n);
        for i in 0..n {
            collision_groups.push(CollisionGroup::read(buf)
                .with_context(|| format!("collision group {i}"))?);
        }

        Ok((collisions, tags, collision_groups))
    }

    fn read_body(
        buf: &mut Cursor<Vec<u8>>,
        id: u32,
        name: String,
        object_id: u32,
        object_name: String,
    ) -> Result<Self> {
        let n = buf.read_u32::<LE>().context("vertex count")?;
        let mut vertices = buf.vec_for(n);
        for _ in 0..n {
            vertices.push(Vertex::read(buf)?);
        }

        let n = buf.read_u32::<LE>().context("objects data count")?;
        let mut object_datas = buf.vec_for(n);
        for _ in 0..n {
            object_datas.push(ObjectData::read(buf)?);
        }

        let (collisions, tags, collision_groups) = Self::read_collisions(buf)?;

        Ok(Self {
            id,
            name,
            object_id,
            object_name,
            vertices,
            object_datas,
            collisions,
            tags,
            collision_groups,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vertex {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x, y, z) = buf.read_f32_xyz()?;
        Ok(Self { x, y, z })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct ObjectData {
    /// The faces' material, as an index into the map's materials
    pub material: u32,
    pub faces: Faces,
    pub texture_vertices: TextureVertices,
}

impl ObjectData {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let material = buf.read_u32::<LE>().context("material")?;
        let faces = Faces::read(buf)?;
        let texture_vertices = TextureVertices::read(buf)?;
        Ok(Self {
            material,
            faces,
            texture_vertices,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Faces {
    pub normals: Vec<FaceNormal>,
    pub face_indices: Vec<(u16, u16, u16)>,
    pub texture_indices: Vec<(u16, u16, u16)>,
}

impl Faces {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let n = buf.read_u32::<LE>().context("face count")?;

        let mut normals = buf.vec_for(n);
        for i in 0..n {
            let normal = FaceNormal::read(buf)
                .with_context(|| format!("face normal {i}"))?;
            normals.push(normal);
        }

        let mut face_indices = buf.vec_for(n);
        for i in 0..n {
            let p1 = buf.read_u16::<LE>()
                .with_context(|| format!("p1 of face index {i}"))?;
            let p2 = buf.read_u16::<LE>()
                .with_context(|| format!("p2 of face index {i}"))?;
            let p3 = buf.read_u16::<LE>()
                .with_context(|| format!("p3 of face index {i}"))?;
            face_indices.push((p1, p2, p3));
        }

        let mut texture_indices = buf.vec_for(n);
        for i in 0..n {
            let p1 = buf.read_u16::<LE>()
                .with_context(|| format!("p1 of face index {i}"))?;
            let p2 = buf.read_u16::<LE>()
                .with_context(|| format!("p2 of face index {i}"))?;
            let p3 = buf.read_u16::<LE>()
                .with_context(|| format!("p3 of face index {i}"))?;
            texture_indices.push((p1, p2, p3))
        }

        Ok(Self {
            normals,
            face_indices,
            texture_indices,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct FaceNormal {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Distance from the origin to the face where sign is normal direction
    pub distance_origin_to_face: f32,
}

impl FaceNormal {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x, y, z) = buf.read_f32_xyz()?;
        let dist = buf.read_f32::<LE>().context("distance origin to face")?;
        Ok(Self { x, y, z, distance_origin_to_face: dist })
    }
}


#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct TextureVertices {
    pub normals: Vec<NormalCoord>,
    pub uv_coords: Vec<UvCoord>,
    pub face_colors: Vec<Color4f>,
}

impl TextureVertices {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let n = buf.read_u32::<LE>().context("vertices count")?;

        let mut normals = buf.vec_for(n);
        for i in 0..n {
            normals.push(NormalCoord::read(buf)
                .with_context(|| format!("normal coordinate {i} of {n}"))?);
        }

        let mut uv_coords = buf.vec_for(n);
        for i in 0..n {
            uv_coords.push(UvCoord::read(buf)
                .with_context(|| format!("UV texture coordinate {i} of {n}"))?);
        }

        let mut face_colors = buf.vec_for(n);
        for i in 0..n {
            face_colors.push(Color4f::read(buf)
                .with_context(|| format!("face color {i} of {n}"))?);
        }

        Ok(Self {
            normals,
            uv_coords,
            face_colors,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct NormalCoord {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl NormalCoord {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x, y, z) = buf.read_f32_xyz()?;
        Ok(Self { x, y, z })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct UvCoord {
    pub u: f32,
    pub v: f32,
}

impl UvCoord {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let u = buf.read_f32::<LE>().context("u")?;
        let v = buf.read_f32::<LE>().context("v")?;
        Ok(Self { u, v })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Collisions {
    pub vertices: Vec<Vertex>,
    pub faces: Vec<FaceNormal>,
}

impl Collisions {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let n = buf.read_u32::<LE>().context("collision vertices count")?;
        let mut vertices = buf.vec_for(n);
        for i in 0..n {
            vertices.push(Vertex::read(buf)
                .with_context(|| format!("collision vertex {i}"))?);
        }

        let n = buf.read_u32::<LE>().context("collision faces count")?;
        let mut faces = buf.vec_for(n);
        for i in 0..n {
            faces.push(FaceNormal::read(buf)
                .with_context(|| format!("collision face normal {i}"))?);
        }

        Ok(Self { vertices, faces })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
/// One collision face. A drawn one is face `face_index_1` of group `coord2.2` of the object's
/// `object_datas`, and `coord1` its corners in the object's vertices. Where `coord2.2` is 0xffff
/// it is not drawn: `coord1` indexes the `collisions` vertices and `face_index_1` its planes.
pub struct Tag {
    pub coord1: (u16, u16, u16),
    pub face_index_1: u16,
    // TODO: coord2.0 runs 0..12; coord2.1 and face_index_2 are 0, or 0xffff where not drawn
    pub coord2: (u16, u16, u16),
    pub face_index_2: u16,
}

impl Tag {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let p11 = buf.read_u16::<LE>().context("coord1 p1")?;
        let p21 = buf.read_u16::<LE>().context("coord1 p2")?;
        let p31 = buf.read_u16::<LE>().context("coord1 p3")?;
        let face_index_1 = buf.read_u16::<LE>().context("face index 1")?;

        let p12 = buf.read_u16::<LE>().context("coord2 p1")?;
        let p22 = buf.read_u16::<LE>().context("coord2 p2")?;
        let p32 = buf.read_u16::<LE>().context("coord2 p3")?;
        let face_index_2 = buf.read_u16::<LE>().context("face index 2")?;

        Ok(Self {
            coord1: (p11, p21, p31),
            face_index_1,
            coord2: (p12, p22, p32),
            face_index_2,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
/// A group of an object's collision faces: "NONE", or a name such as "staticcaptainschair_02"
pub struct CollisionGroup {
    pub name: String,
    /// 2 leaves the group out of the walls (see collision.rs)
    pub flags: u32,
    /// Indices into the object's `tags`
    pub indices: Vec<u16>,
}

impl CollisionGroup {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let name = buf.read_cstring().context("collision group name")?;
        let flags = buf.read_u32::<LE>().context("collision group flags")?;
        let n = buf.read_u32::<LE>().context("collision group indices count")?;
        let mut indices = buf.vec_for(n);
        for _ in 0..n {
            indices.push(buf.read_u16::<LE>()?);
        }
        Ok(Self {
            name: String::from_utf8(name)?,
            flags,
            indices,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Portals {
    pub id: u32,
    pub name: String,
    pub portals: Vec<Portal>,
}

impl Portals {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf).context("portals")?;
        let n = buf.read_u32::<LE>().context("portal count")?;
        let mut portals = buf.vec_for(n);
        for i in 0..n {
            portals.push(Portal::read(buf)
                .with_context(|| format!("portal {i}"))?);
        }
        Ok(Self {
            id,
            name,
            portals,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Portal {
    pub id: u32,
    pub name: String,
    pub coordinates: Vec<Vertex>,
    pub room: u32,
    pub opposite_room: u32,
}

impl Portal {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf).context("portal")?;
        let n = buf.read_u32::<LE>().context("coordinates count")?;
        let mut coordinates = buf.vec_for(n);
        for i in 0..n {
            coordinates.push(Vertex::read(buf)
                .with_context(|| format!("coordinate vertex {i}"))?);
        }
        let room = buf.read_u32::<LE>().context("room")?;
        let opposite_room = buf.read_u32::<LE>().context("opposite room")?;
        Ok(Self {
            id,
            name,
            coordinates,
            room,
            opposite_room,
        })
    }
}

// TODO: light count is zero for every RS map I tested. I think lights are
// in the DMP files for RS.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Lights {
    pub id: u32,
    pub name: String,
    // TODO: 100+ maps across all version=1 games had no light lists. Delete?
    pub light_count: u32,
}

impl Lights {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf).context("lights")?;
        let n = buf.read_u32::<LE>().context("light count")?;
        Ok(Self { id, name, light_count: n })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct DynamicObjects {
    pub id: u32,
    pub name: String,
    pub dynamic_objects: Vec<DynamicObject>,
}

impl DynamicObjects {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (id, name) = section_header(buf)
            .context("dynamic objects section header")?;
        let n = buf.read_u32::<LE>().context("dynamic object count")?;
        let mut dynamic_objects = buf.vec_for(n);
        for i in 0..n {
            dynamic_objects.push(DynamicObject::read(buf)
                .with_context(|| format!("dynamic object {i} of {n}"))?);
        }
        Ok(Self { id, name, dynamic_objects })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct DynamicObject {
    // TODO: if keeping the section header, then make a `SectionHeader` type
    // that holds the version and any additional names.
    pub section_id: u32,
    pub section_name: String,

    // TODO: All strings should be latin1 encoded
    pub name: String,
    pub tm: TransformationMatrix,

    /// The kind of dynamic object this is: television; billboard; smoke, etc.,
    /// with object parameters like sounds, collisions, etc.
    pub kind: DynamicObjectKind,
}

/// Mappings of section header ID to the object type. This list is
/// non-exhaustive at the moment and only used in `DynamicObject`.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Copy, Debug)]
pub enum Id {
    /// An object with dynamic properties, such as televisions
    Dynamic = 14,

    /// An object with an attached animation
    Animation = 15,

    /// A door or automatic door that the player can interact with more than
    /// once.
    RepeatableTouchplate = 16,

    /// Breakable glass
    Glass = 20,

    /// A press-and-release touchplate that drives attached doors
    Touchplate = 25,

    /// Halo
    Halo = 31,

    /// A touchplate record of the Extra Map Pack: the same fields as `Touchplate`
    TouchplateValue33 = 33,

    /// Static world effects like manhole steam and smoke stacks
    StaticEffect = 36,
}

impl std::convert::TryFrom<u32> for Id {
    type Error = anyhow::Error;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Ok(match value {
            x if x == Self::Dynamic as u32 => Self::Dynamic,
            x if x == Self::Animation as u32 => Self::Animation,
            x if x == Self::RepeatableTouchplate as u32 => {
                Self::RepeatableTouchplate
            },
            x if x == Self::Glass as u32 => Self::Glass,
            x if x == Self::Touchplate as u32 => Self::Touchplate,
            x if x == Self::Halo as u32 => Self::Halo,
            x if x == Self::TouchplateValue33 as u32 => Self::TouchplateValue33,
            x if x == Self::StaticEffect as u32 => Self::StaticEffect,
            e => bail!("unhandled id value: {e}"),
        })
    }
}

impl DynamicObject {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (section_id, section_name) = section_header(buf)
            .context("dynamic object section header")?;
        let name = buf.read_cstring().context("name")?;
        let tm = TransformationMatrix::read(buf)
            .context("transformation matrix")?;

        let kind_id = section_id.try_into()?;
        let kind = DynamicObjectKind::read(kind_id, buf)?;

        Ok(Self {
            section_id,
            section_name,
            name: latin1_to_utf8(&name),
            tm,
            kind,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct TransformationMatrix {
    pub x_axis: Vec3f,
    pub y_axis: Vec3f,
    pub z_axis: Vec3f,
    pub position: Vec3f,
}

impl TransformationMatrix {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let x_axis = Vec3f::read(buf).context("transformation matrix x-axis")?;
        let y_axis = Vec3f::read(buf).context("transformation matrix y-axis")?;
        let z_axis = Vec3f::read(buf).context("transformation matrix z-axis")?;
        let position = Vec3f::read(buf)
            .context("transformation matrix position")?;
        Ok(Self { x_axis, y_axis, z_axis, position })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Vec3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3f {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x, y, z) = buf.read_f32_xyz()?;
        Ok(Self { x, y, z })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Vec6f {
    pub x1: f32,
    pub y1: f32,
    pub z1: f32,
    pub x2: f32,
    pub y2: f32,
    pub z2: f32,
}

impl Vec6f {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x1, y1, z1) = buf.read_f32_xyz()?;
        let (x2, y2, z2) = buf.read_f32_xyz()?;
        Ok(Self { x1, y1, z1, x2, y2, z2 })
    }
}

// TODO: I don't think we really have an 8-D vector in the game. Rename this
// once I figure out what a 6-D vector with an additional X+Y is.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Vec8f {
    pub x1: f32,
    pub y1: f32,
    pub z1: f32,
    pub x2: f32,
    pub y2: f32,
    pub z2: f32,
    pub x3: f32,
    pub y3: f32,
}

impl Vec8f {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (x1, y1, z1) = buf.read_f32_xyz()?;
        let (x2, y2, z2) = buf.read_f32_xyz()?;
        let (x3, y3) = buf.read_f32_xy()?;
        Ok(Self { x1, y1, z1, x2, y2, z2, x3, y3 })
    }
}


/// What the record of an object of the map (section 14) holds after its common block: what shows when it breaks,
/// what it throws when destroyed, and the objects tied to it
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct KindDynamicParams {
    pub effects: Vec<EffectEntry>,
    /// The models of the pieces it throws
    pub pieces: Vec<String>,
    /// The least and most a piece is scaled
    pub scale: (f32, f32),
    /// The record's link names
    pub links: Vec<String>,
    /// The objects fixed to it
    pub fixed: Vec<String>,
}

/// Something that starts when an object breaks: its name says what, at a point and along a direction
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug, PartialEq)]
pub struct EffectEntry {
    pub name: String,
    pub at: [f32; 3],
    pub dir: [f32; 3],
}

impl KindDynamicParams {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let n = buf.read_u32::<LE>().context("effect entry count")?;
        let mut effects = buf.vec_for(n);
        for i in 0..n {
            let name = latin1_to_utf8(&buf.read_cstring().with_context(|| format!("effect entry {i} of {n}"))?);
            let (a, b, c) = buf.read_f32_xyz().context("effect entry point")?;
            let (x, y, z) = buf.read_f32_xyz().context("effect entry direction")?;
            effects.push(EffectEntry { name, at: [a, b, c], dir: [x, y, z] });
        }
        let pieces = read_names(buf).context("piece names")?;
        let scale = buf.read_f32_xy().context("piece scale")?;
        let links = read_names(buf).context("link names")?;
        let fixed = read_names(buf).context("fixed object names")?;
        Ok(Self { effects, pieces, scale, links, fixed })
    }
}

/// A count and that many names
fn read_names(buf: &mut Cursor<Vec<u8>>) -> Result<Vec<String>> {
    let n = buf.read_u32::<LE>().context("name count")?;
    let mut names = buf.vec_for(n);
    for i in 0..n {
        names.push(latin1_to_utf8(&buf.read_cstring().with_context(|| format!("name {i} of {n}"))?));
    }
    Ok(names)
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct DynamicObjectKindCommon {
    /// Where the broken model of an object of the map stands, and its name, "NONE" for none
    pub tm: TransformationMatrix,
    pub name: String,
    // TODO: Always zero? zero is documented
    pub unknown1: u32,
    pub sounds: [String; 4],
    // TODO: convert these strings to enums once all variants are known
    pub collision_type_2d: String,
    pub collision_type_3d: String,
    /// What destroying it does ("small explosion", "spark shower", "water spray" and so on)
    pub destruction_action: String,
    /// How tough it is ("light", "medium", "heavy", "extraheavy"; any other word never breaks)
    pub destruction_category: String,
    pub penetration_type: String,
    /// The broken model's loop sound
    pub name2: String,
    /// How tough the broken model is
    pub destruction_category2: String,
}

impl DynamicObjectKindCommon {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let tm = TransformationMatrix::read(buf)
            .context("transformation matrix")?;
        let name = buf.read_cstring().context("name")?;
        let unknown1 = buf.read_u32::<LE>().context("unknown1")?;

        // TODO: clean up this array processing
        let mut sounds = vec![String::new(); 4];
        for (i, sound) in sounds.iter_mut().enumerate() {
            let latin1 = buf.read_cstring()
                .with_context(|| format!("sound {i}"))?;
            *sound = latin1_to_utf8(&latin1);
        }
        let sounds = sounds.try_into().expect("sounds array is 4 elements");

        let collision_type_2d = buf.read_cstring()
            .context("2D collision type")?;
        let collision_type_3d = buf.read_cstring()
            .context("3D collision type")?;
        let destruction_action = buf.read_cstring()
            .context("destruction action")?;
        let destruction_category = buf.read_cstring()
            .context("destruction category")?;
        let penetration_type = buf.read_cstring().context("penetration type")?;
        let name2 = buf.read_cstring().context("name2")?;
        let destruction_category2 = buf.read_cstring()
            .context("destruction category 2")?;

        Ok(Self {
            tm,
            name: latin1_to_utf8(&name),
            unknown1,
            sounds,
            collision_type_2d: latin1_to_utf8(&collision_type_2d),
            collision_type_3d: latin1_to_utf8(&collision_type_3d),
            destruction_action: latin1_to_utf8(&destruction_action),
            destruction_category: latin1_to_utf8(&destruction_category),
            penetration_type: latin1_to_utf8(&penetration_type),
            name2: latin1_to_utf8(&name2),
            destruction_category2: latin1_to_utf8(&destruction_category2),
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub enum DynamicObjectKind {
    /// An object with dynamic properties like a television
    // Dynamic = 14,
    Dynamic {
        // unknown1 is documented as always 0
        common: DynamicObjectKindCommon,
        params: KindDynamicParams,
    },

    /// An object with an attached animation
    // Animation = 15,
    Animation {
        // unknown1 is documented as always 0 or 2
        common: DynamicObjectKindCommon,

        unknown2: u32,
        names: Vec<String>,
        unknown3: [f32; 3],
        unknown4: u32,
        name3: String,
        name4: String,

        // TODO: convert to enum once all variants are known
        animation_type: String,
        direction: Vec3f,
        distance: f32,
        velocity: f32,
    },

    /// A door or automatic door that the player can interact with more than
    /// once.
    // RepeatableTouchplate = 16,
    RepeatableTouchplate {
        // unknown1 is documented as always 0 or 2
        common: DynamicObjectKindCommon,

        unknown1: u32,
        attachments: Vec<String>,
        unknown2: [f32; 3],

        names: Vec<String>,

        // More sounds
        name2: String,
        name3: String,

        // TODO: convert to enum once all variants are known
        animation_type: String,
        direction: Vec3f,
        distance: f32,
        velocity: f32,
    },

    /// Breakable glass
    // Glass = 20,
    Glass {
        name: String,
    },

    /// A press-and-release touchplate that drives attached doors
    // Touchplate = 25,
    Touchplate {
        collision_type_2d: String,
        collision_type_3d: String,

        coordinates: Vec6f,
        attachments: Vec<String>,
    },

    /// Id 33: read like a touchplate but kept apart from `Touchplate`, so nothing acts on it
    // TouchplateValue33 = 33,
    TouchplateValue33 {
        collision_type_2d: String,
        collision_type_3d: String,
        coordinates: Vec6f,
        attachments: Vec<String>,
    },

    /// Halo
    // Halo = 31,
    Halo {
        /// A list of (name, coords) of halos
        halos: Vec<(String, Vec8f)>,
    },

    /// Static world effects like manhole steam and smoke stacks
    // StaticEffect = 36,
    StaticEffect,
}

impl DynamicObjectKind {
    fn read(id: Id, buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let reader = match id {
            Id::Dynamic => Self::dynamic,
            Id::Animation => Self::animation,
            Id::RepeatableTouchplate => Self::repeatable_touchplate,
            Id::Glass => Self::glass,
            Id::Touchplate => Self::touchplate,
            Id::Halo => Self::halo,
            Id::TouchplateValue33 => Self::touchplate_value33,
            Id::StaticEffect => Self::static_effect,
        };
        Ok(reader(buf)?)
    }

    /// An object with dynamic properties like a television
    fn dynamic(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let common = DynamicObjectKindCommon::read(buf)?;
        let params = KindDynamicParams::read(buf)?;
        Ok(Self::Dynamic {
            common,
            params,
        })
    }

    /// An object with an attached animation
    fn animation(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let common = DynamicObjectKindCommon::read(buf)?;

        let unknown2 = buf.read_u32::<LE>().context("unknown2")?;

        let n = buf.read_u32::<LE>().context("name count")?;
        let mut names = buf.vec_for(n);
        for i in 0..n {
            let name = buf.read_cstring()
                .with_context(|| format!("animation name {i}"))?;
            names.push(latin1_to_utf8(&name));
        }

        // TODO: clean up this array processing
        let mut unknown3 = vec![0f32; 3];
        for (i, unknown) in unknown3.iter_mut().enumerate() {
            *unknown = buf.read_f32::<LE>()
                .with_context(|| format!("animation unknown3 {i}"))?;
        }
        let unknown3 = unknown3.try_into()
            .expect("animation unknown3 is 3 elements");

        let unknown4 = buf.read_u32::<LE>().context("animation unknown4")?;
        let name3 = buf.read_cstring().context("animation name3")?;
        let name4 = buf.read_cstring().context("animation name4")?;

        // // TODO: convert to enum once all variants are known
        let animation_type = buf.read_cstring().context("animation type")?;
        let direction = Vec3f::read(buf).context("animation direction")?;
        let distance = buf.read_f32::<LE>().context("animation distance")?;
        let velocity = buf.read_f32::<LE>().context("animation velocity")?;

        Ok(Self::Animation {
            common,
            unknown2,
            names,
            unknown3,
            unknown4,
            name3: latin1_to_utf8(&name3),
            name4: latin1_to_utf8(&name4),
            animation_type: latin1_to_utf8(&animation_type),
            direction,
            distance,
            velocity,
        })
    }

    /// A door or automatic door that the player can interact with more than
    /// once. These often have the name "ADT" in MAPs. I think that stands for
    /// "Automatic Door Touchplate".
    fn repeatable_touchplate(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let common = DynamicObjectKindCommon::read(buf)?;
        let unknown1 = buf.read_u32::<LE>().context("ADT unknown1")?;
        let n = buf.read_u32::<LE>().context("ADT attachment count")?;
        let mut attachments = buf.vec_for(n);
        for i in 0..n {
            let attachment = buf.read_cstring()
                .with_context(|| format!("ADT attachment {i}"))?;
            attachments.push(latin1_to_utf8(&attachment));
        }

        // TODO: clean up this array processing
        let mut unknown2 = vec![0f32; 3];
        for (i, unknown) in unknown2.iter_mut().enumerate() {
            *unknown = buf.read_f32::<LE>()
                .with_context(|| format!("ADT unknown2 {i}"))?;
        }
        let unknown2 = unknown2.try_into()
            .expect("ADT unknown2 is 3 elements");

        let n = buf.read_u32::<LE>().context("name count")?;
        let mut names = buf.vec_for(n);
        for i in 0..n {
            let name = buf.read_cstring()
                .with_context(|| format!("ADT name {i}"))?;
            names.push(latin1_to_utf8(&name));
        }

        let name2 = latin1_to_utf8(&buf.read_cstring().context("ADT name2")?);
        let name3 = latin1_to_utf8(&buf.read_cstring().context("ADT name3")?);

        // TODO: convert to enum once all variants are known
        let animation_type = latin1_to_utf8(&buf.read_cstring()
            .context("animation type")?);
        let direction = Vec3f::read(buf).context("animation direction")?;
        let distance = buf.read_f32::<LE>().context("animation distance")?;
        let velocity = buf.read_f32::<LE>().context("animation velocity")?;

        Ok(Self::RepeatableTouchplate {
            common,
            unknown1,
            attachments,
            unknown2,
            names,
            name2,
            name3,
            animation_type,
            direction,
            distance,
            velocity,
        })
    }

    /// Breakable glass
    fn glass(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let name = buf.read_cstring()?;
        Ok(Self::Glass { name: String::from_utf8(name)? })
    }

    /// A press-and-release touchplate that drives attached doors
    fn touchplate(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let collision_type_2d = latin1_to_utf8(&buf.read_cstring()
            .context("touchplate 2D collision type")?);
        let collision_type_3d = latin1_to_utf8(&buf.read_cstring()
            .context("touchplate 3D collision type")?);

        let coordinates = Vec6f::read(buf)
            .context("touchplate coordinates")?;

        let n = buf.read_u32::<LE>()
            .context("touchplate attachment count")?;
        let mut attachments = buf.vec_for(n);
        for i in 0..n {
            let cstring = buf.read_cstring().with_context(|| {
                format!("touchplate attachment name {i} of {n}")
            })?;
            attachments.push(latin1_to_utf8(&cstring));
        }

        Ok(Self::Touchplate {
            collision_type_2d,
            collision_type_3d,
            coordinates,
            attachments,
        })
    }

    /// Id 33 holds the fields of a touchplate, read the same way
    fn touchplate_value33(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let Self::Touchplate { collision_type_2d, collision_type_3d, coordinates, attachments } = Self::touchplate(buf)? else {
            unreachable!("touchplate reads a touchplate")
        };
        Ok(Self::TouchplateValue33 { collision_type_2d, collision_type_3d, coordinates, attachments })
    }

    /// Halo
    fn halo(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let count = buf.read_u32::<LE>().context("halo count")?;
        let mut halos = buf.vec_for(count);
        for i in 0..count {
            let name = latin1_to_utf8(&buf.read_cstring().with_context(|| {
                format!("halo name {i} of {count}")
            })?);
            let vec = Vec8f::read(buf)
                .with_context(|| format!("halo vec {i} of {count}"))?;
            halos.push((name, vec));
        }
        Ok(Self::Halo { halos })
    }

    /// Static world effects like manhole steam and smoke stacks: all of the record is what every object's has
    /// (its name, a text the game does not use, its turn and place), read before this
    fn static_effect(_buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        Ok(Self::StaticEffect)
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Rooms {
    pub section_id: u32,
    pub section_name: String,
    pub rooms: Vec<Room>,
}

impl Rooms {
    /// The rooms the point is well inside, as indices into `rooms`: in a level volume
    /// at least `fraction` of its narrowest width (up to `max`) from every wall.
    /// Volumes overlap their neighbors by a wall's thickness, so the edge of a volume
    /// does not make a room the player's.
    pub fn well_inside(&self, p: [f32; 3], fraction: f32, max: f32) -> Vec<usize> {
        (0..self.rooms.len()).filter(|&i| {
            self.rooms[i].sherman_levels.iter().flat_map(|l| &l.tm_with_aabb)
                .any(|b| b.depth(p).is_some_and(|d| d >= (b.narrowest() * fraction).min(max)))
        }).collect()
    }

    /// Every room with a volume the segment from `a` to `b` passes through, as indices into `rooms`
    pub fn crossing(&self, a: [f32; 3], b: [f32; 3]) -> Vec<usize> {
        (0..self.rooms.len()).filter(|&i| {
            self.rooms[i].sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).any(|v| v.crossed(a, b))
        }).collect()
    }

    /// The names of the floor sections (the rooms' levels) whose volumes hold the point, in the rooms
    /// that hold it. The original names a floor this way to tell a stair from a flat floor when a body
    /// falls.
    pub fn section_names(&self, p: [f32; 3]) -> Vec<&str> {
        self.rooms.iter().flat_map(|r| &r.sherman_levels)
            .filter(|l| l.tm_with_aabb.iter().any(|b| b.measure(p).0 == 0.0))
            .map(|l| l.name.as_str()).collect()
    }

    /// `section_names`, but only over the floor sections of the rooms numbered `rooms` (the rooms
    /// whose floor someone stands on): the original reads a fallen body's floor among the sections
    /// of its own room alone, and its room is the one that owns the floor under its feet
    pub fn section_names_in(&self, rooms: &[u32], p: [f32; 3]) -> Vec<&str> {
        self.rooms.iter().filter(|r| r.section_name.parse::<u32>().is_ok_and(|n| rooms.contains(&n)))
            .flat_map(|r| &r.sherman_levels)
            .filter(|l| l.tm_with_aabb.iter().any(|b| b.measure(p).0 == 0.0))
            .map(|l| l.name.as_str()).collect()
    }

    /// Every room with a volume that contains the point, as indices into `rooms`
    pub fn containing(&self, p: [f32; 3]) -> Vec<usize> {
        (0..self.rooms.len()).filter(|&i| {
            self.rooms[i].sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).any(|b| b.measure(p).0 == 0.0)
        }).collect()
    }

    /// The one room a map-space point belongs to, as an index into `rooms`.
    ///
    /// Room volumes overlap (a hull around a cabin, a floor slab under the next level), so
    /// a point is often inside several. The smallest volume wins: a cabin beats the
    /// exterior that encloses it. A point in no volume goes to the nearest room within
    /// `NEAREST_RANGE` units, which covers standing on a ramp or stair that the boxes
    /// do not quite reach.
    ///
    /// `prev` is the room the point was in a moment ago. Among rooms the point is only
    /// near, it gets a head start, so walking along a wall does not flip between rooms.
    pub fn locate(&self, p: [f32; 3], prev: Option<usize>) -> Option<usize> {
        const NEAREST_RANGE: f32 = 150.0;
        const PREV_BONUS: f32 = 40.0;
        let mut inside: Option<(usize, f32)> = None;
        let mut nearest: Option<(usize, f32)> = None;
        for (i, room) in self.rooms.iter().enumerate() {
            for b in room.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb) {
                let (outside, volume) = b.measure(p);
                if outside == 0.0 {
                    if inside.is_none_or(|(_, v)| volume < v) {
                        inside = Some((i, volume));
                    }
                } else {
                    let score = outside - if prev == Some(i) { PREV_BONUS } else { 0.0 };
                    if nearest.is_none_or(|(_, d)| score < d) {
                        nearest = Some((i, score));
                    }
                }
            }
        }
        inside.map(|(i, _)| i).or(nearest.filter(|&(_, d)| d <= NEAREST_RANGE).map(|(i, _)| i))
    }

    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (section_id, section_name) = section_header(buf)
            .context("room list")?;

        let n = buf.read_u32::<LE>().context("room count")?;
        let mut rooms = buf.vec_for(n);
        for i in 0..n {
            rooms.push(Room::read(buf).with_context(|| format!("room {i}"))?);
        }

        Ok(Self { section_id, section_name, rooms })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Room {
    pub section_id: u32,
    pub section_name: String,

    pub flash_space: FlashSpace,
    /// Read by the original's damage code. The mission's RoomFlags bit 0x10 also sets it.
    pub unknown_flag: u8,
    /// Where rain or snow starts, as the min and max corners of a flat rectangle. Where there
    /// is none, the original works one out from the levels.
    pub weather_bounds: Option<[Vec3f; 2]>,

    pub sherman_levels: Vec<ShermanLevel>,

    /// The planning levels the room is on, as (level number, floor height)
    pub floors: Vec<(f32, f32)>,
    /// The planning levels (their numbers, as the bits of a float) whose 3D view leaves the room out.
    /// Empty in every RS map; three rooms of BT03, BT05 and BT06 have some
    pub unknown_list: Vec<u32>,
}

/// How a flashbang going off in a room affects those in it, from the original's flash code
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlashSpace {
    /// Only those facing it, as outdoors
    Open,
    /// Those within its range even facing away, as indoors or between high walls
    Enclosed,
    /// Everyone in the room, as in a tight entryway
    Small,
}

impl Room {
    /// The floor plan of each level volume as (min x, min z, max x, max z) in map space
    pub fn footprints(&self) -> Vec<[f32; 4]> {
        self.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).map(|b| {
            let (o, a) = (&b.tm.position, &b.aabb);
            let mut f = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for corner in 0..8 {
                let local = [
                    if corner & 1 == 0 { a[0] } else { a[3] },
                    if corner & 2 == 0 { a[1] } else { a[4] },
                    if corner & 4 == 0 { a[2] } else { a[5] },
                ];
                let (x, y, z) = (&b.tm.x_axis, &b.tm.y_axis, &b.tm.z_axis);
                let wx = o.x + x.x * local[0] + y.x * local[1] + z.x * local[2];
                let wz = o.z + x.z * local[0] + y.z * local[1] + z.z * local[2];
                f = [f[0].min(wx), f[1].min(wz), f[2].max(wx), f[3].max(wz)];
            }
            f
        }).collect()
    }

    /// The box (min, max) round all of the room's level volumes, in map space
    pub fn volume_bounds(&self) -> Option<[[f32; 3]; 2]> {
        let mut out: Option<[[f32; 3]; 2]> = None;
        for b in self.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb) {
            let (o, a) = (&b.tm.position, &b.aabb);
            for corner in 0..8 {
                let local = [
                    if corner & 1 == 0 { a[0] } else { a[3] },
                    if corner & 2 == 0 { a[1] } else { a[4] },
                    if corner & 4 == 0 { a[2] } else { a[5] },
                ];
                let (x, y, z) = (&b.tm.x_axis, &b.tm.y_axis, &b.tm.z_axis);
                let p = [
                    o.x + x.x * local[0] + y.x * local[1] + z.x * local[2],
                    o.y + x.y * local[0] + y.y * local[1] + z.y * local[2],
                    o.z + x.z * local[0] + y.z * local[1] + z.z * local[2],
                ];
                let [lo, hi] = out.get_or_insert([p, p]);
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        out
    }

    /// How much of this room's floor plan lies inside `outer`'s: 1.0 for a stairwell
    /// standing wholly inside a hall, near 0 for rooms that merely touch or share a wall.
    pub fn nested_in(&self, outer: &Room) -> f32 {
        nested_fraction(&self.footprints(), &outer.footprints())
    }

    /// Whether a map-space point is inside one of the room's level volumes.
    ///
    /// Each level is a box (an AABB placed at the level's transform position).
    /// Many levels are thin floor slabs, so `y_slack` widens the box vertically;
    /// pass something near the player's body height.
    pub fn contains(&self, p: [f32; 3], y_slack: f32) -> bool {
        self.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).any(|b| {
            // Into the box's local space: the transform axes are orthonormal
            let o = &b.tm.position;
            let d = [p[0] - o.x, p[1] - o.y, p[2] - o.z];
            let dot = |v: &Vec3f| d[0] * v.x + d[1] * v.y + d[2] * v.z;
            let l = [dot(&b.tm.x_axis), dot(&b.tm.y_axis), dot(&b.tm.z_axis)];
            let a = &b.aabb;
            l[0] >= a[0] && l[0] <= a[3]
                && l[1] >= a[1] - y_slack && l[1] <= a[4] + y_slack
                && l[2] >= a[2] && l[2] <= a[5]
        })
    }

    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (section_id, section_name, version) = section_header_short(buf)
            .context("room section header short")?;

        // A small room is only marked as such when it is not enclosed
        let flash_space = match buf.read_u8().context("room enclosed")? {
            0 => match buf.read_u8().context("room small")? {
                0 => FlashSpace::Open,
                1 => FlashSpace::Small,
                e => bail!("unknown room small value: {e}"),
            },
            1 => FlashSpace::Enclosed,
            e => bail!("unknown room enclosed value: {e}"),
        };
        let unknown_flag = buf.read_u8().context("room unknown flag")?;

        let mut weather_bounds = None;
        if version > 1 && buf.read_u8().context("room has weather bounds")? != 0 {
            let min = Vec3f::read(buf).context("room weather bounds min")?;
            let max = Vec3f::read(buf).context("room weather bounds max")?;
            weather_bounds = Some([min, max]);
        }

        let n = buf.read_u32::<LE>().context("room level count")?;
        let mut levels = buf.vec_for(n);
        for i in 0..n {
            levels.push(ShermanLevel::read(buf).with_context(|| {
                format!("room sherman level {i} of {n}")
            })?);
        }

        let n = buf.read_u32::<LE>().context("room floor count")?;
        let mut floors = buf.vec_for(n);
        for i in 0..n {
            let floor = || format!("room floor {i} of {n}");
            let number = buf.read_f32::<LE>().context("number").with_context(floor)?;
            let height = buf.read_f32::<LE>().context("height").with_context(floor)?;
            floors.push((number, height));
        }

        let n = buf.read_u32::<LE>().context("room unknown count")?;
        let mut unknown_list = buf.vec_for(n);
        for i in 0..n {
            unknown_list.push(buf.read_u32::<LE>().with_context(|| format!("room unknown {i}"))?);
        }

        Ok(Self {
            section_id,
            section_name,
            flash_space,
            unknown_flag,
            weather_bounds,
            sherman_levels: levels,
            floors,
            unknown_list,
        })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct ShermanLevel {
    pub name: String,
    pub tm_with_aabb: Vec<TransformationWithAABB>,
    /// The planning level numbers the level is on: a ramp from 0.5 to 1 is on both
    pub floors: Vec<f32>,
}

impl ShermanLevel {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let name = latin1_to_utf8(&buf.read_cstring().context("level name")?);

        let n = buf.read_u32::<LE>().context("level TM + AABB count")?;
        let mut tm_with_aabb = buf.vec_for(n);
        for i in 0..n {
            let tm = TransformationWithAABB::read(buf).with_context(|| {
                format!("level TM + AABBB {i}")
            })?;
            tm_with_aabb.push(tm);
        }

        let n = buf.read_u32::<LE>().context("level floor count")?;
        let mut floors = buf.vec_for(n);
        for i in 0..n {
            floors.push(buf.read_f32::<LE>().with_context(|| format!("level floor {i}"))?);
        }

        // The original reads a model next where this is set. No RS map has one.
        ensure!(buf.read_u8().context("level has model")? == 0, "a level with a model, which is not read");

        Ok(Self { name, tm_with_aabb, floors })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct TransformationWithAABB {
    pub tm: TransformationMatrix,
    pub aabb: [f32; 6],
}

impl TransformationWithAABB {
    /// How far inside the box a map-space point is, sideways: the distance to the nearest
    /// side wall, or None when the point is outside (height included) or it has no depth.
    pub fn depth(&self, p: [f32; 3]) -> Option<f32> {
        let o = &self.tm.position;
        let d = [p[0] - o.x, p[1] - o.y, p[2] - o.z];
        let dot = |v: &Vec3f| d[0] * v.x + d[1] * v.y + d[2] * v.z;
        let l = [dot(&self.tm.x_axis), dot(&self.tm.y_axis), dot(&self.tm.z_axis)];
        let a = &self.aabb;
        if l[1] < a[1] || l[1] > a[4] {
            return None;
        }
        let depth = (l[0] - a[0]).min(a[3] - l[0]).min(l[2] - a[2]).min(a[5] - l[2]);
        (depth >= 0.0).then_some(depth)
    }

    /// Whether the segment from `a` to `b` (map space) passes through the box
    pub fn crossed(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        self.crossed_up_to(a, b, None)
    }

    /// As `crossed`, with the box reaching from map height `heights[0]` to `heights[1]` as well
    /// when it stands upright: a room's volume is often a thin slab on its floor, under the walls
    /// that stand on it. Standing a volume up so is our rule for the line tests, not the original's
    /// (not known).
    pub fn crossed_up_to(&self, a: [f32; 3], b: [f32; 3], heights: Option<[f32; 2]>) -> bool {
        let o = &self.tm.position;
        let aabb = self.reaching(heights);
        let local = |p: [f32; 3]| {
            let d = [p[0] - o.x, p[1] - o.y, p[2] - o.z];
            let dot = |v: &Vec3f| d[0] * v.x + d[1] * v.y + d[2] * v.z;
            [dot(&self.tm.x_axis), dot(&self.tm.y_axis), dot(&self.tm.z_axis)]
        };
        let (p, q) = (local(a), local(b));
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for i in 0..3 {
            let d = q[i] - p[i];
            let (lo, hi) = (aabb[i], aabb[i + 3]);
            if d.abs() < 1e-9 {
                if p[i] < lo || p[i] > hi {
                    return false;
                }
                continue;
            }
            let (mut u, mut w) = ((lo - p[i]) / d, (hi - p[i]) / d);
            if u > w {
                std::mem::swap(&mut u, &mut w);
            }
            t0 = t0.max(u);
            t1 = t1.min(w);
            if t0 > t1 {
                return false;
            }
        }
        true
    }

    /// The box's sides with it stood up to `heights`, as `crossed_up_to` has it
    fn reaching(&self, heights: Option<[f32; 2]>) -> [f32; 6] {
        let mut aabb = self.aabb;
        if let Some([low, high]) = heights.filter(|_| self.tm.y_axis.y.abs() > 0.99) {
            let flip = self.tm.y_axis.y.signum();
            let (l, h) = ((low - self.tm.position.y) * flip, (high - self.tm.position.y) * flip);
            aabb[1] = aabb[1].min(l.min(h));
            aabb[4] = aabb[4].max(l.max(h));
        }
        aabb
    }

    /// Whether the box's axes are at right angles and one unit long, so that the box lies within `bounds`
    pub(crate) fn square(&self) -> bool {
        let axes = [&self.tm.x_axis, &self.tm.y_axis, &self.tm.z_axis];
        let dot = |a: &Vec3f, b: &Vec3f| a.x * b.x + a.y * b.y + a.z * b.z;
        (0..3).all(|i| (0..3).all(|k| (dot(axes[i], axes[k]) - (i == k) as u8 as f32).abs() < 1e-4))
    }

    /// The smaller of the box's two sideways sizes
    pub fn narrowest(&self) -> f32 {
        (self.aabb[3] - self.aabb[0]).min(self.aabb[5] - self.aabb[2])
    }

    /// How far a map-space point is outside the box (0 when inside) and the box's volume.
    /// How far outside the box a map-space point is (0 inside)
    pub fn outside(&self, p: [f32; 3]) -> f32 {
        self.measure(p).0
    }

    /// The box in map space, as (min x, y, z, max x, y, z) around its corners
    pub fn bounds(&self) -> [f32; 6] {
        self.bounds_up_to(None)
    }

    /// `bounds` of the box as `crossed_up_to` takes it with `heights`
    pub(crate) fn bounds_up_to(&self, heights: Option<[f32; 2]>) -> [f32; 6] {
        let (o, a) = (&self.tm.position, &self.reaching(heights));
        let (x, y, z) = (&self.tm.x_axis, &self.tm.y_axis, &self.tm.z_axis);
        let mut b = [f32::MAX, f32::MAX, f32::MAX, f32::MIN, f32::MIN, f32::MIN];
        for corner in 0..8 {
            let l = [
                if corner & 1 == 0 { a[0] } else { a[3] },
                if corner & 2 == 0 { a[1] } else { a[4] },
                if corner & 4 == 0 { a[2] } else { a[5] },
            ];
            let w = [
                o.x + x.x * l[0] + y.x * l[1] + z.x * l[2],
                o.y + x.y * l[0] + y.y * l[1] + z.y * l[2],
                o.z + x.z * l[0] + y.z * l[1] + z.z * l[2],
            ];
            for i in 0..3 {
                b[i] = b[i].min(w[i]);
                b[i + 3] = b[i + 3].max(w[i]);
            }
        }
        b
    }

    pub(crate) fn measure(&self, p: [f32; 3]) -> (f32, f32) {
        // Into the box's local space: the transform axes are orthonormal
        let o = &self.tm.position;
        let d = [p[0] - o.x, p[1] - o.y, p[2] - o.z];
        let dot = |v: &Vec3f| d[0] * v.x + d[1] * v.y + d[2] * v.z;
        let l = [dot(&self.tm.x_axis), dot(&self.tm.y_axis), dot(&self.tm.z_axis)];
        let a = &self.aabb;
        let mut out2 = 0.0;
        for i in 0..3 {
            let past = (a[i] - l[i]).max(l[i] - a[i + 3]).max(0.0);
            out2 += past * past;
        }
        (out2.sqrt(), (a[3] - a[0]) * (a[4] - a[1]) * (a[5] - a[2]))
    }

    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let tm = TransformationMatrix::read(buf).context("TM + AABB")?;
        let mut aabb = [0f32; 6];
        for (i, side) in aabb.iter_mut().enumerate() {
            *side = buf.read_f32::<LE>().with_context(|| {
                format!("level TM + AABB side {i}")
            })?;
        }
        Ok(Self { tm, aabb })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Transitions {
    pub section_id: u32,
    pub section_name: String,
    pub transitions: Vec<Transition>,
}

impl Transitions {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (section_id, section_name) = section_header(buf)
            .context("transitions")?;

        let n = buf.read_u32::<LE>().context("transitions count")?;
        let mut transitions = buf.vec_for(n);
        for i in 0..n {
            transitions.push(Transition::read(buf).with_context(|| {
                format!("transition {i} of {n}")
            })?);
        }

        Ok(Self { section_id, section_name, transitions })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct Transition {
    pub name: String,
    pub coords: TransitionCoords,
}

impl Transition {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let name = latin1_to_utf8(&buf.read_cstring().context("transition")?);
        let coords = TransitionCoords::read(buf)?;
        Ok(Self { name, coords })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct TransitionCoords {
    pub p1: Vec3f,
    pub p2: Vec3f,
}

impl TransitionCoords {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let p1 = Vec3f::read(buf).context("transition coords P1")?;
        let p2 = Vec3f::read(buf).context("transition coords P2")?;
        Ok(Self { p1, p2 })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct PlanningLevels {
    pub section_id: u32,
    pub section_name: String,
    pub levels: Vec<PlanningLevel>,
}

impl PlanningLevels {
    /// The floor a body standing at height `y` is on: the highest one whose floor is at
    /// or below that, allowing a little for stairs and for standing on a step. None for a
    /// map with no floors listed.
    pub fn level_at(&self, y: f32) -> Option<&PlanningLevel> {
        self.level_index_at(y).map(|i| &self.levels[i])
    }

    /// Like `level_at`, as an index into `levels`
    pub fn level_index_at(&self, y: f32) -> Option<usize> {
        const STEP: f32 = 60.0;
        let by_height = |a: &(usize, &PlanningLevel), b: &(usize, &PlanningLevel)| a.1.floor_height.total_cmp(&b.1.floor_height);
        self.levels.iter().enumerate()
            .filter(|(_, l)| l.floor_height <= y + STEP)
            .max_by(by_height)
            .or_else(|| self.levels.iter().enumerate().min_by(by_height))
            .map(|(i, _)| i)
    }

    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let (section_id, section_name) = section_header(buf)
            .context("planning levels")?;
        let n = buf.read_u32::<LE>().context("planning levels count")?;
        let mut levels = buf.vec_for(n);
        for i in 0..n {
            levels.push(PlanningLevel::read(buf).with_context(|| {
                format!("planning level {i} of {n}")
            })?);
        }
        Ok(Self { section_id, section_name, levels })
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "get-size", derive(GetSize))]
#[derive(Clone, Debug)]
pub struct PlanningLevel {
    pub level_number: f32,
    pub floor_height: f32,
    pub room_names: Vec<String>,
}

impl PlanningLevel {
    fn read(buf: &mut Cursor<Vec<u8>>) -> Result<Self> {
        let level_number = buf.read_f32::<LE>()
            .context("planning level number")?;
        let floor_height = buf.read_f32::<LE>()
            .context("planning level floor height")?;

        let n = buf.read_u32::<LE>().context("planning level room count")?;
        let mut room_names = buf.vec_for(n);
        for i in 0..n {
            let room_name = latin1_to_utf8(&buf.read_cstring().with_context(|| {
                format!("planning level room name {i} of {n}")
            })?);
            room_names.push(room_name);
        }

        Ok(Self { level_number, floor_height, room_names })
    }
}

/// Read and parse a section header that precedes the section data. Discards the
/// section size in bytes and name. The total size isn't used in our reader
/// implementation and the section name is encoded in the return type.
fn section_header(buf: &mut Cursor<Vec<u8>>) -> Result<(u32, String)> {
    let _section_size = buf.read_u32::<LE>()
        .context("failed to read section size")?;
    let (id, name, _version) = section_header_short(buf)?;
    Ok((id, name))
}

/// Read the id, the non-Version name, and the version (0 where there is none)
fn section_header_short(buf: &mut Cursor<Vec<u8>>) -> Result<(u32, String, u32)> {
    let id = buf.read_u32::<LE>()
        .context("failed to read material id")?;

    // Read a name and if the value is "Version" then we need to read an
    // additional name, which is the in-game map texture short name. This
    // appears to be a convention.
    let mut name = buf.read_cstring().context("section header name")?;
    let mut version = 0;
    if name == b"Version" {
        version = buf.read_u32::<LE>().context("version number")?;
        name = buf.read_cstring().context("texture short name")?;
    }

    Ok((id, latin1_to_utf8(&name), version))
}

/// Read primitive data types that are common in the MAP format
trait ReadMapBytes: ReadBytesExt {
    fn vec_for<U>(&self, n: u32) -> Vec<U>;
    fn read_cstring(&mut self) -> Result<Vec<u8>>;
    fn read_bool(&mut self) -> Result<bool>;
    fn read_f32_xy(&mut self) -> Result<(f32, f32)>;
    fn read_f32_xyz(&mut self) -> Result<(f32, f32, f32)>;
}

impl<T> ReadMapBytes for Cursor<T>
where
    T: AsRef<[u8]>
{
    fn vec_for<U>(&self, n: u32) -> Vec<U> {
        let left = (self.get_ref().as_ref().len() as u64).saturating_sub(self.position()) as usize;
        Vec::with_capacity((n as usize).min(left / std::mem::size_of::<U>().max(1)))
    }

    fn read_cstring(&mut self) -> Result<Vec<u8>> {
        let len = self.read_u32::<LE>()
            .context("could not read length")? as usize;
        anyhow::ensure!(len >= 1, "empty string");
        // Taken from the file's bytes rather than read into a buffer of that length, which
        // obstacletest.map gives as 1.9 GB
        let data = self.get_ref().as_ref();
        let start = (self.position() as usize).min(data.len());
        let bytes = data[start..].get(..len)
            .with_context(|| format!("could not read {len} bytes, only {} left", data.len() - start))?;
        // Do not need the null terminator
        let s = bytes[..len - 1].to_vec();
        self.set_position((start + len) as u64);
        Ok(s)
    }

    fn read_bool(&mut self) -> Result<bool> {
        Ok(self.read_u8().context("could not read bool")? == 1)
    }

    fn read_f32_xy(&mut self) -> Result<(f32, f32)> {
        let x = self.read_f32::<LE>().context("x")?;
        let y = self.read_f32::<LE>().context("y")?;
        Ok((x, y))
    }

    fn read_f32_xyz(&mut self) -> Result<(f32, f32, f32)> {
        let (x, y) = self.read_f32_xy()?;
        let z = self.read_f32::<LE>().context("z")?;
        Ok((x, y, z))
    }
}

/// Strings are ISO-8859-1 (Latin1) and must be converted properly. For example,
/// "intérieur" 7th byte is 0xE9 in Latin1 (and in Rogue Spear MAP files) but
/// this is 0xC3 0xA9 byte sequence in UTF-8.
fn latin1_to_utf8(s: &[u8]) -> String {
    s.iter().map(|&c| c as char).collect()
}

#[cfg(test)]
mod damaged_tests {
    use super::*;

    fn string(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u32 + 1).to_le_bytes());
        out.extend(s.as_bytes());
        out.push(0);
    }

    // A steam vent or a smoke stack: its name, a text the game does not use, its turn and its place
    #[test]
    fn a_static_effects_record_gives_its_name_turn_and_place_and_a_short_one_fails() {
        let mut bytes = Vec::new();
        bytes.extend(0u32.to_le_bytes()); // section size
        bytes.extend((Id::StaticEffect as u32).to_le_bytes());
        string(&mut bytes, "Version");
        bytes.extend(1u32.to_le_bytes());
        string(&mut bytes, "502_fxsmokestacka04");
        string(&mut bytes, "unused");
        (1..=12).for_each(|v| bytes.extend((v as f32).to_le_bytes()));
        let mut buf = Cursor::new(bytes.clone());
        let got = DynamicObject::read(&mut buf).expect("reads");
        assert_eq!((got.section_name.as_str(), buf.position() as usize), ("502_fxsmokestacka04", bytes.len()));
        assert!(matches!(got.kind, DynamicObjectKind::StaticEffect));
        let v = |v: &Vec3f| [v.x, v.y, v.z];
        assert_eq!((v(&got.tm.z_axis), v(&got.tm.position)), ([7.0, 8.0, 9.0], [10.0, 11.0, 12.0]));
        bytes.truncate(bytes.len() - 1);
        assert!(DynamicObject::read(&mut Cursor::new(bytes)).is_err());
    }

    // The maps' steam vents and smoke stacks: each is read with its way up, inside its level. A map is counted once,
    // whatever the case of its file's name
    #[test]
    fn the_games_maps_hold_their_steam_vents_and_smoke_stacks() {
        let mut todo = vec![std::path::PathBuf::from("data/map")];
        let (mut stacks, mut vents, mut seen) = (0, 0, std::collections::HashSet::new());
        while let Some(dir) = todo.pop() {
            for p in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
                if p.is_dir() {
                    todo.push(p);
                    continue;
                }
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                if !name.ends_with(".map") || !seen.insert(name) {
                    continue;
                }
                let level = read(&p).unwrap_or_else(|e| panic!("{}: {e:#}", p.display()));
                let mut lo = [f32::MAX; 3];
                let mut hi = [f32::MIN; 3];
                for v in level.geometries.objects.iter().flat_map(|o| &o.vertices) {
                    for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
                        lo[k] = lo[k].min(c);
                        hi[k] = hi[k].max(c);
                    }
                }
                for e in crate::level::Level::static_effects(&level) {
                    let kind = e.name.to_ascii_lowercase();
                    stacks += usize::from(kind.contains("smokestacka"));
                    vents += usize::from(kind.contains("steama"));
                    assert!(kind.contains("smokestacka") || kind.contains("steama"), "{}: {}", p.display(), e.name);
                    assert!((0..3).all(|k| (lo[k]..=hi[k]).contains(&e.at[k])), "{}: {} at {:?}, level {lo:?} to {hi:?}", p.display(), e.name, e.at);
                    assert!((e.dir.iter().map(|d| d * d).sum::<f32>() - 1.0).abs() < 1e-3, "{}: {} {:?}", p.display(), e.name, e.dir);
                    assert!(e.name.split_once('_').is_some_and(|(room, _)| room.trim().parse::<u32>().is_ok()), "{}: {}", p.display(), e.name);
                }
            }
        }
        if seen.is_empty() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        assert_eq!((stacks, vents), (54, 61), "{} maps", seen.len());
    }

    // Reserving room for four billion materials aborted the process
    #[test]
    fn a_count_of_billions_fails_to_read_instead_of_aborting() {
        let mut bytes = Vec::new();
        string(&mut bytes, "BeginMapv2.1");
        bytes.extend(0u32.to_le_bytes()); // timestamp
        bytes.extend(0u32.to_le_bytes()); // section size
        bytes.extend(1u32.to_le_bytes()); // section id
        string(&mut bytes, "MaterialList");
        bytes.extend(u32::MAX.to_le_bytes());
        let err = Map::read(&mut Cursor::new(bytes)).expect_err("the materials are not there");
        assert!(format!("{err:#}").starts_with("Materials List: material section header 0: "), "{err:#}");
    }

    #[test]
    fn a_string_longer_than_the_file_fails_to_read() {
        let mut bytes = Vec::new();
        bytes.extend(1_919_090_688u32.to_le_bytes());
        let err = Cursor::new(bytes).read_cstring().expect_err("the string is not there");
        assert_eq!(format!("{err:#}"), "could not read 1919090688 bytes, only 0 left");
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    /// Every level under the install's data/ and mods/ (RR_BO_INSTALL, or ~/rr-bo-install)
    fn install_maps() -> Vec<std::path::PathBuf> {
        let Some(root) = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("rr-bo-install")))
            .filter(|p| p.is_dir()) else { return Vec::new() };
        let mut found = Vec::new();
        let mut todo = vec![root];
        while let Some(dir) = todo.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    todo.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                    found.push(p);
                }
            }
        }
        found.sort();
        found
    }

    // Two Extra Map Pack levels hold a texture address mode and a dynamic object id the reader
    // did not know
    #[test]
    fn the_extra_map_pack_levels_dust_and_the_lobby_read() {
        let maps = install_maps();
        let mut seen = 0;
        for want in ["dust.map", "the_lobby.map"] {
            for path in maps.iter().filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(want)) && p.to_string_lossy().contains("MP Extra Map Pack")) {
                read(path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
                seen += 1;
            }
        }
        if seen == 0 {
            eprintln!("SKIPPED: no install with the Extra Map Pack");
        }
    }

    #[test]
    #[ignore = "reads every level of the install"]
    fn every_level_of_the_install_reads() {
        let mut failed = Vec::new();
        for path in install_maps() {
            if let Err(e) = read(&path) {
                failed.push(format!("{}: {e:#}", path.display()));
            }
        }
        assert_eq!(failed, Vec::<String>::new());
    }

    // What a level's faces and records refer to that is not there is said out loud when it is
    // read, with where it is
    #[test]
    fn faces_and_records_that_point_at_nothing_are_reported() {
        let path = Path::new("data/map/m00/citystreet_large.map");
        if !path.exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let level = read(path).unwrap();
        assert_eq!(level.problems(), Vec::<String>::new());
        let mut broken = level.clone();
        let (object, group) = broken.geometries.objects.iter().enumerate()
            .find_map(|(i, o)| o.object_datas.iter().position(|d| d.faces.face_indices.len() > 2).map(|g| (i, g))).unwrap();
        let name = broken.geometries.objects[object].name.clone();
        let faces = &mut broken.geometries.objects[object].object_datas[group].faces;
        let count = faces.face_indices.len();
        faces.normals.truncate(count - 1);
        faces.face_indices[1].2 = u16::MAX;
        faces.texture_indices[2].0 = u16::MAX;
        let glass = broken.dynamic_objects.dynamic_objects.iter_mut().find(|d| matches!(d.kind, DynamicObjectKind::Glass { .. })).unwrap();
        glass.name = "no_such_pane".to_string();
        let problems = broken.problems();
        assert_eq!(problems.len(), 4, "{problems:#?}");
        assert!(problems[0].contains(&format!("object {name:?}")) && problems[0].contains(&format!("{} face normals for {count} faces", count - 1)), "{problems:#?}");
        assert!(problems[1].contains("face 1 uses vertex 65535"), "{problems:#?}");
        assert!(problems[2].contains("face 2 uses texture corner 65535"), "{problems:#?}");
        assert!(problems[3].contains("no_such_pane"), "{problems:#?}");
    }

    #[test]
    fn an_objects_room_is_the_number_its_name_starts_with() {
        assert_eq!(object_room("204"), Some(204));
        assert_eq!(object_room("20_doormetal"), Some(20));
        // rm11 has "219 _glassext01", with a stray space
        assert_eq!(object_room("219 _glassext01"), Some(219));
        assert_eq!(object_room("glass"), None);
        assert_eq!(object_room("12a_thing"), None);
    }

    #[test]
    fn reads_the_mp5k_model() {
        let p = Path::new("data/model/rsw_mp5k.qob");
        if !p.exists() {
            return;
        }
        let m = read_model(p).expect("mp5k parses");
        assert_eq!(m.materials.materials[0].filename, "rsw_mp5k.bmp");
        let tris: usize = m.geometries.objects.iter()
            .flat_map(|o| &o.object_datas).map(|d| d.faces.face_indices.len()).sum();
        assert!(tris > 50, "{tris} triangles");
    }

    #[test]
    fn reads_every_qob_model() {
        let Ok(dir) = std::fs::read_dir("data/model") else { return };
        let (mut ok, mut bad) = (0, Vec::new());
        for f in dir.flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("qob")) {
                match read_model(&f) {
                    Ok(_) => ok += 1,
                    Err(e) => bad.push(format!("{}: {e:#}", f.display())),
                }
            }
        }
        eprintln!("{ok} models parsed, {} failed", bad.len());
        for b in bad.iter().take(5) {
            eprintln!("  {b}");
        }
        assert!(bad.is_empty());
    }
}

#[cfg(test)]
mod sob_tests {
    use super::*;

    #[test]
    fn every_rob_model_reads_with_its_faces_in_range() {
        let Ok(dir) = std::fs::read_dir("data/model") else { return };
        let mut n = 0;
        for e in dir.flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rob")) || p.is_symlink() {
                continue;
            }
            let m = read_model(&p).unwrap_or_else(|err| panic!("{}: {err:#}", p.display()));
            for o in &m.geometries.objects {
                for d in &o.object_datas {
                    assert!(d.faces.face_indices.iter().all(|f| (f.0 as usize) < o.vertices.len() && (f.1 as usize) < o.vertices.len() && (f.2 as usize) < o.vertices.len()), "{}", p.display());
                    assert!(d.faces.texture_indices.iter().all(|f| (f.0 as usize) < d.texture_vertices.uv_coords.len()), "{}", p.display());
                }
            }
            n += 1;
        }
        assert!(n > 0 || !Path::new("data/model/c4.rob").exists());
    }

    #[test]
    fn every_solid_model_reads_whole_whichever_header_its_objects_have() {
        let dir = std::path::Path::new("data/model");
        let mut seen = 0;
        for path in crate::gamedata::files(dir).into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sob"))) {
            let m = super::read_model(&path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            for o in &m.geometries.objects {
                assert!(!o.vertices.is_empty() && !o.object_datas.is_empty(), "{}: {} is empty", path.display(), o.name);
                for d in &o.object_datas {
                    let fits = |f: &(u16, u16, u16), n: usize| [f.0, f.1, f.2].iter().all(|&i| (i as usize) < n);
                    assert!(d.faces.face_indices.iter().all(|f| fits(f, o.vertices.len())), "{}: {}", path.display(), o.name);
                    assert!(d.faces.texture_indices.iter().all(|f| fits(f, d.texture_vertices.uv_coords.len())), "{}: {}", path.display(), o.name);
                }
            }
            seen += 1;
        }
        println!("{seen} solid models");
    }

    #[test]
    fn the_solid_object_models_of_the_grenades_read_with_their_materials_and_faces() {
        for (file, tex) in [("grenade.sob", "grenade"), ("flashbang.sob", "flashbang")] {
            let path = Path::new("data/model").join(file);
            if !path.exists() {
                continue;
            }
            let m = read_model(&path).unwrap();
            assert!(m.materials.materials.iter().any(|x| x.filename.to_ascii_lowercase().contains(tex)), "{:?}", m.materials.materials.iter().map(|x| &x.filename).collect::<Vec<_>>());
            let faces: usize = m.geometries.objects.iter().flat_map(|o| &o.object_datas).map(|d| d.faces.face_indices.len()).sum();
            assert!(faces > 20, "{file}: {faces} faces");
            // Every face's corners are in range
            for o in &m.geometries.objects {
                for d in &o.object_datas {
                    assert!(d.faces.face_indices.iter().all(|f| (f.0 as usize) < o.vertices.len() && (f.1 as usize) < o.vertices.len() && (f.2 as usize) < o.vertices.len()));
                    assert!(d.faces.texture_indices.iter().all(|f| (f.0 as usize) < d.texture_vertices.uv_coords.len()));
                }
            }
        }
    }
}

#[cfg(test)]
mod object_record_tests {
    use super::*;

    /// The tail of an object's record: its effect entries, the pieces it throws, their scale and the names tied to it,
    /// with several entries and pieces at once
    #[test]
    fn an_objects_record_gives_its_effect_entries_pieces_scale_and_names() {
        let mut bytes = Vec::new();
        let name = |b: &mut Vec<u8>, s: &str| {
            b.extend((s.len() as u32 + 1).to_le_bytes());
            b.extend(s.as_bytes());
            b.push(0);
        };
        bytes.extend(2u32.to_le_bytes());
        for (n, v) in [("spark01", 1.0f32), ("smoke01", 7.0)] {
            name(&mut bytes, n);
            (0..6).for_each(|k| bytes.extend((v + k as f32).to_le_bytes()));
        }
        bytes.extend(1u32.to_le_bytes());
        name(&mut bytes, "metaldarkpln1.qob");
        bytes.extend(0.25f32.to_le_bytes());
        bytes.extend(0.5f32.to_le_bytes());
        for n in ["link", "lamp"] {
            bytes.extend(1u32.to_le_bytes());
            name(&mut bytes, n);
        }
        let mut buf = Cursor::new(bytes);
        let got = KindDynamicParams::read(&mut buf).unwrap();
        assert_eq!(got.effects, [
            EffectEntry { name: "spark01".into(), at: [1.0, 2.0, 3.0], dir: [4.0, 5.0, 6.0] },
            EffectEntry { name: "smoke01".into(), at: [7.0, 8.0, 9.0], dir: [10.0, 11.0, 12.0] },
        ]);
        assert_eq!((got.pieces, got.scale), (vec!["metaldarkpln1.qob".to_string()], (0.25, 0.5)));
        assert_eq!((got.links, got.fixed), (vec!["link".to_string()], vec!["lamp".to_string()]));
        assert_eq!(buf.position() as usize, buf.get_ref().len());
    }
}
