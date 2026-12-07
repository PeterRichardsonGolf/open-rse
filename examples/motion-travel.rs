use rogue_reborn::motion;
use std::path::Path;

/// The frames, key interval and per-frame root travel (x, y, z) of motions whose names start with a prefix:
/// `motion-travel PREFIX`
fn main() -> anyhow::Result<()> {
    let prefix = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    let mut files: Vec<_> = std::fs::read_dir("data/motion")?.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dam"))).collect();
    files.sort();
    let mut last = String::new();
    for f in files {
        let stem = f.file_stem().unwrap().to_string_lossy().to_lowercase();
        if !stem.starts_with(&prefix) || stem == last {
            continue;
        }
        last = stem.clone();
        let m = motion::read(Path::new(&f))?;
        let hips: Vec<f32> = m.keys.iter().map(|k| k.root[1]).collect();
        println!("{stem:14} frames {:4} velocity {:?} hips y {:.0}..{:.0}", m.frames, m.velocity, hips.iter().cloned().fold(f32::MAX, f32::min), hips.iter().cloned().fold(f32::MIN, f32::max));
    }
    Ok(())
}
