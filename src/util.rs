//! Small helpers: a random number generator, vector arithmetic, and finding files in the game data.

use std::path::{Path, PathBuf};

/// The file in `dir` with this name and extension, whatever case they are in, from the game or
/// its mods
pub fn find_file(dir: &Path, stem: &str, ext: &str) -> Option<PathBuf> {
    crate::gamedata::resolve(&dir.join(format!("{stem}.{ext}")))
}

/// The file in `dir` with this name, whatever case it is in, from the game or its mods
pub fn find_named(dir: &Path, name: &str) -> Option<PathBuf> {
    crate::gamedata::resolve(&dir.join(name))
}

/// The file at `rel` under `dir`, each part of the path matched whatever its case (the data
/// mixes "English/" and "english/", and Linux tells them apart), from the game or its mods as
/// `gamedata::resolve` finds it. `rel` may use either slash.
pub fn find_path(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel: PathBuf = rel.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    crate::gamedata::resolve(&dir.join(rel))
}

/// A character model by the folder and name a kit or plan gives (`"TER"`, `"TER_security_a"`):
/// in that folder of `root` whatever its case, else in any folder of `root` (the data keeps
/// some models apart from the folder their kits name). A mod can bring a folder of the same name
/// with only its own models in it, so each is looked for by its whole path, through every mod and the game.
pub fn find_model(root: &Path, dir: &str, name: &str) -> Option<PathBuf> {
    find_model_among(root, dir, name, crate::gamedata::resolve, crate::gamedata::files)
}

// As `find_model`, with what finds a file and what lists a folder
fn find_model_among(root: &Path, dir: &str, name: &str, resolve: impl Fn(&Path) -> Option<PathBuf>, files: impl Fn(PathBuf) -> Vec<PathBuf>) -> Option<PathBuf> {
    let file = format!("{name}.crp");
    let in_dir = |d: &std::ffi::OsStr| resolve(&root.join(d).join(&file));
    in_dir(dir.as_ref()).or_else(|| {
        let mut dirs: Vec<PathBuf> = files(root.to_path_buf()).into_iter().filter(|p| p.is_dir()).collect();
        dirs.sort();
        dirs.iter().filter_map(|d| d.file_name()).find_map(in_dir)
    })
}

pub fn next_rng(r: &mut u64) -> u64 {
    *r ^= *r << 13;
    *r ^= *r >> 7;
    *r ^= *r << 17;
    *r
}

pub fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn mul3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn unit3(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

#[cfg(test)]
mod tests {
    use super::*;

    // The UI asks for "mp_team.RSB"; Black Ops ships "mp_team.rsb"
    #[test]
    fn a_file_is_found_whatever_the_case_of_its_name() {
        let dir = std::env::temp_dir().join(format!("rr-find-named-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mp_team.rsb"), b"").unwrap();
        assert_eq!(find_named(&dir, "mp_team.RSB"), Some(dir.join("mp_team.rsb")));
        assert_eq!(find_named(&dir, "mp_teams.rsb"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // The death cries are asked for as "English/tm_inc1.wav"; the folder is "english"
    #[test]
    fn a_path_is_found_whatever_the_case_of_each_part() {
        let dir = std::env::temp_dir().join(format!("rr-find-path-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("english")).unwrap();
        std::fs::write(dir.join("english").join("tm_inc1.wav"), b"").unwrap();
        assert_eq!(find_path(&dir, "English/TM_INC1.wav"), Some(dir.join("english").join("tm_inc1.wav")));
        assert_eq!(find_path(&dir, "english/tm_inc1.wav"), Some(dir.join("english").join("tm_inc1.wav")));
        assert_eq!(find_path(&dir, "English/tm_inc9.wav"), None);
        // The game's own files name paths with backslashes
        assert_eq!(find_path(&dir, "ENGLISH\\tm_inc1.WAV"), Some(dir.join("english").join("tm_inc1.wav")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A uniform mod brings a folder of the same name as the game's with only its own suits in it:
    // the game's suits, and one a kit names by the wrong folder, are still found
    #[test]
    fn a_mods_folder_of_the_same_name_does_not_hide_the_games_models() {
        let top = std::env::temp_dir().join(format!("rr-find-model-{}", std::process::id()));
        let (m, base) = (top.join("mod"), top.join("base"));
        std::fs::create_dir_all(m.join("character/team_a")).unwrap();
        std::fs::create_dir_all(base.join("character/Team_A")).unwrap();
        std::fs::write(m.join("character/team_a/Vest_a.CRP"), b"").unwrap();
        std::fs::write(base.join("character/Team_A/plain_a.CRP"), b"").unwrap();
        let layers = [m.clone(), base.clone()];
        let find = |dir: &str, name: &str| find_model_among(Path::new("data/character"), dir, name,
            |p| crate::gamedata::resolve_from(&layers, p), |d| crate::gamedata::list_from(&layers, d));
        assert_eq!(find("team_a", "vest_a"), Some(m.join("character/team_a/Vest_a.CRP")));
        assert_eq!(find("team_a", "plain_a"), Some(base.join("character/Team_A/plain_a.CRP")));
        assert_eq!(find("team_b", "plain_a"), Some(base.join("character/Team_A/plain_a.CRP")));
        assert_eq!(find("team_a", "other_a"), None);
        std::fs::remove_dir_all(&top).unwrap();
    }
}
