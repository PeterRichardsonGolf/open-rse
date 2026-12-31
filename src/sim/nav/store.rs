//! The squad's walk grid of a level kept on disk, so that it is made only once: one file a level,
//! its doors as they stand and where its teams start, in `rogue-reborn/grid` of the user's cache
//! folder, beside the tactical maps' (`tactical::cache`), named by a key over everything the grid
//! is made from, the code among it by a number kept by hand (`GRID_RULES`). A missing, cut short,
//! damaged or older file is built again and written over, without a word. The folder holds at
//! most `FOLDER_BYTES` and can be removed whole at any time.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::*;
use crate::sim::tactical::cache::{self, Fnv};

/// The file's layout
pub const FILE_VERSION: u32 = 1;
/// The rules the grid is built by, counted by hand: raised when the same level gives another
/// grid. The test `the_grids_are_as_the_table_has_them` says when.
pub const GRID_RULES: u32 = 2;

const MAGIC: [u8; 4] = *b"RRGD";
/// The magic, `FILE_VERSION`, `GRID_RULES`, the key, the body's length and its FNV-1a
const HEADER: usize = 4 + 4 + 8 + 8 + 8 + 8;
/// A file limit of the engine: the largest file read, well over the largest level's
const MOST_BYTES: u64 = 64 << 20;
/// A file limit of the engine: the most a body is unpacked to, well over a grid of `MAX_PLACES` places
const MOST_UNPACKED: usize = 256 << 20;
/// A file limit of the engine: how much the folder keeps, as the tactical maps' folder; past it the files used longest
/// ago are removed
const FOLDER_BYTES: u64 = 1 << 30;

/// The folder the files are kept in: `grid` beside the tactical maps' (`tactical::cache::dir`).
/// None in the unit tests, which pass their own.
pub fn dir() -> Option<PathBuf> {
    cache::dir()?.parent().map(|d| d.join("grid"))
}

/// Text written straight into the key, so that none of it is held
struct Text<'a>(&'a mut Fnv);

impl std::fmt::Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.put(s.as_bytes());
        Ok(())
    }
}

/// The key of the squad's grid built of these: FNV-1a over `FILE_VERSION`, `GRID_RULES`, the
/// world as it stands (`CollisionWorld::grid_digest`: every face, the doors as they are, the
/// body's measures and the rules in force), the rooms, the doorways, the level's own starts and
/// the teams' with their rooms, the ladders and the wall strips
pub fn key(world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> u64 {
    use std::fmt::Write;
    let mut h = Fnv::new();
    h.put(&MAGIC);
    h.put(&FILE_VERSION.to_le_bytes());
    h.put(&u64::from(GRID_RULES).to_le_bytes());
    world.grid_digest(&mut |b| h.put(b));
    h.put(visibility.canon().as_bytes());
    // (Each part ends where the next's name begins)
    let _ = write!(Text(&mut h), "rooms {:?} seeds {seeds:?} own {own:?} ladders {ladders:?} strips {sht:?}", map.rooms());
    h.finish()
}

fn header(key: u64, len: u64, check: u64) -> [u8; HEADER] {
    let mut out = [0u8; HEADER];
    out[..4].copy_from_slice(&MAGIC);
    out[4..8].copy_from_slice(&FILE_VERSION.to_le_bytes());
    out[8..16].copy_from_slice(&u64::from(GRID_RULES).to_le_bytes());
    out[16..24].copy_from_slice(&key.to_le_bytes());
    out[24..32].copy_from_slice(&len.to_le_bytes());
    out[32..40].copy_from_slice(&check.to_le_bytes());
    out
}

/// `Grid::for_squad_with`, read from the file of its key in `dir` when that is there and whole,
/// else built and kept there (a folder that cannot be written leaves the grid as built). With
/// none, built. With it, whether it was read.
#[allow(clippy::too_many_arguments)]
pub fn squad_grid_in(dir: Option<&Path>, world: &CollisionWorld, map: &dyn Level, visibility: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>) -> (Grid, bool) {
    let build = || Grid::for_squad_with(world, map, visibility, seeds, own, ladders, sht);
    let Some(dir) = dir else { return (build(), false) };
    let key = key(world, map, visibility, seeds, own, ladders, sht);
    if let Some(grid) = load(dir, key, sht) {
        return (grid, true);
    }
    let grid = build();
    let body = to_bytes(&grid);
    let head = header(key, body.len() as u64, crate::buildid::fnv(&[&body]));
    let _ = cache::put(dir, key, &[&head, &body], FOLDER_BYTES, &header(0, 0, 0)[..16]);
    (grid, false)
}

/// The grid in the file of `key` in `dir`: none when the file is missing, too large, cut short,
/// of another layout, rules or key, damaged, or no grid. A file read is marked used now, so the
/// folder keeps it over those used longer ago.
fn load(dir: &Path, key: u64, sht: Option<&crate::sht::Sht>) -> Option<Grid> {
    let file = std::fs::File::open(cache::path(dir, key)).ok()?;
    if file.metadata().ok()?.len() > MOST_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    (&file).take(MOST_BYTES + 1).read_to_end(&mut bytes).ok()?;
    let (head, body) = (bytes.get(..HEADER)?, bytes.get(HEADER..)?);
    if head != header(key, body.len() as u64, crate::buildid::fnv(&[body])) {
        return None;
    }
    let grid = from_bytes(body, sht)?;
    let _ = file.set_modified(std::time::SystemTime::now());
    Some(grid)
}

/// The grid as the bytes of a file's body: its fields one after another, little-endian, a leg's
/// place written as how far it is from the leg's before (small numbers pack well), then packed
pub fn to_bytes(grid: &Grid) -> Vec<u8> {
    let mut out = Vec::with_capacity(grid.places.len() * 32 + grid.edges.len() * 12);
    let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    let list = |out: &mut Vec<u8>, v: &[u32]| {
        put(out, v.len() as u32);
        v.iter().for_each(|&x| put(out, x));
    };
    out.push(u8::from(grid.floors) | u8::from(grid.seams) << 1 | u8::from(grid.strips.is_some()) << 2);
    put(&mut out, grid.places.len() as u32);
    for p in &grid.places {
        p.at.iter().for_each(|v| put(&mut out, v.to_bits()));
        put(&mut out, p.room);
        put(&mut out, p.walls);
    }
    put(&mut out, grid.links.len() as u32);
    for &(begin, end) in &grid.links {
        put(&mut out, begin);
        put(&mut out, end);
    }
    put(&mut out, grid.edges.len() as u32);
    let mut last = 0u32;
    for e in &grid.edges {
        put(&mut out, e.node.wrapping_sub(last));
        put(&mut out, e.cost.to_bits());
        put(&mut out, e.door);
        last = e.node;
    }
    put(&mut out, grid.room_sets.len() as u32);
    grid.room_sets.iter().for_each(|set| list(&mut out, set));
    let mut columns: Vec<_> = grid.columns.iter().collect();
    columns.sort_unstable_by_key(|(k, _)| **k);
    put(&mut out, columns.len() as u32);
    for (&(x, z), places) in columns {
        put(&mut out, x as u32);
        put(&mut out, z as u32);
        list(&mut out, places);
    }
    list(&mut out, &grid.group);
    let mut panes: Vec<_> = grid.pane_edges.iter().collect();
    panes.sort_unstable_by_key(|(k, _)| **k);
    put(&mut out, panes.len() as u32);
    for (&(i, j), on) in panes {
        put(&mut out, i);
        put(&mut out, j);
        list(&mut out, on);
    }
    // The quickest packing, about a fifth of the size
    miniz_oxide::deflate::compress_to_vec(&out, 1)
}

/// Bytes read from the front; none past their end
struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn u32(&mut self) -> Option<u32> {
        let (head, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*head))
    }

    /// A number below `end`
    fn below(&mut self, end: usize) -> Option<u32> {
        self.u32().filter(|&v| (v as usize) < end)
    }

    /// How many records of at least `size` bytes follow: none for more than the bytes hold, so
    /// that no room is made for what is not there
    fn count(&mut self, size: usize) -> Option<usize> {
        let n = self.u32()? as usize;
        (n <= self.0.len() / size).then_some(n)
    }

    fn many<T>(&mut self, size: usize, mut each: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.count(size)?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(each(self)?);
        }
        Some(out)
    }
}

/// The grid of a file's body: none for bytes that are no grid, or one that names a place, leg or
/// set of rooms it does not have. `sht` is the level's, for the wall strips the grid looks at.
pub fn from_bytes(bytes: &[u8], sht: Option<&crate::sht::Sht>) -> Option<Grid> {
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(bytes, MOST_UNPACKED).ok()?;
    let (&flags, rest) = raw.split_first()?;
    let mut b = Body(rest);
    let places = b.many(20, |b| {
        let at = [f32::from_bits(b.u32()?), f32::from_bits(b.u32()?), f32::from_bits(b.u32()?)];
        Some(Place { at, room: b.u32()?, walls: b.u32()? })
    })?;
    let n = places.len();
    let links = b.many(8, |b| Some((b.u32()?, b.u32()?)))?;
    let mut last = 0u32;
    let edges = b.many(12, |b| {
        last = last.wrapping_add(b.u32()?);
        let node = Some(last).filter(|&v| (v as usize) < n)?;
        Some(Edge { node, cost: f32::from_bits(b.u32()?), door: b.u32()? })
    })?;
    let room_sets = b.many(4, |b| b.many(4, Body::u32))?;
    let columns: HashMap<_, _> = b.many(12, |b| Some(((b.u32()? as i32, b.u32()? as i32), b.many(4, |b| b.below(n))?)))?.into_iter().collect();
    let group = b.many(4, |b| b.below(n))?;
    let pane_edges: HashMap<_, _> = b.many(12, |b| Some(((b.below(n)?, b.below(n)?), b.many(4, Body::u32)?)))?.into_iter().collect();
    let whole = b.0.is_empty() && links.len() == n && group.len() == n
        && links.iter().all(|&(begin, end)| begin <= end && end as usize <= edges.len())
        && places.iter().all(|p| (p.walls as usize) < room_sets.len());
    if !whole {
        return None;
    }
    let strips = if flags & 4 != 0 { Some(std::sync::Arc::new(Strips::new(sht?))) } else { None };
    Some(Grid { places, links, edges, room_sets, columns, group, pane_edges, floors: flags & 1 != 0, seams: flags & 2 != 0, strips })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{Map, Vertex};
    use crate::sim::Sim;

    const NEAR: V3 = [0.0, 0.0, -500.0];
    const ROOMS: [u32; 1] = [1];

    /// Two rooms' floors joined by a wide doorway
    fn level() -> (CollisionWorld, Map, Visibility) {
        let mut world = CollisionWorld::flat_floor(1500.0, 1500.0);
        world.add_room_floor(1, 0.0, -1000.0, 0.0);
        world.add_room_floor(2, 0.0, 0.0, 1000.0);
        let mut map = crate::demo::map();
        let v = |x, y| Vertex { x, y, z: 0.0 };
        map.portals.portals.push(crate::map::Portal { id: 1, name: "wide".into(), coordinates: vec![v(-500.0, 0.0), v(500.0, 0.0), v(500.0, 400.0), v(-500.0, 400.0)], room: 1, opposite_room: 2 });
        let visibility = Visibility::new(&map);
        (world, map, visibility)
    }

    fn sht() -> crate::sht::Sht {
        let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [200.0, -800.0], to: [200.0, -200.0], normal: [-1.0, 0.0] };
        crate::sim::sweep::tests::area_over([-1500.0, -1500.0, 1500.0, 1500.0], &[[-1500.0, -1500.0, 1500.0, 1500.0, 0.0]], vec![wall])
    }

    fn seeds() -> Vec<(V3, Vec<u32>)> {
        vec![(NEAR, ROOMS.to_vec())]
    }

    fn built() -> Grid {
        let (world, map, vis) = level();
        Grid::for_squad(&world, &map, &vis, &seeds(), &[], Some(&sht()))
    }

    /// Every field of the two grids, to the bit
    fn same(a: &Grid, b: &Grid) {
        let places = |g: &Grid| g.places.iter().map(|p| (p.at.map(f32::to_bits), p.room, p.walls)).collect::<Vec<_>>();
        let edges = |g: &Grid| g.edges.iter().map(|e| (e.node, e.cost.to_bits(), e.door)).collect::<Vec<_>>();
        let Grid { places: _, links, edges: _, room_sets, columns, group, pane_edges, floors, seams, strips } = a;
        assert!(places(a) == places(b), "places");
        assert!(*links == b.links, "links");
        assert!(edges(a) == edges(b), "edges");
        assert!(*room_sets == b.room_sets, "room sets");
        assert!(*columns == b.columns, "columns");
        assert!(*group == b.group, "groups");
        assert!(*pane_edges == b.pane_edges, "panes");
        assert_eq!((*floors, *seams), (b.floors, b.seams));
        match (strips, &b.strips) {
            (None, None) => {}
            (Some(a), Some(b)) => assert!(a.sht == b.sht && a.near == b.near, "strips"),
            _ => panic!("strips in one only"),
        }
    }

    #[test]
    fn a_grid_reads_back_every_field_as_it_was_built() {
        let grid = built();
        assert!(grid.len() > 500 && grid.strips.is_some(), "{} places", grid.len());
        let mut with_panes = built();
        with_panes.pane_edges.insert((0, 1), vec![3, 4]);
        for grid in [&grid, &with_panes] {
            let read = from_bytes(&to_bytes(grid), Some(&sht())).expect("not read");
            same(grid, &read);
        }
    }

    #[test]
    fn a_grid_is_built_once_and_read_after() {
        let dir = tempfile::tempdir().unwrap();
        let (world, map, vis) = level();
        let ask = || squad_grid_in(Some(dir.path()), &world, &map, &vis, &seeds(), &[], &[], Some(&sht()));
        let (first, read) = ask();
        assert!(!read);
        let (second, read) = ask();
        assert!(read, "built again");
        same(&built(), &first);
        same(&built(), &second);
    }

    #[test]
    fn every_input_of_the_grid_changes_its_key() {
        let (world, map, vis) = level();
        let of = |world: &CollisionWorld, map: &Map, vis: &Visibility, seeds: &[(V3, Vec<u32>)], own: &[(V3, Vec<u32>)], ladders: &[Ladder], sht: Option<&crate::sht::Sht>| key(world, map, vis, seeds, own, ladders, sht);
        let strip = sht();
        let base = of(&world, &map, &vis, &seeds(), &[], &[], Some(&strip));
        assert_eq!(base, of(&level().0, &level().1, &level().2, &seeds(), &[], &[], Some(&sht())), "the same level, another key");
        let mut keys = vec![("as it is", base)];
        // The level's faces, how a body is measured and the rules that change them
        let mut w = level().0;
        w.add_room_floor(2, 10.0, 0.0, 100.0);
        keys.push(("a face", of(&w, &map, &vis, &seeds(), &[], &[], Some(&strip))));
        let mut w = level().0;
        w.set_edge_hold(true);
        keys.push(("a rule", of(&w, &map, &vis, &seeds(), &[], &[], Some(&strip))));
        let mut w = level().0;
        w.set_eye_heights(true);
        keys.push(("a measure", of(&w, &map, &vis, &seeds(), &[], &[], Some(&strip))));
        // The rooms and the doorways
        let mut m = level().1;
        m.rooms.rooms[0].section_name.push('1');
        keys.push(("a room", of(&world, &m, &vis, &seeds(), &[], &[], Some(&strip))));
        let mut m = level().1;
        m.portals.portals.last_mut().unwrap().coordinates[0].x -= 1.0;
        keys.push(("a doorway", of(&world, &map, &Visibility::new(&m), &seeds(), &[], &[], Some(&strip))));
        // Where the teams start
        let other = vec![([0.0, 0.0, -400.0], ROOMS.to_vec())];
        keys.push(("the level's starts", of(&world, &map, &vis, &other, &[], &[], Some(&strip))));
        keys.push(("a team's start", of(&world, &map, &vis, &seeds(), &other, &[], Some(&strip))));
        keys.push(("a start's room", of(&world, &map, &vis, &[(NEAR, vec![2])], &[], &[], Some(&strip))));
        // The ladders, and whether the grid crosses one
        let mut ladder = Ladder { name: "l".into(), mid: [0.0, 200.0, 0.0], along: [1.0, 0.0], out: [0.0, 1.0], width: 40.0, top: 200.0, bottom: 0.0, top_floor: 200.0, strip: None, linked: false };
        keys.push(("a ladder", of(&world, &map, &vis, &seeds(), &[], std::slice::from_ref(&ladder), Some(&strip))));
        ladder.linked = true;
        keys.push(("a ladder crossed", of(&world, &map, &vis, &seeds(), &[], std::slice::from_ref(&ladder), Some(&strip))));
        // The wall strips
        keys.push(("no strips", of(&world, &map, &vis, &seeds(), &[], &[], None)));
        let mut s = sht();
        s.rooms[0].walls[0].to[0] += 1.0;
        keys.push(("a strip", of(&world, &map, &vis, &seeds(), &[], &[], Some(&s))));
        for (i, (what, k)) in keys.iter().enumerate() {
            for (other, j) in &keys[..i] {
                assert_ne!(k, j, "{what} has the key of {other}");
            }
        }
    }

    #[test]
    fn the_doors_state_changes_the_key() {
        let (_, map, vis) = level();
        let mut world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
        let of = |world: &CollisionWorld| key(world, &map, &vis, &seeds(), &[], &[], None);
        let shut = of(&world);
        world.set_door_open(0, 1.0);
        let open = of(&world);
        assert_ne!(shut, open, "an opened door");
        world.set_door_gone(0, true);
        assert_ne!(open, of(&world), "a door gone");
    }

    #[test]
    fn a_cut_short_damaged_or_older_file_is_built_again() {
        let dir = tempfile::tempdir().unwrap();
        let (world, map, vis) = level();
        let ask = || squad_grid_in(Some(dir.path()), &world, &map, &vis, &seeds(), &[], &[], Some(&sht()));
        ask();
        let k = key(&world, &map, &vis, &seeds(), &[], &[], Some(&sht()));
        let file = crate::sim::tactical::cache::path(dir.path(), k);
        let whole = std::fs::read(&file).expect("no file written");
        let mut older = whole.clone();
        older[4] ^= 1;
        let mut rules = whole.clone();
        rules[8] ^= 1;
        let mut flipped = whole.clone();
        *flipped.last_mut().unwrap() ^= 1;
        for (what, bytes) in [("empty", vec![]), ("cut in the head", whole[..20].to_vec()), ("cut short", whole[..whole.len() / 2].to_vec()), ("an older layout", older), ("other rules", rules), ("damaged", flipped), ("noise", vec![0xA5; 4096])] {
            std::fs::write(&file, &bytes).unwrap();
            let (grid, read) = ask();
            assert!(!read, "{what} was read");
            same(&built(), &grid);
            assert_eq!(std::fs::read(&file).unwrap(), whole, "{what} was not written over");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "a half-written file is left");
    }

    #[test]
    fn no_bytes_make_the_reader_panic() {
        let (world, map, vis) = {
            let mut world = CollisionWorld::flat_floor(200.0, 200.0);
            world.add_room_floor(1, 0.0, -100.0, 100.0);
            let map = crate::demo::map();
            let vis = Visibility::new(&map);
            (world, map, vis)
        };
        let small = Grid::for_squad(&world, &map, &vis, &[([0.0, 0.0, 0.0], ROOMS.to_vec())], &[], None);
        let bytes = to_bytes(&small);
        assert!(!bytes.is_empty());
        let strip = sht();
        for n in 0..bytes.len() {
            let _ = from_bytes(&bytes[..n], Some(&strip));
            for flip in [1u8, 0x80, 0xff] {
                let mut bad = bytes.clone();
                bad[n] ^= flip;
                // Read or not, what is read is a grid whose numbers stay within it
                if let Some(grid) = from_bytes(&bad, Some(&strip)) {
                    for i in 0..grid.len() as u32 {
                        grid.links_of(i).for_each(|(j, _, _)| assert!((j as usize) < grid.len()));
                    }
                }
            }
        }
    }

    #[test]
    fn the_unit_tests_never_touch_the_users_cache() {
        assert_eq!(dir(), None);
    }

    /// The levels whose grids the table holds: those of the meshes' table
    const FINGERPRINTED: [&str; 11] = ["m01", "rm04", "rm05", "cl04", "cl06", "cl11", "cl16", "ew03", "bt02", "cr02", "m03"];
    const FINGERPRINTS: &str = include_str!("grid_fingerprints.txt");

    /// A level as a live game has it, by its map file
    fn live(path: &str) -> Sim {
        let setup = crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        sim.use_live_ladders(&[]);
        sim.set_original_slopes(crate::recording::live_original_slopes());
        sim.set_stair_floor_fix(crate::recording::live_stair_floor_fix(&[]));
        sim
    }

    fn table_text(code: u64, rows: &[(String, u64)]) -> String {
        rows.iter().fold(format!("rules {GRID_RULES}\ncode {code:016x}\n"), |out, (level, grid)| format!("{out}{level} {grid:016x}\n"))
    }

    #[test]
    fn the_grid_code_is_as_the_table_was_made() {
        let code = FINGERPRINTS.lines().find_map(|l| l.strip_prefix("code ")).unwrap_or("").trim();
        assert_eq!(code, env!("RR_GRID_CODE"), "the grid's code changed: run the_grids_are_as_the_table_has_them, then set the table's code line");
    }

    #[test]
    fn the_grids_are_as_the_table_has_them() {
        let now: Vec<(String, u64)> = FINGERPRINTED.iter().filter_map(|name| {
            let path = format!("data/map/{name}/{name}.map");
            if !Path::new(&path).exists() {
                eprintln!("SKIPPED: no {path}");
                return None;
            }
            let grid = crate::net::tactics::Navigation::for_squad(&live(&path), &path, None).grid;
            let bytes = to_bytes(&grid);
            Some((name.to_string(), crate::buildid::fnv(&[&bytes])))
        }).collect();
        if now.is_empty() {
            return;
        }
        let rules = FINGERPRINTS.lines().find_map(|l| l.strip_prefix("rules ")).map(str::trim);
        let wrong: Vec<&str> = now.iter().filter(|(level, grid)| !FINGERPRINTS.lines().any(|l| l == format!("{level} {grid:016x}"))).map(|(level, _)| level.as_str()).collect();
        let code = u64::from_str_radix(env!("RR_GRID_CODE"), 16).unwrap_or(0);
        assert!(wrong.is_empty() && rules == Some(&GRID_RULES.to_string()), "other grids for {wrong:?}: the files kept are of the old rules, so raise GRID_RULES \
            and replace src/sim/nav/grid_fingerprints.txt with\n{}", table_text(code, &now));
    }

    /// Every level installed, and those `RR_GRID_LEVELS` names (map files, comma separated): the
    /// grid read is the grid built. Minutes: run by name, with `--ignored`.
    #[test]
    #[ignore]
    fn every_levels_grid_reads_back_as_it_was_built() {
        let dir = tempfile::tempdir().unwrap();
        let named = std::env::var("RR_GRID_LEVELS").unwrap_or_default();
        let levels: Vec<String> = crate::levels::list_levels().into_iter().map(|l| l.2.to_string_lossy().into_owned())
            .chain(named.split(',').filter(|p| !p.is_empty()).map(String::from)).collect();
        assert!(!levels.is_empty(), "no levels");
        let (mut bytes, mut most, mut done) = (0u64, (0u64, String::new()), 0);
        for path in levels {
            let sim = live(&path);
            let spawns = crate::levels::find_mission_spawns(Path::new(&path));
            let starts: Vec<(V3, Vec<u32>)> = spawns.iter().filter_map(|p| sim.world.ground_at(p[0], p[2], p[1] + 100.0).map(|y| [p[0], y, p[2]]))
                .map(|p| (p, sim.standing_rooms(p, None).0)).collect();
            let ask = || squad_grid_in(Some(dir.path()), &sim.world, &sim.level, &sim.visibility, &starts, &[], &sim.ladders, sim.sht.as_ref());
            let (built, _) = ask();
            let began = std::time::Instant::now();
            let (read, from_file) = ask();
            let ms = began.elapsed().as_secs_f64() * 1000.0;
            assert!(from_file, "{path}: not read");
            same(&built, &read);
            let k = key(&sim.world, &sim.level, &sim.visibility, &starts, &[], &sim.ladders, sim.sht.as_ref());
            let size = std::fs::metadata(crate::sim::tactical::cache::path(dir.path(), k)).unwrap().len();
            println!("{path}: places={} bytes={size} read={ms:.0}ms", built.len());
            bytes += size;
            most = most.max((size, path.clone()));
            done += 1;
        }
        println!("{done} levels, {bytes} bytes, the largest {} {}", most.0, most.1);
    }
}
