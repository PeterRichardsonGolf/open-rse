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
/// some models apart from the folder their kits name)
pub fn find_model(root: &Path, dir: &str, name: &str) -> Option<PathBuf> {
    find_named(root, dir).and_then(|d| find_file(&d, name, "crp")).or_else(|| {
        let mut dirs: Vec<PathBuf> = crate::gamedata::files(root).into_iter().filter(|p| p.is_dir()).collect();
        dirs.sort();
        dirs.iter().find_map(|d| find_file(d, name, "crp"))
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
}
