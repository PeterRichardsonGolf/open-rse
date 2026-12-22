//! The map audit (`rrlab --map-audit`): one read-only pass over every level and mission that
//! lists what the game would draw wrong or leave out, grouped by problem class. It looks through
//! the game's own loaders and lookups (`texpath`, `map`, `rsb`, `kit`, `actor`, the characters'
//! texture search, the custom mission list), so it sees what the game sees, and it changes nothing.
//!
//! What a finding means about the retail game is not decided here: where the original may do
//! the same (a texture it too cannot find), the report says "unknown, check against the original".
//!
//! Classes: 1 textures of the world's and the objects' materials; 2 the parts of the characters
//! a mission dresses (heads, uniforms, guns); 3 files the readers skip or read in part; 6 the
//! custom mission list. Visibility (4) and floors (5) are not audited yet.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// Class 7, the feature census (`--census`): the feature values the levels and missions use, and
// whether the code handles each
pub mod census;

use crate::{actor, crp, map, rsb, texpath, tga};

/// The original may do the same: nothing here says which
pub const UNKNOWN: &str = "unknown, check against the original";

/// The problem classes, in the order the report lists them
pub const CLASSES: [(u8, &str); 4] = [
    (1, "World and object materials: texture not found or not decoded"),
    (2, "Characters of the missions: parts whose model or texture does not load"),
    (3, "Files the readers skip or read in part"),
    (6, "Custom mission list: missions left out"),
];

#[derive(Clone, Debug, Default)]
pub struct Hit {
    pub count: usize,
    pub detail: String,
}

/// Every finding: by class and problem, then the map, then the item
#[derive(Debug, Default)]
pub struct Audit {
    pub found: BTreeMap<(u8, String), BTreeMap<String, BTreeMap<String, Hit>>>,
    /// The levels looked at
    pub levels: BTreeSet<String>,
    /// The missions looked at
    pub missions: usize,
    /// What `--detail` asked for: a line each
    pub details: Vec<String>,
    /// Maps (any case) whose every finding is listed together, side by side (`--focus`)
    pub focus: Vec<String>,
    /// Class 7, the feature census, when it was asked for (`--census`): the report is then the
    /// census alone
    pub census: Option<census::Census>,
    /// The levels and missions whose every feature is listed (`--census-map`)
    pub census_maps: Vec<String>,
}

impl Audit {
    /// Record one finding. The same item seen again (a gun in many missions) is counted, and the
    /// first detail kept.
    pub fn add(&mut self, class: u8, problem: &str, map: &str, item: impl Into<String>, detail: impl Into<String>) {
        let hit = self.found.entry((class, problem.to_string())).or_default().entry(map.to_string()).or_default().entry(item.into()).or_default();
        if hit.count == 0 {
            hit.detail = detail.into();
        }
        hit.count += 1;
    }

    /// The distinct items found in a class
    pub fn items_in(&self, class: u8) -> usize {
        self.found.iter().filter(|((c, _), _)| *c == class).map(|(_, maps)| maps.values().map(|i| i.len()).sum::<usize>()).sum()
    }

    /// The maps with something found in a class
    pub fn maps_in(&self, class: u8) -> BTreeSet<&str> {
        self.found.iter().filter(|((c, _), _)| *c == class).flat_map(|(_, maps)| maps.keys().map(String::as_str)).collect()
    }

    /// Each map's number of distinct items found in classes 1 to 3, most first
    pub fn worst_maps(&self) -> Vec<(String, usize)> {
        let mut by_map: BTreeMap<&str, usize> = BTreeMap::new();
        for ((class, _), maps) in &self.found {
            if *class > 3 {
                continue;
            }
            for (map, items) in maps {
                *by_map.entry(map).or_default() += items.len();
            }
        }
        let mut out: Vec<(String, usize)> = by_map.into_iter().map(|(m, n)| (m.to_string(), n)).collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }

    /// The report, as markdown
    pub fn render(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        if let Some(c) = &self.census {
            let _ = writeln!(out, "# Map audit: feature census\n");
            let _ = writeln!(out, "Read-only: nothing was loaded into a game.\n");
            out.push_str(&c.render(&self.census_maps));
            return out;
        }
        let _ = writeln!(out, "# Map audit\n");
        let _ = writeln!(out, "Levels read: {}. Missions read: {}. Read-only: nothing was loaded into a game.", self.levels.len(), self.missions);
        let _ = writeln!(out, "\"{UNKNOWN}\" marks what the audit cannot tell about the retail game.\n");
        let _ = writeln!(out, "## Counts per class\n");
        let _ = writeln!(out, "| class | distinct items | maps affected |\n|---|---|---|");
        for (class, title) in CLASSES {
            let _ = writeln!(out, "| {class}. {title} | {} | {} |", self.items_in(class), self.maps_in(class).len());
        }
        let _ = writeln!(out, "| 4. Visibility: portal walk against rays | not audited yet | |");
        let _ = writeln!(out, "| 5. Floors: standable points with no floor face | not audited yet | |");
        let _ = writeln!(out, "\n## Worst maps (distinct items, classes 1 to 3)\n");
        for (map, n) in self.worst_maps().into_iter().take(10) {
            let _ = writeln!(out, "- {map}: {n}");
        }
        for map in &self.focus {
            let _ = writeln!(out, "\n## Focus: {}\n", map.to_uppercase());
            let mut any = false;
            for ((class, problem), maps) in &self.found {
                let Some((_, items)) = maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(map)) else { continue };
                any = true;
                let _ = writeln!(out, "- class {class}, {problem} ({})", items.len());
                for (item, hit) in items {
                    let _ = writeln!(out, "  - {item}: {}", hit.detail);
                }
            }
            if !any {
                let _ = writeln!(out, "Nothing found.");
            }
        }
        if !self.details.is_empty() {
            let _ = writeln!(out, "\n## Detail asked for\n");
            for line in &self.details {
                let _ = writeln!(out, "{line}");
            }
        }
        for (class, title) in CLASSES {
            let _ = writeln!(out, "\n## Class {class}: {title}\n");
            let problems: Vec<_> = self.found.iter().filter(|((c, _), _)| *c == class).collect();
            if problems.is_empty() {
                let _ = writeln!(out, "Nothing found.");
            }
            for ((_, problem), maps) in problems {
                let items: usize = maps.values().map(|i| i.len()).sum();
                let _ = writeln!(out, "### {problem}\n\n{items} items on {} maps\n", maps.len());
                let mut order: Vec<_> = maps.iter().collect();
                order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
                for (map, items) in order {
                    let _ = writeln!(out, "- **{map}** ({})", items.len());
                    for (item, hit) in items {
                        let times = if hit.count > 1 { format!(" x{}", hit.count) } else { String::new() };
                        let _ = writeln!(out, "  - {item}{times}: {}", hit.detail);
                    }
                }
                let _ = writeln!(out);
            }
        }
        out
    }
}

/// What a texture lookup and decode came to
#[derive(Clone, Debug, PartialEq)]
pub enum TextureState {
    /// No file in the folders the renderer looks in
    NotFound,
    /// A file that does not read (the reader's words)
    Unreadable(PathBuf, String),
    /// A file that reads to no texels
    Empty(PathBuf),
    /// Reads, and every texel has one colour
    Flat(PathBuf, [u8; 3]),
    Ok(PathBuf, u32, u32),
}

fn texels_state(path: PathBuf, w: u32, h: u32, texels: &[u8]) -> TextureState {
    if w == 0 || h == 0 || texels.len() != (w * h * 4) as usize {
        return TextureState::Empty(path);
    }
    let first = [texels[0], texels[1], texels[2]];
    if texels.chunks_exact(4).all(|t| t[..3] == first) {
        return TextureState::Flat(path, first);
    }
    TextureState::Ok(path, w, h)
}

/// The texture the renderer gives a level's (or an object model's) material on the level `map_num`,
/// by the lookup and the decode it draws with (`textures::ensure_texture`)
pub fn check_material(map_num: &str, material: &str) -> TextureState {
    let Some(path) = texpath::resolve_texture_path(map_num, material) else { return TextureState::NotFound };
    let key = texpath::properties().get(material).and_then(|p| p.color_key);
    match rsb::read(&path) {
        Err(e) => TextureState::Unreadable(path, format!("{e:#}")),
        Ok(tex) => {
            let texels = texpath::level_texels(&tex, key);
            texels_state(path, tex.width, tex.height, &texels)
        }
    }
}

/// The texture a character's part wears, looked for and read as the renderer does
/// (`textures::load_character_texture`)
pub fn check_character_texture(dir: &Path, material: &str) -> TextureState {
    let Some(path) = crate::sim::characters::texture_file(dir, material) else { return TextureState::NotFound };
    if texpath::is_tga(&path.to_string_lossy()) {
        match tga::read(&path) {
            Err(e) => TextureState::Unreadable(path, format!("{e:#}")),
            Ok(t) => texels_state(path, t.width, t.height, &t.rgba),
        }
    } else {
        match rsb::read(&path) {
            Err(e) => TextureState::Unreadable(path, format!("{e:#}")),
            Ok(t) => {
                let texels = t.to_rgba8();
                texels_state(path, t.width, t.height, &texels)
            }
        }
    }
}

fn shown(p: &Path) -> String {
    p.display().to_string().trim_start_matches("data/").to_string()
}

/// Say what is wrong with a texture state, if anything: (problem, detail)
fn texture_problem(state: &TextureState, what: &str) -> Option<(String, String)> {
    match state {
        TextureState::NotFound => Some((format!("{what}: texture file not found"), format!("resolved to: none; original: {UNKNOWN}"))),
        TextureState::Unreadable(p, why) => Some((format!("{what}: texture file does not decode"), format!("resolved to {}; {why}", shown(p)))),
        TextureState::Empty(p) => Some((format!("{what}: texture decodes to no texels"), format!("resolved to {}", shown(p)))),
        TextureState::Flat(p, c) => Some((format!("{what}: texture is one flat colour"), format!("resolved to {}; colour {c:?}; may be intended, original: {UNKNOWN}", shown(p)))),
        TextureState::Ok(..) => None,
    }
}

/// How a level's materials are used: by material, the objects with faces of it and the faces
#[derive(Default)]
struct MatUse {
    faces: usize,
    objects: BTreeSet<String>,
}

fn label(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().to_uppercase()).unwrap_or_default()
}

/// The faces' texture corners of a group: how far they spread (u and v), or none when the
/// group has no corners
fn uv_extent(d: &map::ObjectData) -> Option<[f32; 4]> {
    let mut e = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    let mut any = false;
    for &(a, b, c) in &d.faces.texture_indices {
        for t in [a, b, c] {
            if let Some(uv) = d.texture_vertices.uv_coords.get(t as usize) {
                any = true;
                e = [e[0].min(uv.u), e[1].max(uv.u), e[2].min(uv.v), e[3].max(uv.v)];
            }
        }
    }
    any.then_some(e)
}

/// Classes 1 and 3 for one level. `detail` names materials (any case, a part of the name) whose
/// use in the level is written out in the report.
pub fn audit_level(audit: &mut Audit, dir: &str, path: &Path, detail: &[String]) {
    let name = label(path);
    audit.levels.insert(name.clone());
    let (level, unused) = match map::read_counted(path) {
        Ok(r) => r,
        Err(e) => {
            audit.add(3, "map file does not read (the level cannot load)", &name, shown(path), format!("{e:#}"));
            return;
        }
    };
    if unused > 0 {
        audit.add(3, "map file: bytes after its end that the reader does not use", &name, shown(path), format!("{unused} bytes; {UNKNOWN}"));
    }
    for problem in level.problems() {
        audit.add(3, "map file: faces or records the loader leaves out or draws without", &name, problem.split(',').next().unwrap_or("").to_string(), problem.clone());
    }

    // Class 1: the materials the level's faces use
    let mut uses: BTreeMap<String, MatUse> = BTreeMap::new();
    for o in &level.geometries.objects {
        for (g, d) in o.object_datas.iter().enumerate() {
            let n = d.faces.face_indices.len();
            if n == 0 {
                continue;
            }
            let at = format!("object {:?} group {g}", o.name);
            if d.material == u32::MAX {
                audit.add(1, "faces with material -1 (no material at all)", &name, at, format!("{n} faces; original: {UNKNOWN}"));
                continue;
            }
            let Some(material) = level.materials.materials.get(d.material as usize) else {
                audit.add(1, "faces name a material past the level's list (drawn untextured)", &name, at, format!("material {} of {}; {n} faces", d.material, level.materials.materials.len()));
                continue;
            };
            let u = uses.entry(material.filename.clone()).or_default();
            u.faces += n;
            u.objects.insert(o.name.clone());
            if d.faces.texture_indices.len() < n {
                audit.add(1, "faces have no texture corners (drawn untextured)", &name, format!("{} in object {:?}", material.filename, o.name), format!("{} of {n} faces have corners", d.faces.texture_indices.len()));
            } else if let Some(e) = uv_extent(d) {
                if e[1] - e[0] < 1e-4 && e[3] - e[2] < 1e-4 {
                    audit.add(1, "faces' texture corners all on one point (one texel stretched, flat colour)", &name, format!("{} in object {:?}", material.filename, o.name), format!("{n} faces at u {:.3} v {:.3}", e[0], e[2]));
                }
            }
            if detail.iter().any(|w| material.filename.to_lowercase().contains(&w.to_lowercase())) {
                let uv = uv_extent(d).map_or("no corners".to_string(), |e| format!("u {:.3}..{:.3} v {:.3}..{:.3}", e[0], e[1], e[2], e[3]));
                let state = check_material(dir, &material.filename);
                let corners: Vec<String> = d.faces.face_indices.iter().zip(&d.faces.texture_indices).take(12).map(|(f, t)| {
                    let p = |i: u16| o.vertices.get(i as usize).map_or("?".to_string(), |v| format!("({:.0},{:.0},{:.0})", v.x, v.y, v.z));
                    let c = |i: u16| d.texture_vertices.uv_coords.get(i as usize).map_or("?".to_string(), |c| format!("({:.2},{:.2})", c.u, c.v));
                    format!("[{}{}{} uv {}{}{}]", p(f.0), p(f.1), p(f.2), c(t.0), c(t.1), c(t.2))
                }).collect();
                audit.details.push(format!(
                    "- {name} {:?} group {g}: material {:?} ({:?}), {n} faces, {} corners, {uv}; diffuse {:?} ambient {:?} opacity {} address {:?} two-sided {}; texture {:?}; first faces (corners, then texture corners): {}",
                    o.name, material.filename, material.name, d.faces.texture_indices.len(), material.diffuse, material.ambient, material.opacity, material.address_mode, material.two_sided, state, corners.join(" ")));
            }
        }
    }
    let props = texpath::properties();
    for (material, u) in &uses {
        let item = material.clone();
        let objects: Vec<&str> = u.objects.iter().map(String::as_str).take(4).collect();
        let where_ = format!("{} faces in objects {}{}", u.faces, objects.join(", "), if u.objects.len() > 4 { ", ..." } else { "" });
        match texture_problem(&check_material(dir, material), "material") {
            Some((problem, why)) => audit.add(1, &problem, &name, item, format!("{why}; {where_}")),
            None => {}
        }
        // An animated material shows its other frames in turn
        if let Some(a) = props.get(material).and_then(|p| p.animated.as_ref()) {
            for frame in &a.frames {
                if let Some((problem, why)) = texture_problem(&check_material(dir, frame), "animation frame") {
                    audit.add(1, &problem, &name, format!("{frame} (frame of {material})"), why);
                }
            }
        }
    }

    // Class 3: the files beside the map
    let Some(folder) = path.parent() else { return };
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let beside = |ext: &str| crate::util::find_file(folder, &stem, ext);
    if let Some(dmp) = beside("dmp") {
        if let Err(e) = crate::dmp::read(&dmp) {
            audit.add(3, "light file (.dmp) does not read", &name, shown(&dmp), format!("{e:#}"));
        }
    }
    if let Err(e) = crate::sht::read_with_planes(path, &level) {
        audit.add(3, "floor and room graph (.sht) does not read or is missing", &name, stem.clone(), format!("{e:#}"));
    }
    if crate::gamedata::resolve(&path.with_extension("stp")).is_none() {
        audit.add(3, "surface table (.stp) missing: bullet hits on the map are silent", &name, stem.clone(), format!("original: {UNKNOWN}"));
    }
    // Pictures in the map's folder the readers handle but cannot read whole
    for file in crate::gamedata::list(folder) {
        let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "rsb" => match rsb::read_counted(&file) {
                Err(e) => audit.add(3, "picture file (.rsb) does not read", &name, shown(&file), format!("{e:#}")),
                Ok((_, unused)) if unused > 0 => audit.add(3, "picture file (.rsb): bytes after its pixels that the reader does not use", &name, shown(&file), format!("{unused} bytes; {UNKNOWN}")),
                Ok(_) => {}
            },
            "map" | "dmp" | "sht" | "ass" | "stp" => {}
            other => audit.add(3, "files in a map's folder that no reader opens (by extension)", &name, format!(".{other}"), format!("{}; the loaders read .map .rsb .dmp .sht .ass .stp only", shown(&file))),
        }
    }
}

/// Classes 1 and 3 for the object models (`data/model`: guns, charges, props): their
/// materials as the renderer looks for them on a level, and whether the reader uses the whole file
pub fn audit_models(audit: &mut Audit, level_folders: &[String]) {
    let name = "(models)";
    for file in crate::gamedata::list("data/model") {
        let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !["qob", "rob", "sob"].contains(&ext.as_str()) {
            continue;
        }
        let (model, unused) = match map::read_model_counted(&file) {
            Ok(r) => r,
            Err(e) => {
                audit.add(3, "model file does not read", name, shown(&file), format!("{e:#}"));
                continue;
            }
        };
        if unused > 0 {
            audit.add(3, "model file: bytes after its geometry that the reader does not use", name, shown(&file), format!("{unused} bytes; {UNKNOWN}"));
        }
        let used: BTreeSet<u32> = model.geometries.objects.iter().flat_map(|o| &o.object_datas).filter(|d| !d.faces.face_indices.is_empty()).map(|d| d.material).collect();
        for m in used {
            let Some(material) = model.materials.materials.get(m as usize) else { continue };
            // A model is drawn on whichever level holds it: the texture is looked for in data/texture
            // and then in that level's folder
            let on_none = check_material("", &material.filename);
            if let Some((problem, why)) = texture_problem(&on_none, "model material") {
                let elsewhere: Vec<&String> = level_folders.iter().filter(|f| !matches!(check_material(f, &material.filename), TextureState::NotFound)).take(3).collect();
                let note = if elsewhere.is_empty() { String::new() } else { format!("; found in the folder of level {}: only drawn right there", elsewhere.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) };
                audit.add(1, &problem, name, format!("{} / {}", file.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), material.filename), format!("{why}{note}"));
            }
        }
    }
}

/// The text of the file `name` in `dir`
fn kit_weapon(file: &str) -> Result<(), (String, String)> {
    let Some(path) = crate::util::find_file(Path::new("data/kit"), &Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), "wpn") else {
        return Err(("gun: weapon file (.wpn) not found".into(), format!("{file}; original: {UNKNOWN}")));
    };
    let w = match crate::weapon::read(&path) {
        Ok(w) => w,
        Err(e) => return Err(("gun: weapon file does not read".into(), format!("{} {e:#}", shown(&path)))),
    };
    if w.model.is_empty() {
        return Ok(());
    }
    let dir = Path::new("data/model");
    let model_path = crate::util::find_named(dir, &w.model).unwrap_or_else(|| dir.join(&w.model));
    let model = match map::read_model(&model_path) {
        Ok(m) => m,
        Err(e) => return Err(("gun: model does not read or is not found".into(), format!("{file} names {}: {e:#}", w.model))),
    };
    if model.materials.materials.is_empty() {
        return Err(("gun: model has no materials (drawn with no texture)".into(), format!("{file} names {}", w.model)));
    }
    match texpath::model_texture(&model) {
        None => Err(("gun: texture file not found (drawn flat)".into(), format!("{file} / {}: its main material has no file in data/texture; original: {UNKNOWN}", w.model))),
        Some(p) => match rsb::read(&p) {
            Err(e) => Err(("gun: texture file does not decode".into(), format!("{file} / {}: {} {e:#}", w.model, shown(&p)))),
            Ok(_) => Ok(()),
        },
    }
}

/// The parts of one body: the model, its skeleton, and the texture of each part with the actor on
fn audit_body(audit: &mut Audit, map: &str, who: &str, model_path: &Path, actor: Option<&actor::Actor>) {
    let model = match crp::read(model_path) {
        Ok(m) => m,
        Err(e) => {
            audit.add(2, "body model does not read", map, shown(model_path), format!("{who}: {e:#}"));
            return;
        }
    };
    let dir = model_path.parent().unwrap_or(Path::new("."));
    let stem = model_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match crate::util::find_file(dir, &stem, "skl").map(|p| crate::skeleton::read(&p)) {
        None => audit.add(2, "body model has no skeleton beside it (cannot be posed)", map, shown(model_path), who),
        Some(Err(e)) => audit.add(2, "body skeleton does not read", map, shown(model_path), format!("{e:#}")),
        Some(Ok(skeleton)) => {
            if model.skin(&skeleton).is_none() {
                audit.add(2, "body model does not match its skeleton", map, shown(model_path), who);
            }
        }
    }
    let wears = crate::sim::characters::part_textures(&model, dir, actor);
    for (part, texture) in model.parts.iter().zip(&wears) {
        let swapped = !texture.eq_ignore_ascii_case(&part.material);
        let tex_dir = crate::sim::characters::texture_dir(dir, texture);
        let state = check_character_texture(&tex_dir, texture);
        let Some((problem, why)) = texture_problem(&state, "part") else { continue };
        let own = if swapped { format!("; the model's own texture {}: {}", part.material, match check_character_texture(&crate::sim::characters::texture_dir(dir, &part.material), &part.material) { TextureState::NotFound => "not found either".to_string(), TextureState::Ok(..) | TextureState::Flat(..) => "found".to_string(), other => format!("{other:?}") }) } else { String::new() };
        let by = if swapped { format!(" (the model's own is {}, the actor {} puts {} there)", part.material, actor.map_or("", |a| a.id.as_str()), texture) } else { String::new() };
        let item = format!("{} / {}", model_path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), texture);
        audit.add(2, &problem.replace("part:", &format!("{} part:", if swapped { "actor-swapped" } else { "model's own" })), map, item, format!("{why}{by}{own}; worn by {who}"));
    }
}

/// Class 2 for every mission: the terrorists, hostages and operatives it dresses. `only` limits it
/// to missions on those levels (a level's name, any case).
pub fn audit_missions(audit: &mut Audit, only: &[String]) {
    use crate::mission;
    for file in crate::gamedata::list("data/mission") {
        let ext = file.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
        let teams = ext == "mdf" || (["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].contains(&ext.as_str())
            && std::fs::read(&file).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim() == "BeginTeams")));
        if !teams {
            continue;
        }
        let Some(map_path) = mission::map_of(&file) else { continue };
        let map = label(&map_path);
        if !only.is_empty() && !only.iter().any(|o| o.eq_ignore_ascii_case(&map)) {
            continue;
        }
        let Ok(teams) = mission::read(&file) else { continue };
        audit.missions += 1;
        let mission_name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for team in &teams {
            for member in &team.members {
                let who = format!("{} ({}, {}, mission {mission_name})", member.name, member.actor, member.kit);
                let (kit_file, actor_file) = crate::sim::characters::member_files(member);
                if kit_file.is_none() {
                    audit.add(2, "kit file not found (wears the team members' model, no gun)", &map, member.kit.clone(), format!("{who}; original: {UNKNOWN}"));
                }
                if actor_file.is_none() {
                    audit.add(2, "actor file not found (no face, eyes or build)", &map, member.actor.clone(), format!("{who}; original: {UNKNOWN}"));
                }
                let (kit, actor) = crate::sim::characters::dress(member);
                if kit_file.is_some() {
                    match &kit.model {
                        None => audit.add(2, "kit names no model that is in the data", &map, member.kit.clone(), who.clone()),
                        Some(model) => audit_body(audit, &map, &who, model, actor.as_ref()),
                    }
                }
                for (file, _) in kit.weapon.iter().chain(kit.sidearm.iter()) {
                    if let Err((problem, why)) = kit_weapon(file) {
                        audit.add(2, &problem, &map, file.clone(), format!("{why}; carried by {who}"));
                    }
                }
            }
        }
        // The operatives the mission's plan dresses
        if let Some(start) = mission::insertion_of(&file, crate::plan::StartRule::live(0)) {
            for look in start.looks.iter().chain(start.other_looks.iter()) {
                let who = format!("operative {} in {} (mission {mission_name})", look.actor, look.uniform);
                let (model, actor) = crate::sim::characters::dress_operative(look);
                match model {
                    None if !look.uniform.is_empty() => audit.add(2, "operative's uniform model not found (wears the team members' model)", &map, format!("{} / {:?}", look.uniform, look.models.first()), who),
                    None => {}
                    Some(model) => audit_body(audit, &map, &who, &model, actor.as_ref()),
                }
            }
        }
    }
}

/// Class 6: the mission files the custom mission's list leaves out
pub fn audit_list(audit: &mut Audit) {
    use crate::shell::content::{mission_types, Content, Dropped};
    let dp = crate::datapath::DataPath::plain(Path::new("."));
    let tables = crate::shell::tables::Tables::load(&dp);
    for (t, file, why) in Content::dropped(&dp, &tables.strings) {
        let kind = mission_types().get(t).map(|m| m.ext.clone()).unwrap_or_default();
        let (problem, detail) = match why {
            Dropped::NoHeader => ("no map, folder and name at the start".to_string(), String::new()),
            Dropped::NoLevel(level) => ("level not in the data".to_string(), format!("names {level}")),
            Dropped::SameName(stays) => ("same name as another mission, which is listed instead".to_string(), format!("listed: {stays}")),
        };
        let item = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        audit.add(6, &problem, &format!("(.{kind} missions)"), item, detail);
    }
}

/// Class 7 alone: the feature census over the levels (all, or those named in `only`) and every
/// mission file, with the features of each level or mission in `per_map` listed
pub fn run_census(only: &[String], per_map: &[String]) -> Audit {
    Audit { census: Some(census::run(only)), census_maps: per_map.to_vec(), ..Audit::default() }
}

/// The whole audit over the levels (all, or those named in `only`) and every mission
pub fn run(only: &[String], detail: &[String], focus: &[String]) -> Audit {
    let mut audit = Audit { focus: focus.to_vec(), ..Audit::default() };
    let levels: Vec<(String, String, PathBuf)> = crate::levels::list_levels().into_iter()
        .filter(|(_, name, _)| only.is_empty() || only.iter().any(|o| o.eq_ignore_ascii_case(name))).collect();
    let folders: Vec<String> = levels.iter().map(|(d, _, _)| d.clone()).collect();
    for (dir, _, path) in &levels {
        audit_level(&mut audit, dir, path, detail);
    }
    audit_missions(&mut audit, only);
    if only.is_empty() {
        audit_models(&mut audit, &folders);
        audit_list(&mut audit);
    }
    audit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_are_counted_by_class_problem_map_and_item() {
        let mut a = Audit::default();
        a.add(1, "p", "M1", "x", "first");
        a.add(1, "p", "M1", "x", "second");
        a.add(1, "p", "M1", "y", "d");
        a.add(1, "q", "M2", "x", "d");
        a.add(2, "p", "M2", "z", "d");
        assert_eq!(a.items_in(1), 3);
        assert_eq!(a.items_in(2), 1);
        assert_eq!(a.maps_in(1).len(), 2);
        assert_eq!(a.found[&(1, "p".to_string())]["M1"]["x"].count, 2);
        assert_eq!(a.found[&(1, "p".to_string())]["M1"]["x"].detail, "first");
        // M2 has two items over classes 1 and 2, M1 two
        assert_eq!(a.worst_maps(), vec![("M1".to_string(), 2), ("M2".to_string(), 2)]);
        let text = a.render();
        assert!(text.contains("### p") && text.contains("x2: first"), "{text}");
    }

    #[test]
    fn a_texture_state_says_what_is_wrong() {
        assert!(texture_problem(&TextureState::Ok("a".into(), 4, 4), "material").is_none());
        let (problem, why) = texture_problem(&TextureState::NotFound, "material").unwrap();
        assert_eq!(problem, "material: texture file not found");
        assert!(why.contains(UNKNOWN), "{why}");
        assert!(texture_problem(&TextureState::Flat("a".into(), [1, 2, 3]), "material").is_some());
    }

    #[test]
    fn texels_are_judged_by_their_count_and_colours() {
        let p = PathBuf::from("t.rsb");
        assert_eq!(texels_state(p.clone(), 0, 0, &[]), TextureState::Empty(p.clone()));
        assert_eq!(texels_state(p.clone(), 2, 1, &[1, 2, 3, 255]), TextureState::Empty(p.clone()));
        assert_eq!(texels_state(p.clone(), 2, 1, &[9, 9, 9, 255, 9, 9, 9, 0]), TextureState::Flat(p.clone(), [9, 9, 9]));
        assert_eq!(texels_state(p.clone(), 2, 1, &[9, 9, 9, 255, 9, 9, 8, 255]), TextureState::Ok(p, 2, 1));
    }

    #[test]
    fn a_texture_in_the_levels_folder_is_found_and_one_not_there_is_not() {
        if !Path::new("data/map/CL08").exists() {
            return;
        }
        assert!(matches!(check_material("CL08", "air_vane_box.bmp"), TextureState::Ok(..)), "{:?}", check_material("CL08", "air_vane_box.bmp"));
        assert_eq!(check_material("CL08", "no_such_texture_anywhere.bmp"), TextureState::NotFound);
    }

    // The audit of one level runs over the real data and finds what the game's own tests know
    #[test]
    fn rm12s_railing_texture_is_found_through_its_tga_twin() {
        if !Path::new("data/map/rm12").exists() {
            return;
        }
        let state = check_material("rm12", "rail_metal_opera_01.bmp");
        assert!(!matches!(state, TextureState::NotFound), "{state:?}");
    }

    #[test]
    fn auditing_cl08_reads_its_materials_and_its_mission() {
        let Ok(path) = crate::levels::find_level("CL08") else { return };
        let mut a = Audit::default();
        audit_level(&mut a, "CL08", &path, &["air_vane_box".to_string()]);
        assert!(a.levels.contains("CL08"));
        assert!(!a.details.is_empty(), "the vane box's faces are described");
        audit_missions(&mut a, &["cl08".to_string()]);
        assert!(a.missions > 0);
    }
}
