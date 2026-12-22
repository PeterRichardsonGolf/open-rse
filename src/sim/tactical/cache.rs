//! The nav mesh of a level kept on disk, so a level whose probes take long builds only once: one
//! file a level and walk grid (where a mission starts the squad decides the grid), in the user's
//! cache folder (never the game's data or the repository), named by a key over everything the
//! mesh is a function of. A missing, cut short, damaged or stale file
//! is built again and written over, without a word. The room records and the cover map are not
//! kept: they are quick to make, and the cover map is scanned in play. The folder holds at most
//! `FOLDER_BYTES`, and can be removed whole at any time (`rm -r ~/.cache/rogue-reborn/tactical`):
//! its maps are only built again.
//!
//! The file, little-endian: `RRTM`, `CACHE_VERSION` (u32), the build code's hash (u64), the key
//! (u64), the mesh's length (u64) and its FNV-1a (u64), then the mesh (`NavMesh::to_bytes`).

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::mesh::{Bounds, NavMesh};
use crate::sim::nav::Grid;
use crate::sim::Sim;

/// The file's layout: changed whenever the layout or what the mesh holds changes
pub const CACHE_VERSION: u32 = 1;
const MAGIC: [u8; 4] = *b"RRTM";
const HEADER: usize = 4 + 4 + 8 + 8 + 8 + 8;
/// Ours: the largest file read, well over the largest level's (about 7 MB), so a stray file of
/// a key's name is not read into memory whole
const MOST_BYTES: u64 = 64 << 20;
/// Ours: how much the folder keeps; past it the files used longest ago are removed. A bake of
/// every mission (`rrlab --tactical-bake`) takes about 330 MB, and has to fit, or what it keeps
/// first is gone by the time it ends.
const FOLDER_BYTES: u64 = 1 << 30;
/// Ours: how old a half-written file (`.part`) is before it is taken for one a process left when
/// it was stopped; a write takes well under a second
const PART_SECONDS: u64 = 60;

/// A hash of the source of the code that builds the mesh (written by build.rs over the files
/// `buildid::mesh_sources` finds), so a build whose mesh code changed never reads another
/// build's files
fn code() -> u64 {
    u64::from_str_radix(env!("RR_TACTICAL_CODE"), 16).unwrap_or(0)
}

/// FNV-1a, fed a piece at a time (`buildid::fnv` over the pieces run together)
pub(crate) struct Fnv(u64);

impl Fnv {
    pub(crate) fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn put(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub(crate) fn finish(&self) -> u64 {
        self.0
    }
}

/// The folder the files are kept in: `rogue-reborn/tactical` under `$XDG_CACHE_HOME`, else
/// `~/.cache`, else (on Windows) `%LOCALAPPDATA%`. None in the unit tests, which pass their own.
pub fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    dir_for(|name| std::env::var_os(name))
}

fn dir_for(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    let dir = |name: &str| var(name).map(PathBuf::from).filter(|d| d.is_absolute());
    let base = dir("XDG_CACHE_HOME").or_else(|| dir("HOME").map(|h| h.join(".cache"))).or_else(|| dir("LOCALAPPDATA"))?;
    Some(base.join("rogue-reborn").join("tactical"))
}

/// The file of `key` in `dir`
pub fn path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("{key:016x}.bin"))
}

/// The key of the mesh over `grid` in the level `sim` holds: FNV-1a over the file's version and
/// the build code's hash, the grid's fingerprint, the level's faces, materials and door leaves
/// with the body's params (`CollisionWorld::digest`), its portals' rooms and corners, and its
/// doors. Never how the doors stand now: the mesh's door tags come from fixed poses.
pub fn key(grid: &Grid, sim: &Sim) -> u64 {
    let mut h = Fnv::new();
    h.put(&MAGIC);
    h.put(&CACHE_VERSION.to_le_bytes());
    h.put(&code().to_le_bytes());
    h.put(&grid.fingerprint().to_le_bytes());
    sim.world.digest(&mut |b| h.put(b));
    let portals = &sim.level.portals.portals;
    h.put(&(portals.len() as u64).to_le_bytes());
    for p in portals {
        h.put(p.name.as_bytes());
        h.put(&[0]);
        h.put(&p.room.to_le_bytes());
        h.put(&p.opposite_room.to_le_bytes());
        h.put(&(p.coordinates.len() as u64).to_le_bytes());
        for v in &p.coordinates {
            for c in [v.x, v.y, v.z] {
                h.put(&c.to_bits().to_le_bytes());
            }
        }
    }
    h.put(&(sim.doors.len() as u64).to_le_bytes());
    for d in &sim.doors {
        h.put(format!("{d:?}").as_bytes());
        h.put(&[0]);
    }
    h.finish()
}

fn header(key: u64, len: u64, check: u64) -> [u8; HEADER] {
    let mut out = [0u8; HEADER];
    out[..4].copy_from_slice(&MAGIC);
    out[4..8].copy_from_slice(&CACHE_VERSION.to_le_bytes());
    out[8..16].copy_from_slice(&code().to_le_bytes());
    out[16..24].copy_from_slice(&key.to_le_bytes());
    out[24..32].copy_from_slice(&len.to_le_bytes());
    out[32..40].copy_from_slice(&check.to_le_bytes());
    out
}

/// The mesh over `grid` with the probed links of the level `sim` holds: read from the file of its
/// key in `dir` when that is there and whole, else built, and kept there (a cache that cannot be
/// written leaves the mesh as built). With none, built. With it, whether it was read.
pub fn mesh_in(sim: &Sim, grid: &Grid, dir: Option<&Path>) -> (NavMesh, bool) {
    let Some(dir) = dir else { return (NavMesh::with_probes(grid, sim), false) };
    let key = key(grid, sim);
    if let Some(mesh) = load(dir, key, grid, sim) {
        return (mesh, true);
    }
    let mesh = NavMesh::with_probes(grid, sim);
    let _ = save(dir, key, &mesh);
    (mesh, false)
}

/// Writes `mesh` as the file of `key` in `dir` (made if missing): to a file of its own first,
/// then moved into place, so a reader never sees half of it. Then the folder is tidied
/// (`prune`): the files of another version or build, half-written files left behind, and past
/// `FOLDER_BYTES` the files used longest ago are removed.
pub fn save(dir: &Path, key: u64, mesh: &NavMesh) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let body = mesh.to_bytes();
    let check = crate::buildid::fnv(&[&body]);
    let to = path(dir, key);
    let part = dir.join(format!("{key:016x}.{}.part", std::process::id()));
    let written = (|| {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(&header(key, body.len() as u64, check))?;
        f.write_all(&body)?;
        f.sync_all()
    })();
    if let Err(e) = written.and_then(|_| std::fs::rename(&part, &to)) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    prune(dir, &to, FOLDER_BYTES);
    Ok(())
}

/// Tidies `dir` after `kept` was written: removes the files another version or build wrote,
/// which no key of this build can name, and the half-written files older than `PART_SECONDS`;
/// then, while this build's files come to more than `most` bytes, the one used longest ago
/// (never `kept`). Only `*.bin` and `*.part` files are looked at.
fn prune(dir: &Path, kept: &Path, most: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let ours = &header(0, 0, 0)[..16];
    let now = std::time::SystemTime::now();
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        let Ok(meta) = e.metadata() else { continue };
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
        if ext == "part" {
            let age = meta.modified().ok().and_then(|t| now.duration_since(t).ok());
            if age.is_some_and(|a| a.as_secs() >= PART_SECONDS) {
                let _ = std::fs::remove_file(&p);
            }
            continue;
        }
        if ext != "bin" {
            continue;
        }
        let mut start = [0u8; 16];
        let stale = std::fs::File::open(&p).and_then(|mut f| f.read_exact(&mut start)).map_or(true, |_| start[..] != *ours);
        if stale {
            let _ = std::fs::remove_file(&p);
        } else {
            // When it was last read or written: `load` touches what it reads
            files.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), meta.len(), p));
        }
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    // The oldest first; ties by name, so the order is the same on every machine
    files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    for (_, len, p) in files {
        if total <= most {
            break;
        }
        if p != kept && std::fs::remove_file(&p).is_ok() {
            total -= len;
        }
    }
}

/// The mesh in the file of `key` in `dir`, built over `grid` in the level `sim` holds: none when
/// the file is missing, larger than `MOST_BYTES`, cut short, of another version, build or key,
/// damaged, or not a mesh within the grid's places and the level's portals, doors and ladders.
/// A file read is marked used now, so the folder keeps it over those used longer ago.
pub fn load(dir: &Path, key: u64, grid: &Grid, sim: &Sim) -> Option<NavMesh> {
    let file = std::fs::File::open(path(dir, key)).ok()?;
    if file.metadata().ok()?.len() > MOST_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    (&file).take(MOST_BYTES + 1).read_to_end(&mut bytes).ok()?;
    let (head, body) = (bytes.get(..HEADER)?, bytes.get(HEADER..)?);
    let want = header(key, body.len() as u64, 0);
    if head[..32] != want[..32] {
        return None;
    }
    let check = u64::from_le_bytes(head[32..40].try_into().ok()?);
    if crate::buildid::fnv(&[body]) != check {
        return None;
    }
    let mesh = NavMesh::from_bytes(body, &Bounds::of(grid, sim))?;
    let _ = file.set_modified(std::time::SystemTime::now());
    Some(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::tactical::mesh::LinkKind;
    use crate::sim::tactical::Tactical;

    fn demo() -> (Sim, Grid) {
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let grid = crate::net::tactics::Navigation::for_map(&sim, "demo", None).grid;
        (sim, grid)
    }

    /// The squad's grid of level `name`, or none without its data
    fn level(name: &str) -> Option<(Sim, Grid)> {
        let path = format!("data/map/{name}/{name}.map");
        if !Path::new(&path).exists() {
            eprintln!("SKIPPED: no {path}");
            return None;
        }
        let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let grid = crate::net::tactics::Navigation::for_squad(&sim, &path, None).grid;
        Some((sim, grid))
    }

    fn same(a: &Tactical, b: &Tactical) {
        assert!(a.mesh == b.mesh, "the meshes differ");
        assert_eq!(a.mesh.fingerprint(), b.mesh.fingerprint());
        assert_eq!(a.rooms.fingerprint(), b.rooms.fingerprint());
        assert_eq!(a.fingerprint(), b.fingerprint());
    }

    #[test]
    fn the_unit_tests_never_touch_the_users_cache() {
        assert!(dir().is_none());
        let with = |vars: &[(&str, &str)]| {
            let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            dir_for(|name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.into()))
        };
        assert_eq!(with(&[("XDG_CACHE_HOME", "/x/cache"), ("HOME", "/h")]), Some(PathBuf::from("/x/cache/rogue-reborn/tactical")));
        assert_eq!(with(&[("XDG_CACHE_HOME", "relative"), ("HOME", "/h")]), Some(PathBuf::from("/h/.cache/rogue-reborn/tactical")));
        assert_eq!(with(&[]), None);
    }

    #[test]
    fn a_saved_map_loads_with_the_same_fingerprints() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        let fresh = Tactical::build_in(&sim, &grid, None);
        let first = Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(!first.cached, "nothing to load the first time");
        assert!(path(dir.path(), key(&grid, &sim)).exists(), "written");
        let again = Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(again.cached, "loaded the second time");
        same(&fresh, &first);
        same(&fresh, &again);
        // As a file, straight
        let mesh = load(dir.path(), key(&grid, &sim), &grid, &sim).expect("loads");
        assert!(mesh == fresh.mesh);
    }

    #[test]
    fn a_cached_level_loads_as_it_builds() {
        // A level with probes tagged with doorways and swinging leaves, and pane links
        for name in ["cl04", "rm05"] {
            let Some((sim, grid)) = level(name) else { continue };
            let dir = tempfile::tempdir().unwrap();
            let fresh = Tactical::build_in(&sim, &grid, None);
            assert!(fresh.mesh.links.iter().any(|l| matches!(l.kind, crate::sim::tactical::mesh::LinkKind::Probe { .. })));
            let first = Tactical::build_in(&sim, &grid, Some(dir.path()));
            let again = Tactical::build_in(&sim, &grid, Some(dir.path()));
            assert!(!first.cached && again.cached, "{name}");
            same(&fresh, &again);
            println!("{name}: built {:.1} ms, loaded {:.1} ms", first.built_ms, again.built_ms);
        }
    }

    #[test]
    fn a_file_of_another_version_is_rebuilt() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        let fresh = Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        let file = path(dir.path(), k);
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[4..8].copy_from_slice(&(CACHE_VERSION + 1).to_le_bytes());
        std::fs::write(&file, &bytes).unwrap();
        assert!(load(dir.path(), k, &grid, &sim).is_none());
        let rebuilt = Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(!rebuilt.cached);
        same(&fresh, &rebuilt);
        // and written over, so the next load reads it
        assert!(load(dir.path(), k, &grid, &sim).is_some());
        // Another build's file is rebuilt as well
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[8] ^= 1;
        std::fs::write(&file, &bytes).unwrap();
        assert!(load(dir.path(), k, &grid, &sim).is_none());
    }

    #[test]
    fn a_cut_short_file_is_rebuilt() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        let fresh = Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        let file = path(dir.path(), k);
        let bytes = std::fs::read(&file).unwrap();
        for cut in [0, 3, HEADER - 1, HEADER, HEADER + 7, bytes.len() / 2, bytes.len() - 1] {
            std::fs::write(&file, &bytes[..cut]).unwrap();
            assert!(load(dir.path(), k, &grid, &sim).is_none(), "cut at {cut}");
            let rebuilt = Tactical::build_in(&sim, &grid, Some(dir.path()));
            assert!(!rebuilt.cached, "cut at {cut}");
            same(&fresh, &rebuilt);
        }
    }

    #[test]
    fn a_damaged_file_is_rebuilt() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        let fresh = Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        let file = path(dir.path(), k);
        let bytes = std::fs::read(&file).unwrap();
        for at in [HEADER, HEADER + 9, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[at] ^= 0x40;
            std::fs::write(&file, &bad).unwrap();
            assert!(load(dir.path(), k, &grid, &sim).is_none(), "byte {at}");
            let rebuilt = Tactical::build_in(&sim, &grid, Some(dir.path()));
            assert!(!rebuilt.cached);
            same(&fresh, &rebuilt);
        }
        // A file of another key under this key's name is not read either
        std::fs::copy(&file, path(dir.path(), k ^ 1)).unwrap();
        assert!(load(dir.path(), k ^ 1, &grid, &sim).is_none());
    }

    #[test]
    fn a_body_that_is_no_mesh_is_not_read() {
        let (sim, grid) = demo();
        let mesh = NavMesh::with_probes(&grid, &sim);
        let body = mesh.to_bytes();
        let bounds = Bounds::of(&grid, &sim);
        assert!(NavMesh::from_bytes(&body, &bounds).is_some_and(|m| m == mesh));
        // A grid of another size, and trailing bytes
        assert!(NavMesh::from_bytes(&body, &Bounds { places: grid.len() + 1, ..bounds }).is_none());
        let mut longer = body.clone();
        longer.push(0);
        assert!(NavMesh::from_bytes(&longer, &bounds).is_none());
        // Every cut is refused, never a panic
        for cut in 0..body.len().min(4096) {
            assert!(NavMesh::from_bytes(&body[..cut], &bounds).is_none(), "cut at {cut}");
        }
    }

    #[test]
    fn another_map_has_another_key() {
        let (sim, grid) = demo();
        let k = key(&grid, &sim);
        assert_eq!(k, key(&grid, &demo().0), "the same level, the same key");
        // Another walk grid (seeded elsewhere, so its places are numbered from there)
        let other = crate::sim::nav::Grid::new(&sim.world, &sim.level, &sim.visibility, &[([300.0, 0.0, 300.0], sim.world.floor_rooms([300.0, 0.0, 300.0]))]);
        assert_ne!(other.fingerprint(), grid.fingerprint(), "another grid");
        assert_ne!(key(&other, &sim), k);
        // Another body
        let mut bigger = demo().0;
        bigger.world = crate::collision::CollisionWorld::from_map(&bigger.level, crate::collision::Params { radius: sim.world.params().radius + 1.0, ..*sim.world.params() });
        assert_ne!(key(&grid, &bigger), k);
        // Another level's geometry
        let mut map = crate::demo::map();
        let moved = crate::collision::CollisionWorld::from_map(&{
            if let Some(v) = map.geometries.objects.iter_mut().flat_map(|o| o.vertices.iter_mut()).next() {
                v.y += 1.0;
            }
            map
        }, *sim.world.params());
        let mut elsewhere = demo().0;
        elsewhere.world = moved;
        assert_ne!(key(&grid, &elsewhere), k);
        // A real level: a door renamed, a portal moved, a pane broken
        if let Some((sim, grid)) = level("cl04") {
            let k = key(&grid, &sim);
            let again = || crate::net::setup::build_sim(&crate::net::proto::Setup { map: "data/map/cl04/cl04.map".into(), ..crate::net::lab::demo_setup() }).unwrap();
            let mut renamed = again();
            renamed.doors[0].name.push('x');
            assert_ne!(key(&grid, &renamed), k);
            let mut moved = again();
            moved.doors[0].origin[0] += 1.0;
            assert_ne!(key(&grid, &moved), k);
            let mut broken = again();
            if let Some(name) = broken.panes.first().map(|p| p.name.clone()) {
                broken.world.switch_off(&name);
                assert_ne!(key(&grid, &broken), k);
            }
            // How the doors stand now is not in it
            let mut open = again();
            open.set_doors_open(1.0);
            assert_eq!(key(&grid, &open), k);
        }
    }

    #[test]
    fn old_files_are_removed_when_one_is_written() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        // A file another build wrote, and one of this build for another level
        let mut old = std::fs::read(path(dir.path(), k)).unwrap();
        old[8] ^= 1;
        std::fs::write(path(dir.path(), 1), &old).unwrap();
        std::fs::copy(path(dir.path(), k), path(dir.path(), 2)).unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"kept").unwrap();
        std::fs::remove_file(path(dir.path(), k)).unwrap();
        Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(!path(dir.path(), 1).exists(), "another build's file is gone");
        assert!(path(dir.path(), 2).exists() && path(dir.path(), k).exists());
        assert!(dir.path().join("notes.txt").exists(), "only our files are looked at");
    }
    #[test]
    fn a_file_naming_what_the_level_has_not_is_not_read() {
        // A level with a doorway link, a probe through a door and a ladder link, each named one
        // past the level's own
        let Some((sim, grid)) = level("cl04") else { return };
        let mesh = NavMesh::with_probes(&grid, &sim);
        let bounds = Bounds::of(&grid, &sim);
        let mut checked = 0;
        for k in 0..mesh.links.len() {
            let past = match mesh.links[k].kind {
                LinkKind::Doorway(_) => LinkKind::Doorway(bounds.portals as u32),
                LinkKind::Probe { door: Some(_), swing } => LinkKind::Probe { door: Some(bounds.portals as u32), swing },
                LinkKind::Probe { door, swing: Some(_) } => LinkKind::Probe { door, swing: Some(bounds.doors as u32) },
                LinkKind::Ladder { up, .. } => LinkKind::Ladder { ladder: bounds.ladders, up },
                _ => continue,
            };
            let mut bad = mesh.clone();
            bad.links[k].kind = past;
            assert!(NavMesh::from_bytes(&bad.to_bytes(), &bounds).is_none(), "{past:?}");
            checked += 1;
        }
        assert!(checked > 0);
        // A place a polygon holds that is another's
        let mut bad = mesh.clone();
        let p = (0..bad.polys.len()).find(|&p| bad.polys[p].cells.len() > 1).expect("a polygon of two places");
        let q = (p + 1) % bad.polys.len();
        bad.polys[p].cells[0] = bad.polys[q].cells[0];
        assert!(NavMesh::from_bytes(&bad.to_bytes(), &bounds).is_none());
    }

    #[test]
    fn a_file_too_large_is_not_read() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        let file = std::fs::OpenOptions::new().write(true).open(path(dir.path(), k)).unwrap();
        file.set_len(MOST_BYTES + 1).unwrap();
        assert!(load(dir.path(), k, &grid, &sim).is_none());
        let rebuilt = Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(!rebuilt.cached);
        assert!(std::fs::metadata(path(dir.path(), k)).unwrap().len() < MOST_BYTES, "written over");
    }

    #[test]
    fn half_written_files_left_behind_are_removed() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("0000000000000001.4242.part"), dir.path().join("0000000000000002.4243.part"));
        std::fs::write(&old, b"half").unwrap();
        std::fs::write(&new, b"half").unwrap();
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(PART_SECONDS + 5);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        Tactical::build_in(&sim, &grid, Some(dir.path()));
        assert!(!old.exists(), "a stopped write's file is removed");
        assert!(new.exists(), "one being written now is not");
    }

    #[test]
    fn past_its_size_the_folder_keeps_the_files_used_last() {
        let (sim, grid) = demo();
        let dir = tempfile::tempdir().unwrap();
        Tactical::build_in(&sim, &grid, Some(dir.path()));
        let k = key(&grid, &sim);
        let ours = path(dir.path(), k);
        let size = std::fs::metadata(&ours).unwrap().len();
        // Three more files of this build, used one, two and three hours ago
        let hours = |h: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(h * 3600);
        for (n, h) in [(1u64, 3), (2, 2), (3, 1)] {
            std::fs::copy(&ours, path(dir.path(), n)).unwrap();
            std::fs::File::options().write(true).open(path(dir.path(), n)).unwrap().set_modified(hours(h)).unwrap();
        }
        // Room for three: the oldest goes, the newest and the one just written stay
        prune(dir.path(), &ours, 3 * size);
        assert!(!path(dir.path(), 1).exists());
        assert!(path(dir.path(), 2).exists() && path(dir.path(), 3).exists() && ours.exists());
        // A read marks a file used: read now, the one written is kept over the older two
        std::fs::File::options().write(true).open(&ours).unwrap().set_modified(hours(5)).unwrap();
        assert!(load(dir.path(), k, &grid, &sim).is_some());
        prune(dir.path(), &path(dir.path(), 3), size * 2);
        assert!(ours.exists() && path(dir.path(), 3).exists() && !path(dir.path(), 2).exists());
    }
}
