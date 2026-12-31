//! The environment file (.env) beside a later-engine level: its sky model, far plane, night flag and fog.
//! Text with XML-like tags, CRLF line ends; each value is a tag's text or a tag's quoted attribute.

use std::path::{Path, PathBuf};

/// Linear fog with its colour (0 to 255 per channel in the file)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
    pub colour: [u8; 3],
    pub layer_range: f32,
    pub layer_height: f32,
}

impl Fog {
    /// What the original's reader holds before it reads the file, kept when the file has no Fog tag: grey fog
    /// from 80 to 100 metres with a ground-layer band 90 metres out and 20 high
    pub const DEFAULT: Fog = Fog { near: 80.0, far: 100.0, colour: [128; 3], layer_range: 90.0, layer_height: 20.0 };
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Env {
    pub map_file: Option<String>,
    pub skybox: Option<String>,
    pub far_plane: Option<f32>,
    pub night: bool,
    pub fog: Option<Fog>,
}

/// The text between `<tag>` and `</tag>` (empty or missing gives None)
fn tag_text<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find('<')?;
    let value = text[start..end].trim();
    (!value.is_empty()).then_some(value)
}

/// The quoted value of `name = "..."` inside a tag
fn attribute(tag: &str, name: &str) -> Option<f32> {
    let key = format!("{name} = \"");
    let at = tag.find(&key)? + key.len();
    let end = at + tag[at..].find('"')?;
    tag[at..end].trim().parse().ok()
}

impl Env {
    /// The file's fog, or the original's default fog when the file has no Fog tag
    pub fn fog_or_default(&self) -> Fog {
        self.fog.unwrap_or(Fog::DEFAULT)
    }
}

pub fn parse(text: &str) -> Env {
    let fog = text.find("<Fog ").and_then(|at| {
        let tag = &text[at..at + text[at..].find('>')?];
        let channel = |name| attribute(tag, name).map(|v| v.clamp(0.0, 255.0) as u8);
        Some(Fog {
            near: attribute(tag, "Near")?,
            far: attribute(tag, "Far")?,
            colour: [channel("Red")?, channel("Green")?, channel("Blue")?],
            layer_range: attribute(tag, "LayerRange").unwrap_or(0.0),
            layer_height: attribute(tag, "LayerHeight").unwrap_or(0.0),
        })
    });
    Env {
        map_file: tag_text(text, "MapFileName").map(str::to_owned),
        skybox: tag_text(text, "SkyboxFileName").map(str::to_owned),
        far_plane: tag_text(text, "FarPlane").and_then(|v| v.parse().ok()),
        night: tag_text(text, "Night").is_some_and(|v| v == "1"),
        fog,
    }
}

fn file_name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The .env that belongs to a map: one in the map's folder or the folder above it (the folders differ in
/// case and name) whose MapFileName ends in the map's file name
pub fn find(map: &Path) -> Option<PathBuf> {
    let name = map.file_name()?.to_str()?;
    let folder = map.parent()?;
    let mut dirs = vec![folder.to_owned()];
    if let Some(above) = folder.parent() {
        dirs.push(above.to_owned());
        let siblings = std::fs::read_dir(above).ok()?;
        dirs.extend(siblings.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    dirs.dedup();
    dirs.iter().find_map(|dir| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("env")))
            .collect();
        files.sort();
        files.into_iter().find(|path| {
            let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
            parse(&text).map_file.is_some_and(|m| file_name_of(&m).eq_ignore_ascii_case(name))
        })
    })
}

/// The folders a level's model files are in: its mod's Model folder, its own folder, the install's Data/Model, then
/// every mod's Model folder
pub fn model_dirs(install: &Path, map: &Path) -> Vec<PathBuf> {
    asset_dirs(install, map, "Model", map.parent().map(Path::to_owned))
}

/// Where a level's sounds are looked for: its mod's folder, the base game's, then the other mods'
pub fn sound_dirs(install: &Path, map: &Path) -> Vec<PathBuf> {
    asset_dirs(install, map, "Sound", None)
}

fn asset_dirs(install: &Path, map: &Path, kind: &str, beside: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(relative) = map.strip_prefix(install) {
        let mut parts = relative.components();
        if let (Some(mods), Some(name)) = (parts.next(), parts.next()) {
            if mods.as_os_str().eq_ignore_ascii_case("Mods") {
                dirs.push(install.join(mods).join(name).join(kind));
            }
        }
    }
    dirs.extend(beside);
    dirs.push(install.join("Data").join(kind));
    // A mod's level may name a sky that only another mod ships
    if let Ok(mods) = std::fs::read_dir(install.join("Mods")) {
        let mut others: Vec<PathBuf> = mods.flatten().map(|e| e.path().join(kind)).collect();
        others.sort();
        dirs.extend(others);
    }
    dirs
}

/// A file by name, ignoring case, in the first of these folders that has it
pub fn find_file(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    let name = file_name_of(name);
    dirs.iter().find_map(|dir| {
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_str().is_some_and(|f| f.eq_ignore_ascii_case(name)))
            .map(|e| e.path())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GR_CASTLE: &str = "<EnvironmentFile>\r\n\t<VersionNumber>1.000000</VersionNumber>\r\n\t<MapFileName>m06_Castle\\m06_Castle.map</MapFileName>\r\n\t<SkyboxFileName>m06_castle_skybox.pob</SkyboxFileName>\r\n\t<FarPlane>120</FarPlane>\r\n\t<Night>1</Night>\r\n\t<Fog Near = \"100\" Far = \"120\" Red = \"4\" Green = \"4\" Blue = \"5\" LayerRange = \"90\" LayerHeight = \"15\"/>\r\n</EnvironmentFile>\r\n";

    #[test]
    fn env_reads_sky_far_plane_night_and_fog() {
        let e = parse(GR_CASTLE);
        assert_eq!(e.map_file.as_deref(), Some("m06_Castle\\m06_Castle.map"));
        assert_eq!(e.skybox.as_deref(), Some("m06_castle_skybox.pob"));
        assert_eq!(e.far_plane, Some(120.0));
        assert!(e.night);
        assert_eq!(
            e.fog,
            Some(Fog { near: 100.0, far: 120.0, colour: [4, 4, 5], layer_range: 90.0, layer_height: 15.0 })
        );
    }

    #[test]
    fn env_without_night_or_fog_has_neither_and_negative_near_is_kept() {
        let e = parse("<EnvironmentFile><FarPlane>50</FarPlane></EnvironmentFile>");
        assert_eq!((e.night, e.fog, e.far_plane), (false, None, Some(50.0)));
        let e = parse("<Fog Near = \"-10\" Far = \"100\" Red = \"100\" Green = \"109\" Blue = \"108\" LayerRange = \"90\" LayerHeight = \"15\"/>");
        assert_eq!(e.fog.unwrap().near, -10.0);
        assert_eq!(parse("<Night>0</Night>").night, false);
    }

    #[test]
    fn env_without_a_fog_tag_has_the_default_fog() {
        let e = parse("<EnvironmentFile><FarPlane>50</FarPlane></EnvironmentFile>");
        assert_eq!(e.fog, None);
        assert_eq!(e.fog_or_default(), Fog { near: 80.0, far: 100.0, colour: [128, 128, 128], layer_range: 90.0, layer_height: 20.0 });
        let own = Fog { near: 1.0, far: 2.0, colour: [3, 4, 5], layer_range: 6.0, layer_height: 7.0 };
        assert_eq!(Env { fog: Some(own), ..Env::default() }.fog_or_default(), own);
    }

    #[test]
    fn env_ignores_unknown_tags_and_blank_empty_tags() {
        let e = parse("<CMBitmap/>\n<DesertMap>1</DesertMap>\n<SkyboxFileName></SkyboxFileName>");
        assert_eq!(e, Env::default());
    }

    #[test]
    fn env_is_found_by_map_name_in_the_maps_folder_or_the_one_above_in_any_case() {
        let root = std::env::temp_dir().join(format!("rr-env-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (maps, env_dir) = (root.join("Map/mp03"), root.join("Map/MP03"));
        std::fs::create_dir_all(&maps).unwrap();
        std::fs::create_dir_all(&env_dir).unwrap();
        std::fs::write(maps.join("mp_kill_house.map"), b"").unwrap();
        std::fs::write(env_dir.join("other.env"), "<MapFileName>mp09\\mp_other.map</MapFileName>").unwrap();
        std::fs::write(env_dir.join("mp03_kill_house.env"), "<MapFileName>mp03\\MP_Kill_House.map</MapFileName>").unwrap();
        let found = find(&maps.join("mp_kill_house.map"));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.unwrap().file_name().unwrap(), "mp03_kill_house.env");
    }

    #[test]
    fn model_is_found_by_name_in_any_case_in_the_mods_model_folder() {
        let root = std::env::temp_dir().join(format!("rr-env-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let model = root.join("Mods/Origmiss/Model");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::create_dir_all(root.join("Mods/Origmiss/Map/m01")).unwrap();
        std::fs::write(model.join("M01_TV_Skybox.pob"), b"").unwrap();
        std::fs::create_dir_all(root.join("Mods/Other/Model")).unwrap();
        std::fs::write(root.join("Mods/Other/Model/Elsewhere.pob"), b"").unwrap();
        let dirs = model_dirs(&root, &root.join("Mods/Origmiss/Map/m01/m01.map"));
        let found = find_file(&dirs, "m01_tv_skybox.pob");
        let elsewhere = find_file(&dirs, "elsewhere.pob");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.unwrap().file_name().unwrap(), "M01_TV_Skybox.pob");
        assert!(find_file(&dirs, "missing.pob").is_none());
        assert!(elsewhere.is_some_and(|p| p.ends_with("Mods/Other/Model/Elsewhere.pob")));
    }

    #[test]
    fn every_env_in_the_later_engine_installs_reads_and_its_sky_model_reads() {
        let mut roots: Vec<PathBuf> = ["RR_LATER_GAME", "RR_LATER_GAME2"]
            .iter()
            .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
            .filter(|d| d.is_dir())
            .collect();
        if roots.is_empty() {
            eprintln!("SKIPPED: no RR_LATER_GAME install");
            return;
        }
        let (mut envs, mut skies, mut bad) = (0, 0, Vec::new());
        while let Some(root) = roots.pop() {
            let mut dirs = vec![root.clone()];
            while let Some(d) = dirs.pop() {
                for e in std::fs::read_dir(&d).unwrap().flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        dirs.push(p);
                    } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("env")) {
                        let env = parse(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
                        envs += 1;
                        if env.map_file.is_none() || env.far_plane.is_none() || env.fog.is_none() {
                            bad.push(format!("{}: missing map, far plane or fog", p.display()));
                        }
                        let map_dirs: Vec<PathBuf> = p.parent().into_iter().map(Path::to_owned).collect();
                        let model_dirs = model_dirs(&root, &map_dirs[0].join("x.map"));
                        if let Some(pob) = env.skybox.as_deref().and_then(|n| find_file(&model_dirs, n)) {
                            skies += 1;
                            if let Err(e) = crate::rse::map4::read_pob(&pob) {
                                bad.push(format!("{}: {e:#}", pob.display()));
                            }
                        }
                    }
                }
            }
        }
        eprintln!("{envs} env files, {skies} sky models read");
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        assert!(envs > 0);
    }
}
