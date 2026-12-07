//! Finding texture files in the game data and loading them.

use std::path::{Path, PathBuf};
use std::collections::HashMap;
use rogue_reborn::{cxp, map, rsb, tga};
use crate::opengl::*;

// Whether a material filename ends in ".tga", in any case (without allocating, as this runs
// for every part of every character each frame)
pub fn is_tga(material: &str) -> bool {
    let name = material.as_bytes();
    name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".tga")
}

// Load the texture for a material name such as "art_h_torso.bmp" from a
// character directory (`characters::texture_file` says which file that is)
pub fn load_character_texture(dir: &Path, material: &str) -> Option<u32> {
    let path = rogue_reborn::sim::characters::texture_file(dir, material)?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga")) {
        let t = tga::read(&path).ok()?;
        upload_world_rgba_to_gl(t.width, t.height, &t.rgba)
    } else {
        upload_world_rsb_to_gl(&rsb::read(&path).ok()?)
    }
}

pub fn ensure_texture(
    materials: &map::Materials,
    mat_index: usize,
    map_num: &str,
    cache: &mut HashMap<String, Option<u32>>,
) -> Option<u32> {
    if mat_index >= materials.materials.len() {
        return None;
    }
    let filename = &materials.materials[mat_index].filename;
    if let Some(id) = cache.get(filename) {
        return *id;
    }

    // A texture that is missing or unreadable is remembered too: looking for it lists two
    // directories, and doing that for every face group every frame took 30 ms on rm12
    let key = properties().get(filename).and_then(|p| p.color_key);
    let tex_id = resolve_texture_path(map_num, filename)
        .and_then(|resolved| rsb::read(&resolved).ok())
        .and_then(|rsb_tex| match key {
            // Drawn cut out, like the rest of the opaque pass
            Some(key) => upload_world_rgba_to_gl(rsb_tex.width, rsb_tex.height, &rsb_tex.to_rgba8_keyed(key)),
            None => upload_world_rsb_to_gl(&rsb_tex),
        });
    cache.insert(filename.clone(), tex_id);
    tex_id
}

/// The game's texture properties (data/texture/Rommel.CXP), read once
fn properties() -> &'static cxp::TextureProperties {
    static PROPERTIES: std::sync::OnceLock<cxp::TextureProperties> = std::sync::OnceLock::new();
    PROPERTIES.get_or_init(cxp::TextureProperties::load)
}

// Find an on-disk RSB path by searching map-local and shared texture dirs,
// converting MAP's .bmp references to .RSB/.rsb.
pub fn resolve_texture_path(map_num: &str, material_filename: &str) -> Option<PathBuf> {
    resolve_texture_in(Path::new("data"), map_num, material_filename)
}

// The same, under a data folder `root`
fn resolve_texture_in(root: &Path, map_num: &str, material_filename: &str) -> Option<PathBuf> {
    // Preserve any subdirectories from the material filename (e.g., "faces/foo.bmp"). The
    // MAP separates them with "\", which is not a separator here.
    let material_filename = material_filename.replace('\\', "/");
    let rel = Path::new(&material_filename);

    // Texture name without extension (MAP refers to .bmp)
    let stem = rel.file_stem()?.to_string_lossy().into_owned();


    // File names differ in case from the MAP's (the data comes from a
    // case-insensitive filesystem), and .tga materials are stored as
    // "TGA<name>.rsb". So is rm12's catwalk railing, a .bmp material with no
    // "<name>.rsb" (the only one), which the original draws: for other
    // materials the "TGA" file is looked for only once the plain one is not found.
    let (plain, tga) = (format!("{stem}.rsb").to_lowercase(), format!("tga{stem}.rsb").to_lowercase());
    let rounds = if is_tga(&material_filename) { vec![vec![plain, tga]] } else { vec![vec![plain], vec![tga]] };
    // A folder that is not in the data (CL08's "3dsmax2.5\maps\", from the artist's machine)
    // is dropped: the texture is then looked for by its name alone
    let parent = rel.parent().unwrap_or(Path::new(""));
    let (map_dir, texture_dir) = (root.join("map").join(map_num), root.join("texture"));
    let mut search = vec![map_dir.join(parent), texture_dir.join(parent)];
    if parent != Path::new("") {
        search.extend([map_dir, texture_dir]);
    }
    let dirs: Vec<Vec<(String, PathBuf)>> = search
        .iter()
        .filter_map(|dir| rogue_reborn::gamedata::read_dir(dir).ok())
        .map(|entries| entries.flatten().map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path())).collect())
        .collect();

    for wanted in &rounds {
        for names in &dirs {
            for want in wanted {
                if let Some((_, path)) = names.iter().find(|(n, _)| n == want) {
                    return Some(path.clone());
                }
            }
        }
    }

    None
}

// Whether a .tga material's texture has mostly in-between alpha (a shadow, a glow), as
// opposed to pixels that are nearly all solid or clear (a wheel's face). Soft sprites are
// blended; the others are cut out, since a blended sprite does not write depth.
pub fn has_soft_alpha(map_num: &str, material_filename: &str) -> bool {
    let Some(tex) = resolve_texture_path(map_num, material_filename).and_then(|p| rsb::read(&p).ok()) else { return false };
    let seen: Vec<u8> = tex.to_rgba8().into_iter().skip(3).step_by(4).filter(|&a| a > 15).collect();
    seen.iter().filter(|&&a| a < 240).count() * 2 > seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    // rm12's catwalk railing is a .bmp material whose only texture is "TGArail_metal_opera_01.rsb"
    #[test]
    fn a_bmp_material_falls_back_to_its_tga_texture() {
        if !Path::new("data/map/rm12").exists() {
            return;
        }
        let path = resolve_texture_path("rm12", "rail_metal_opera_01.bmp").expect("the railing's texture");
        assert!(path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("TGArail_metal_opera_01.rsb")), "{path:?}");
    }

    // CL08's ceiling lights are named "3dsmax2.5\maps\08_cielinglight_off.bmp", a folder on the
    // artist's machine; the texture is in the map's own folder
    #[test]
    fn a_material_in_a_folder_that_is_not_there_is_found_by_its_name() {
        let root = std::env::temp_dir().join(format!("rr-texture-path-{}", std::process::id()));
        let map = root.join("map").join("CL08");
        std::fs::create_dir_all(&map).unwrap();
        std::fs::create_dir_all(root.join("texture").join("faces")).unwrap();
        std::fs::write(map.join("08_cielinglight_off.rsb"), b"").unwrap();
        std::fs::write(root.join("texture").join("faces").join("Face_1.RSB"), b"").unwrap();
        let found = resolve_texture_in(&root, "CL08", "3dsmax2.5\\maps\\08_cielinglight_off.bmp");
        assert_eq!(found, Some(map.join("08_cielinglight_off.rsb")));
        // A folder that is there is still used
        let found = resolve_texture_in(&root, "CL08", "faces\\face_1.bmp");
        assert_eq!(found, Some(root.join("texture").join("faces").join("Face_1.RSB")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
