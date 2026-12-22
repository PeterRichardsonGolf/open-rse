//! Level files of the later Red Storm engine (Ghost Recon, The Sum of All Fears): geometry only.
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

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len());
        let Some(end) = end else { bail!("needs {n} bytes at {} of {}", self.at, self.b.len()) };
        let s = &self.b[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(W32)?.try_into()?))
    }
    /// A count of items of `size` bytes each, which must fit in what is left
    fn count(&mut self, size: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        ensure!(n.saturating_mul(size) <= self.b.len() - self.at, "count {n} at {} is larger than the file", self.at);
        Ok(n)
    }
    fn string(&mut self) -> Result<String> {
        let n = self.u32()? as usize;
        let s = self.take(n)?;
        let s = s.split(|&c| c == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(s).into_owned())
    }
    /// A section header: the size of what follows it and the section's name
    fn header(&mut self) -> Result<(usize, String)> {
        let size = self.u32()? as usize;
        self.skip(W32)?;
        self.string()?;
        self.skip(W32)?;
        Ok((size, self.string()?))
    }
    fn f32(&mut self) -> Result<f32> {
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
    let bytes = c.b;
    c.header()?;
    let n = c.count(MATERIAL_BODY)?;
    for _ in 0..n {
        c.header()?;
        c.skip(MATERIAL_BODY)?;
    }
    let n = c.count(1)?;
    let mut textures = Vec::with_capacity(n);
    for _ in 0..n {
        c.header()?;
        c.skip(1)?;
        textures.push(c.string()?);
        c.skip(TEXTURE_TAIL)?;
    }
    c.header()?;
    let n = c.count(1)?;
    let mut objects = Vec::with_capacity(n);
    for i in 0..n {
        let (size, name) = c.header()?;
        let end = c.at.checked_add(size).filter(|&e| e <= bytes.len());
        let Some(end) = end else { bail!("object {i} runs past the end") };
        objects.push(object(c, name, textures.len(), second_header).with_context(|| format!("object {i}"))?);
        c.at = end;
    }
    let instances = object_list(c, &objects).unwrap_or_default();
    Ok(Map4 { textures, objects, instances })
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
    let n = c.count(1)?;
    let mut instances = Vec::new();
    for _ in 0..n {
        let (size, _) = c.header()?;
        let end = c.at.checked_add(size).filter(|&e| e <= c.b.len());
        let Some(end) = end else { bail!("object entry runs past the end") };
        let (_, own_name) = c.header()?;
        let properties = c.string()?;
        let rotation = [[c.f32()?, c.f32()?, c.f32()?], [c.f32()?, c.f32()?, c.f32()?], [c.f32()?, c.f32()?, c.f32()?]];
        let position = [c.f32()?, c.f32()?, c.f32()?];
        c.at = end;
        // The entry's "model=" line names the object it places; without one it places the object of its own name
        let model = properties.lines().find_map(|l| l.trim().strip_prefix("model=")).unwrap_or(&own_name);
        if let Some(object) = objects.iter().position(|o| o.name.eq_ignore_ascii_case(model.trim())) {
            instances.push(Instance4 { object, rotation, position });
        }
    }
    Ok(instances)
}

fn object(c: &mut Cursor, name: String, textures: usize, second_header: bool) -> Result<Object4> {
    if second_header {
        c.header()?;
    }
    c.skip(2)?;
    let n = c.count(VERTEX)?;
    let vertices = c.f32s::<3>(n)?;
    let n = c.count(1)?;
    let mut parts = Vec::with_capacity(n);
    for i in 0..n {
        parts.push(part(c, textures).with_context(|| format!("part {i}"))?);
    }
    Ok(Object4 { name, vertices, parts })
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
    c.skip(faces_n * NORMAL)?;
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
    let colours = c.f32s::<4>(vc)?;
    Ok(Part4 { texture, detail_texture, darkmap, faces, texture_faces, uvs, darkmap_uvs, colours })
}

#[cfg(test)]
mod tests {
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
        u32s(b, size as u32);
        u32s(b, 7);
        string(b, "Version");
        u32s(b, 1);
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
        head(&mut body, 0, "inner");
        body.extend([0u8, 0]);
        u32s(&mut body, 3);
        f32s(&mut body, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
        u32s(&mut body, 1);
        body.extend(part);
        body.extend(vec![0u8; trailing]);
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

    #[test]
    fn an_object_resumes_at_the_end_of_its_size() {
        let untextured = part(0, 0, u32::MAX, 1);
        assert!(parse(&map(&untextured, 40)).is_ok());
        assert_eq!(parse(&map(&untextured, 0)).unwrap().objects[0].parts[0].texture, None);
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
