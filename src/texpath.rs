//! Finding the texture file of a material in the game data, and the texels a level's face is
//! drawn with. The renderer (src/textures.rs) and the map audit (`mapaudit`) both look through
//! here, so that the audit sees what the game sees.

use std::path::{Path, PathBuf};
use crate::{cxp, rsb};

// Whether a material filename ends in ".tga", in any case (without allocating, as this runs
// for every part of every character each frame)
pub fn is_tga(material: &str) -> bool {
    let name = material.as_bytes();
    name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".tga")
}

// Find an on-disk RSB path by searching map-local and shared texture dirs,
// converting MAP's .bmp references to .RSB/.rsb.
pub fn resolve_texture_path(map_num: &str, material_filename: &str) -> Option<PathBuf> {
    resolve_texture_in(Path::new("data"), map_num, material_filename)
}

// The same, under a data folder `root`
pub fn resolve_texture_in(root: &Path, map_num: &str, material_filename: &str) -> Option<PathBuf> {
    resolve_texture_over(None, root, map_num, material_filename)
}

/// The files visible in a texture folder, in merged name order.
pub fn texture_folder(dirs: Option<&[PathBuf]>, dir: &Path) -> Vec<PathBuf> {
    match dirs {
        Some(dirs) => crate::gamedata::list_from(dirs, dir),
        None => crate::gamedata::list(dir),
    }
}

// Find the matching entry in the map-local and shared texture folders.
pub fn resolve_texture_over(dirs: Option<&[PathBuf]>, root: &Path, map_num: &str, material_filename: &str) -> Option<PathBuf> {
    // Preserve any subdirectories from the material filename (e.g., "faces/foo.bmp"). The
    // MAP separates them with "\", which is not a separator here.
    let material_filename = material_filename.replace('\\', "/");
    let rel = Path::new(&material_filename);

    // Texture name without extension (MAP refers to .bmp)
    let stem = rel.file_stem()?.to_string_lossy().into_owned();


    // File names differ in case from the MAP's (the data comes from a
    // case-insensitive filesystem), and .tga materials are stored as
    // "TGA<name>.rsb". The game loads a .tga material from that file alone:
    // some maps (cl11's trees, plants and balusters) also hold an opaque
    // "<name>.rsb" twin, which is never used. rm12's catwalk railing is a .bmp
    // material with no "<name>.rsb" (the only one), which the original draws:
    // for .bmp materials the "TGA" file is looked for only once the plain one is
    // not found.
    let (plain, tga) = (format!("{stem}.rsb"), format!("TGA{stem}.rsb"));
    let rounds = if is_tga(&material_filename) { vec![tga] } else { vec![plain, tga] };
    // A folder that is not in the data (CL08's "3dsmax2.5\maps\", from the artist's machine)
    // is dropped: the texture is then looked for by its name alone
    let parent = rel.parent().unwrap_or(Path::new(""));
    let (map_dir, texture_dir) = (root.join("map").join(map_num), root.join("texture"));
    let mut search = vec![map_dir.join(parent), texture_dir.join(parent)];
    if parent != Path::new("") {
        search.extend([map_dir, texture_dir]);
    }
    rounds.iter().find_map(|name| {
        search.iter().find_map(|dir| crate::gamedata::find_listed_file(dir, name, dirs))
    })
}

/// The texels a level's face is drawn with, from its texture and the material's colour key.
/// A palette picture's fourth bytes are no alpha (the files hold 0 in nearly every entry and
/// flags such as 130, 191 and 255 in a few), so its colours are all solid and only the key is
/// clear. Taken as alpha they hid every face drawn with such a texture: CL08's terminal walls,
/// hangar walls and doors, and the later frames of an animation (the marble water and the pool).
/// A picture with no palette keeps its own alpha.
pub fn level_texels(tex: &rsb::Rsb, key: Option<[u8; 3]>) -> Vec<u8> {
    match key {
        // Drawn cut out, like the rest of the opaque pass
        Some(key) => tex.to_rgba8_keyed_solid(key),
        None => tex.to_rgba8_palette_solid(),
    }
}

pub fn frame_name(props: &cxp::TextureProperties, material: &str, time: f32) -> String {
    match props.get(material).and_then(|p| p.animated.as_ref()) {
        Some(a) => match a.frame_at(time) {
            0 => material.to_string(),
            k => a.frames[k - 1].clone(),
        },
        None => material.to_string(),
    }
}

/// The game's texture properties (data/texture/Rommel.CXP), read again when the install, the mods
/// or the campaign in use change (`gamedata::changes`)
pub fn properties() -> std::sync::Arc<cxp::TextureProperties> {
    static PROPERTIES: crate::gamedata::ByChanges<cxp::TextureProperties> = crate::gamedata::ByChanges::new();
    PROPERTIES.get(cxp::TextureProperties::load_or_warn)
}


/// The texture file a model (a gun, a charge, an object) is drawn with, one to a model: that of
/// the material most of its faces use, in data/texture: "<name>.rsb", or "TGA<name>.rsb", as the
/// game keeps a .tga material's (the shotgun's spas12_000.tga is TGAspas12_000.rsb)
pub fn model_texture(model: &crate::map::Model) -> Option<PathBuf> {
    let mut uses: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for od in model.geometries.objects.iter().flat_map(|o| &o.object_datas) {
        *uses.entry(od.material).or_default() += od.faces.face_indices.len();
    }
    let main = uses.iter().max_by_key(|(m, n)| (**n, std::cmp::Reverse(**m))).map_or(0, |(m, _)| *m as usize);
    let material = &model.materials.materials.get(main).or(model.materials.materials.first())?.filename;
    let stem = Path::new(material).file_stem()?.to_string_lossy().to_string();
    let dir = Path::new("data/texture");
    crate::util::find_file(dir, &stem, "rsb").or_else(|| crate::util::find_file(dir, &format!("TGA{stem}"), "rsb"))
}
