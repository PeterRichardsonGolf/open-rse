//! A level's `.sht` file: the game's own walking graph of the level, built from the map by the
//! original's tools and shipped beside each `.map`. Each room has its floor areas ("sherman levels");
//! each area has a few points (nodes) joined by edges, and links join the areas to each other. A
//! Terrorist Hunt or Lone Wolf starts its terrorists on these points (see `sim::rules::hunt_starts`).
//! Each room also has its floors, one for each planning level it is on, and each floor holds the
//! outline the map window draws of the room on that level (see `map_view::wire`).
//!
//! Each room also lists its wall strips, 98 bytes each, whose flags say what the strip is: bit 0x0001
//! marks one that can be climbed (see `Wall`). Each room also has its floor triangles (see
//! `FloorTri`), and each area the triangles of its floor, its cover points (see `CoverPoint`) and a
//! grid of cells over its floor listing the cover points in each cell (see `Grid`).
//!
//! Only what the hunts, the map and the terrorists' cover use is kept; the rest (the planning
//! view's other shape, the rooms' own grids) is read past. Every count in the file says how much follows, except the portal records, one per portal
//! of the level's `.map`, so the reader is told how many portals the level has.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

type V3 = [f32; 3];

/// The version the file starts with
const VERSION: f32 = 1.84;

/// One point of an area: where it is (in the level's own coordinates, as the missions' are) and
/// the points of the same area it leads to, with what each step costs
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub pos: V3,
    pub edges: Vec<(u32, f32)>,
}

/// A floor area of a room
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    pub name: String,
    /// The area's box as the file gives it: lowest x, y, z, then highest x, y, z
    pub bounds: [f32; 6],
    /// The planning levels the area is on (1, 2, a stair's 1.5)
    pub levels: Vec<f32>,
    pub nodes: Vec<Node>,
    /// The links that end in this area (indexes into `Sht::links`), in the file's order
    pub links: Vec<usize>,
    /// The room's floor triangles this area's floor is made of (indexes into `Room::floor_tris`)
    pub floor_tris: Vec<u16>,
    /// The places to take cover in this area, in the file's order
    pub cover: Vec<CoverPoint>,
    /// The cells over its floor, and the cover points in each
    pub grid: Grid,
    /// The ways through the area from one of its links to another, as the file has them
    pub chains: Vec<Chain>,
}

impl Area {
    /// The floor triangles of the area that may be over or under (x, z), in the file's order: all that
    /// hold it are among them
    fn floors_near(&self, x: f32, z: f32) -> &[u16] {
        match self.grid.cell(x, z) {
            Some((i, j)) => self.grid.floors.get(i * self.grid.cells[1] + j).unwrap_or(&self.floor_tris),
            None => &self.floor_tris,
        }
    }
}

/// A way through an area between two of its links
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chain {
    /// The area's nodes it goes by, from the first link's to the second's
    pub nodes: Vec<u32>,
    /// What the file gives as its length
    pub cost: f32,
    /// The two links, by their place in `Area::links`
    pub links: [usize; 2],
}

/// A place to take cover (29 bytes in the file): where to stand, the two edges across the floor
/// (unit steps, x and z) between which lie the threats it covers from, and whether it covers only
/// one who crouches there
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoverPoint {
    pub at: V3,
    pub d1: [f32; 2],
    pub d2: [f32; 2],
    pub crouch: bool,
}

impl CoverPoint {
    fn read(rec: &[u8]) -> CoverPoint {
        let f = |at: usize| f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
        CoverPoint { at: [f(0), f(4), f(8)], d1: [f(12), f(16)], d2: [f(20), f(24)], crouch: rec[28] != 0 }
    }
}

/// An area's grid of cells across its floor: `cells[0]` along x by `cells[1]` along z between
/// `min` and `max` (x, z), with the area's cover points in each cell, x-major: the cell (i, j) is
/// `cover[i * cells[1] + j]`; and the same way the room's wall strips near each cell (indexes into
/// `Room::walls`), which the walk sweep tests (`sim::sweep`). An area with no floor has no cells.
/// `floors` is not in the file: the room's floor triangles that may lie over each cell, worked out
/// from them once (`Room::list_floors`), so that a floor is found without a look at every triangle
/// of a great yard. Empty where it was not worked out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub min: [f32; 2],
    pub max: [f32; 2],
    pub cells: [usize; 2],
    pub cover: Vec<Vec<u16>>,
    pub walls: Vec<Vec<u16>>,
    pub floors: Vec<Vec<u16>>,
}

impl Grid {
    /// The cell that holds (x, z): the whole number of cells from the low corner, kept inside the
    /// grid; none for a grid of no cells
    pub fn cell(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        if self.cells[0] == 0 || self.cells[1] == 0 {
            return None;
        }
        let along = |p: f32, k: usize| {
            let size = (self.max[k] - self.min[k]) / self.cells[k] as f32;
            (((p - self.min[k]) * (1.0 / size)) as i64).clamp(0, self.cells[k] as i64 - 1) as usize
        };
        Some((along(x, 0), along(z, 1)))
    }

    /// The cover points listed in the cell (i, j)
    pub fn cover_in(&self, i: usize, j: usize) -> &[u16] {
        self.cover.get(i * self.cells[1] + j).map_or(&[], Vec::as_slice)
    }

    /// The room's wall strips listed in the cell (i, j)
    pub fn walls_in(&self, i: usize, j: usize) -> &[u16] {
        self.walls.get(i * self.cells[1] + j).map_or(&[], Vec::as_slice)
    }
}

/// One of a room's floor triangles (53 bytes in the file): the face of the level's `.map` it is
/// (`face`: an index into the collision faces of the map's object of the room's own name), its
/// highest and lowest y, and its three edges across the floor, each the line a x + b z + c = 0 and
/// the side of it the triangle is on: where a x + b z + c is at least 0 (`true`) or at most 0.
/// The file does not hold the face's plane: `Sht::set_floor_planes` gives it from the `.map`,
/// as the height y = a x + b z + c of the plane over (x, z).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloorTri {
    pub face: u16,
    pub top: f32,
    pub bottom: f32,
    pub edges: [[f32; 3]; 3],
    pub sides: [bool; 3],
    pub plane: Option<[f32; 3]>,
}

impl FloorTri {
    /// A box across the floor (lowest x, z, highest x, z) with every point the triangle `holds` in
    /// it; none when its edges are too near one line to tell
    fn reach(&self) -> Option<[f32; 4]> {
        let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let ([a1, b1, c1], [a2, b2, c2]) = (self.edges[i].map(f64::from), self.edges[j].map(f64::from));
            let det = a1 * b2 - a2 * b1;
            // The sine of the angle between the two edges: the sharper the corner, the further out rounding may put it
            let sharp = det.abs() / (a1.hypot(b1) * a2.hypot(b2));
            if !(sharp > REACH_SHARPEST) {
                return None;
            }
            let (at, out) = ([(b1 * c2 - b2 * c1) / det, (c1 * a2 - c2 * a1) / det], REACH_MARGIN / sharp);
            for k in 0..2 {
                b[k] = b[k].min(at[k] - out);
                b[k + 2] = b[k + 2].max(at[k] + out);
            }
        }
        Some(b.map(|v| v as f32))
    }

    fn read(rec: &[u8]) -> FloorTri {
        let f = |at: usize| f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
        let edge = |k: usize| [f(14 + 12 * k), f(18 + 12 * k), f(22 + 12 * k)];
        FloorTri { face: u16::from_le_bytes([rec[0], rec[1]]), top: f(2), bottom: f(6), edges: [edge(0), edge(1), edge(2)], sides: [rec[50] != 0, rec[51] != 0, rec[52] != 0], plane: None }
    }

    /// The height of the triangle's plane over (x, z): from its plane, or a flat triangle's own
    /// height when it has none yet; none for a sloping one without its plane
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        match self.plane {
            Some([a, b, c]) => Some(a * x + b * z + c),
            None => (self.top == self.bottom).then_some(self.top),
        }
    }

    /// Whether (x, z) lies on the triangle across the floor, its edges included
    pub fn holds(&self, x: f32, z: f32) -> bool {
        (0..3).all(|k| {
            let [a, b, c] = self.edges[k];
            let v = a * x + b * z + c;
            if self.sides[k] { v >= 0.0 } else { v <= 0.0 }
        })
    }
}

/// A line of a floor's outline, from one point to another, at the floor's height
pub type Line = [V3; 2];

/// One of a room's floors: the planning level it is on, its height, and the room's outline on it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Floor {
    /// The planning level's number (1, 2, a stair's 1.5)
    pub level: f32,
    pub height: f32,
    /// The lines the map window draws for the room on this level: its walls
    pub lines: Vec<Line>,
    /// Its windows, which the map draws in their own colour
    pub windows: Vec<Line>,
    /// The stair and ladder icons the map shows on this level
    pub icons: Vec<Icon>,
}

/// A stair or ladder icon of a floor: its kind by name (`stairupicon`, `stairdownicon`,
/// `ladderupicon`; any other name is the ladder down icon), where it stands, how it is turned
/// (a quaternion) and its scale
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub name: String,
    pub at: V3,
    pub turn: [f32; 4],
    pub scale: V3,
}

/// The bit of a wall strip's flags that makes it climbable: a ladder
pub const LADDER_FLAG: u16 = 0x0001;

/// A wall strip of a room that the file flags as a ladder. A wall record is 98 bytes: the u16 flags,
/// the box (six f32: lowest x, y, z, then highest x, y, z), the strip's line along the floor (x, z
/// at one end, x, z at the other), the unit step along it, the plane's own numbers, and last the
/// unit step (x, z) toward the side a climber stands on at the foot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wall {
    pub flags: u16,
    /// The lowest and the highest point of the strip
    pub bottom: f32,
    pub top: f32,
    /// The ends of its line along the floor, as (x, z)
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// The unit step from the strip toward the foot side, as (x, z)
    pub normal: [f32; 2],
}

impl Wall {
    fn read(rec: &[u8]) -> Wall {
        let f = |at: usize| f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
        Wall { flags: u16::from_le_bytes([rec[0], rec[1]]), bottom: f(6), top: f(18), from: [f(26), f(30)], to: [f(34), f(38)], normal: [f(90), f(94)] }
    }

    /// How long its line is
    pub fn length(&self) -> f32 {
        ((self.to[0] - self.from[0]).powi(2) + (self.to[1] - self.from[1]).powi(2)).sqrt()
    }
}

/// How far out of its corners a floor triangle is listed (`FloorTri::reach`), over the sine of the corner: far more than
/// the rounding of the edges' f32 at the ends of a level
const REACH_MARGIN: f64 = 0.5;

/// The sharpest corner (its sine) whose place is trusted: a triangle with a sharper one is listed in every cell
const REACH_SHARPEST: f64 = 1e-3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub name: String,
    /// The room's floor triangles, in the file's order
    pub floor_tris: Vec<FloorTri>,
    /// The room's wall strips, in the file's order; the ladders among them have `LADDER_FLAG`
    pub walls: Vec<Wall>,
    pub areas: Vec<Area>,
    /// In the file's order
    pub floors: Vec<Floor>,
    /// The box of the room's own grid: lowest x, y, z, then highest x, y, z
    pub bounds: [f32; 6],
    /// The cells of that grid along x, y and z
    pub cells: [usize; 3],
}

impl Room {
    /// Lists each area's floor triangles by the cells of its grid (`Grid::floors`). The cells are found as a point's is,
    /// kept inside the grid, so a triangle past the grid's edge is found from the edge's cells
    pub fn list_floors(&mut self) {
        for area in &mut self.areas {
            let [a, b] = area.grid.cells;
            let mut floors = vec![Vec::new(); a * b];
            for &k in &area.floor_tris {
                let Some(tri) = self.floor_tris.get(k as usize) else { continue };
                let (low, high) = match tri.reach() {
                    Some([x0, z0, x1, z1]) => (area.grid.cell(x0, z0), area.grid.cell(x1, z1)),
                    None => (Some((0, 0)), Some((a.saturating_sub(1), b.saturating_sub(1)))),
                };
                let (Some((i0, j0)), Some((i1, j1))) = (low, high) else { continue };
                for i in i0..=i1 {
                    for cell in &mut floors[i * b + j0..=i * b + j1] {
                        cell.push(k);
                    }
                }
            }
            area.grid.floors = floors;
        }
    }
}

/// A way between two areas: the area at each end (room and area index) and its node there (none
/// is `u32::MAX`); its line across the floor (x, z at each end) and that line's unit normal; and
/// a point near its middle on each side, on the floor of that end's area
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// What way it is: 0 a doorway, which the map draws as a door; others as the file gives them
    pub kind: u32,
    /// Its name, which names the doorway it goes through
    pub name: String,
    pub ends: [(usize, usize); 2],
    pub nodes: [u32; 2],
    pub line: [[f32; 2]; 2],
    /// The height of its line
    pub height: f32,
    pub normal: [f32; 2],
    pub points: [V3; 2],
}

impl Link {
    /// The node this link ends at in the area `(room, area)`, if it ends there
    pub fn node_in(&self, room: usize, area: usize) -> Option<u32> {
        (0..2).find(|&k| self.ends[k] == (room, area)).map(|k| self.nodes[k])
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sht {
    pub rooms: Vec<Room>,
    pub links: Vec<Link>,
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.b.len()).with_context(|| format!("the file ends at {} reading {n} bytes", self.p))?;
        let s = &self.b[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    /// A count, refused when there are not even that many bytes left
    fn count(&mut self, each: usize) -> Result<usize> {
        let n = self.u32()? as usize;
        if n.saturating_mul(each.max(1)) > self.b.len() - self.p {
            bail!("a count of {n} at {} is more than the file holds", self.p - 4);
        }
        Ok(n)
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn v3(&mut self) -> Result<V3> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn string(&mut self) -> Result<String> {
        let n = self.count(1)?;
        let s = self.take(n)?;
        Ok(String::from_utf8_lossy(s).trim_end_matches('\0').to_string())
    }
    /// `n` lists of `count` then `count * each` bytes
    fn lists(&mut self, n: usize, each: usize) -> Result<()> {
        for _ in 0..n {
            let k = self.count(each)?;
            self.skip(k * each)?;
        }
        Ok(())
    }
}

/// One of a shape's properties: a type, then what that type holds
fn property(r: &mut Reader) -> Result<()> {
    match r.u32()? {
        12 => {
            r.string()?;
            r.skip(12)
        }
        13 => r.skip(24),
        t => bail!("a shape property of type {t} at {}, which no level has", r.p - 4),
    }
}

/// A shape of a floor: its name and properties, then its points and the lines between them, each
/// line two of the points by their place in the list
fn shape(r: &mut Reader) -> Result<Vec<Line>> {
    r.string()?;
    r.skip(4 + 3 + 16 + 16)?;
    let n = r.count(4)?;
    for _ in 0..n {
        property(r)?;
    }
    r.skip(2)?;
    let n = r.count(16)?;
    r.skip(16 * n)?;
    let m = r.count(0)?;
    r.skip(n.checked_mul(m).and_then(|x| x.checked_mul(8)).context("a shape too big")?)?;
    let v = r.count(12)?;
    let mut points = Vec::with_capacity(v);
    for _ in 0..v {
        points.push(r.v3()?);
    }
    let t = r.count(4)?;
    let mut lines = Vec::with_capacity(t);
    for _ in 0..t {
        let (a, b) = (r.u16()? as usize, r.u16()? as usize);
        match (points.get(a), points.get(b)) {
            (Some(&a), Some(&b)) => lines.push([a, b]),
            _ => bail!("a line to point {} of a shape of {v} points", a.max(b)),
        }
    }
    Ok(lines)
}

/// The icons block of a floor: how many, then for each its name, place, turn and scale
fn icons(b: &[u8]) -> Result<Vec<Icon>> {
    if b.is_empty() {
        return Ok(Vec::new());
    }
    let mut r = Reader { b, p: 0 };
    let n = r.count(4)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.string()?;
        let at = r.v3()?;
        let turn = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let scale = r.v3()?;
        out.push(Icon { name, at, turn, scale });
    }
    if r.p != b.len() {
        bail!("a floor's icons leave {} bytes over", b.len() - r.p);
    }
    Ok(out)
}

fn area(r: &mut Reader) -> Result<(Area, String)> {
    let name = r.string()?;
    let room = r.string()?;
    let bounds = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    let k = r.count(4)?;
    let levels = (0..k).map(|_| r.f32()).collect::<Result<Vec<_>>>()?;
    let k = r.count(2)?;
    let floor_tris = (0..k).map(|_| r.u16()).collect::<Result<Vec<_>>>()?;
    r.lists(1, 2)?;
    if r.u32()? != 0 {
        bail!("area {name} has shapes of its own, which no level has");
    }
    // The grid: its corners (x, z), a cell's size (worked out again from the corners and the
    // counts instead), the cells along x and along z, whether it is built (an area with no floor
    // has none), then each cell's three lists (wall strips, one not used here, cover points) and
    // its own corners
    let (min, max) = ([r.f32()?, r.f32()?], [r.f32()?, r.f32()?]);
    r.skip(8)?;
    let (a, b) = (r.u32()? as usize, r.u32()? as usize);
    r.u8()?;
    let n = a.checked_mul(b).context("an area grid too big")?;
    let mut cover = Vec::with_capacity(n.min(r.b.len() - r.p));
    let mut walls = Vec::with_capacity(n.min(r.b.len() - r.p));
    for _ in 0..n {
        let k = r.count(2)?;
        walls.push((0..k).map(|_| r.u16()).collect::<Result<Vec<_>>>()?);
        r.lists(1, 2)?;
        let k = r.count(2)?;
        cover.push((0..k).map(|_| r.u16()).collect::<Result<Vec<_>>>()?);
        r.skip(16)?;
    }
    let grid = Grid { min, max, cells: [a, b], cover, walls, floors: Vec::new() };
    let n = r.count(16)?;
    let mut nodes = Vec::with_capacity(n);
    for _ in 0..n {
        let pos = r.v3()?;
        let k = r.count(8)?;
        let mut edges = Vec::with_capacity(k);
        for _ in 0..k {
            edges.push((r.u32()?, r.f32()?));
        }
        nodes.push(Node { pos, edges });
    }
    let n = r.count(29)?;
    let cover = r.take(29 * n)?.chunks_exact(29).map(CoverPoint::read).collect();
    let n = r.count(16)?;
    let mut chains = Vec::with_capacity(n);
    for _ in 0..n {
        let k = r.count(4)?;
        let nodes = (0..k).map(|_| r.u32()).collect::<Result<Vec<_>>>()?;
        chains.push(Chain { nodes, cost: r.f32()?, links: [r.u32()? as usize, r.u32()? as usize] });
    }
    Ok((Area { name, bounds, levels, nodes, links: Vec::new(), floor_tris, cover, grid, chains }, room))
}

/// Reads a `.sht` for a level whose `.map` has `portals` portals
pub fn parse(bytes: &[u8], portals: usize) -> Result<Sht> {
    let mut r = Reader { b: bytes, p: 0 };
    let version = r.f32()?;
    if version != VERSION {
        bail!("version {version}, not {VERSION}");
    }
    r.u32()?;
    let n = r.count(8)?;
    let mut rooms = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.string()?;
        if r.u8()? == 0 {
            r.u8()?;
        }
        r.u8()?;
        if r.u8()? != 0 {
            r.skip(24)?;
        }
        let k = r.count(53)?;
        let floor_tris = r.take(53 * k)?.chunks_exact(53).map(FloorTri::read).collect();
        let k = r.count(98)?;
        let walls = r.take(98 * k)?.chunks_exact(98).map(Wall::read).collect();
        let k = r.count(16)?;
        let mut areas = Vec::with_capacity(k);
        for _ in 0..k {
            areas.push(area(&mut r)?.0);
        }
        r.lists(1, 4)?;
        let n = r.count(9)?;
        let mut floors = Vec::with_capacity(n);
        for _ in 0..n {
            let (level, height) = (r.f32()?, r.f32()?);
            if r.u8()? != 0 {
                let size = r.count(1)?;
                r.skip(size)?;
            }
            // The walls, then the windows
            let lines = shape(&mut r)?;
            let windows = shape(&mut r)?;
            let size = r.count(1)?;
            let icons = icons(r.take(size)?)?;
            floors.push(Floor { level, height, lines, windows, icons });
        }
        let (a, b, c) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
        let bounds = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        for _ in 0..a.checked_mul(b).and_then(|x| x.checked_mul(c)).context("a room grid too big")? {
            for _ in 0..2 {
                let k = r.u16()? as usize;
                r.skip(2 * k)?;
            }
        }
        r.u8()?;
        let mut room = Room { name, floor_tris, walls, areas, floors, bounds, cells: [a, b, c] };
        room.list_floors();
        rooms.push(room);
    }
    r.lists(portals * 2, 12)?;
    let find = |rooms: &[Room], room: &str, area: &str| -> Result<(usize, usize)> {
        rooms.iter().enumerate().find_map(|(i, r)| (r.name == room).then(|| r.areas.iter().position(|a| a.name == area).map(|j| (i, j))).flatten())
            .with_context(|| format!("a link to area {area} of room {room}, which the file does not have"))
    };
    let n = r.count(16)?;
    let mut links = Vec::with_capacity(n);
    let mut ids = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = r.u32()?;
        let name = r.string()?;
        ids.push(r.u32()?);
        let height = r.f32()?;
        r.skip(1)?;
        let line = [[r.f32()?, r.f32()?], [r.f32()?, r.f32()?]];
        let (area_a, room_a, area_b, room_b) = (r.string()?, r.string()?, r.string()?, r.string()?);
        // The line's own a, b and c, then its normal and the point on each side
        r.skip(12)?;
        let normal = [r.f32()?, r.f32()?];
        let points = [r.v3()?, r.v3()?];
        let nodes = [r.u32()?, r.u32()?];
        links.push(Link { kind, name, ends: [find(&rooms, &room_a, &area_a)?, find(&rooms, &room_b, &area_b)?], nodes, line, height, normal, points });
    }
    if r.u32()? as usize != rooms.len() {
        bail!("the links of the areas are for another number of rooms");
    }
    for room in rooms.iter_mut() {
        r.string()?;
        for area in room.areas.iter_mut() {
            let k = r.count(4)?;
            for _ in 0..k {
                let id = r.u32()?;
                area.links.push(ids.iter().position(|&i| i == id).with_context(|| format!("area {} names link {id}, which the file does not have", area.name))?);
            }
        }
    }
    if r.p != bytes.len() {
        bail!("{} bytes left over at the end", bytes.len() - r.p);
    }
    Ok(Sht { rooms, links })
}

impl Room {
    /// How far along the line from `eye` toward `dir` the cell of the room's own grid that holds `at` begins; none when the
    /// line does not cross it, `at` is outside the room, or the room has no grid
    pub fn cell_from(&self, eye: V3, dir: V3, at: V3) -> Option<f32> {
        let (mut near, mut far) = (0.0f32, f32::MAX);
        for k in 0..3 {
            let (lo, hi, n) = (self.bounds[k], self.bounds[k + 3], self.cells[k]);
            let size = (hi - lo) / n as f32;
            if n == 0 || size <= 0.0 || at[k] < lo || at[k] > hi {
                return None;
            }
            let i = (((at[k] - lo) / size) as i64).clamp(0, n as i64 - 1) as f32;
            let (a, b) = (lo + size * i, lo + size * (i + 1.0));
            if dir[k].abs() < 1e-6 {
                if eye[k] < a || eye[k] >= b {
                    return None;
                }
                continue;
            }
            let (a, b) = ((a - eye[k]) / dir[k], (b - eye[k]) / dir[k]);
            (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
        }
        (near <= far).then_some(near)
    }

    /// The room's number as the missions name it (`RoomFlags`, `ZoneRooms`): its name is the number
    pub fn number(&self) -> Option<u32> {
        self.name.trim().parse().ok()
    }
}

impl Sht {
    /// The room and area under `p` (lowest y at or below `p`'s height plus 5, as a floor lookup
    /// finds the floor under a point): among the areas whose box holds `p`'s x and z, the one with
    /// the highest floor. Ours: the file's area boxes stand for its floors.
    pub fn area_at(&self, p: V3) -> Option<(usize, usize)> {
        let mut best: Option<((usize, usize), f32)> = None;
        for (r, room) in self.rooms.iter().enumerate() {
            for (a, area) in room.areas.iter().enumerate() {
                let b = area.bounds;
                if p[0] < b[0] || p[0] > b[3] || p[2] < b[2] || p[2] > b[5] || b[1] > p[1] + 5.0 || b[4] < p[1] - 5.0 {
                    continue;
                }
                if best.map_or(true, |(_, y)| b[1] > y) {
                    best = Some(((r, a), b[1]));
                }
            }
        }
        best.map(|(at, _)| at)
    }

    /// Every ladder wall of the level with the index of its room, in the file's order
    pub fn ladder_walls(&self) -> impl Iterator<Item = (usize, &Wall)> {
        self.rooms.iter().enumerate().flat_map(|(r, room)| room.walls.iter().filter(|w| w.flags & LADDER_FLAG != 0).map(move |w| (r, w)))
    }

    /// Gives each floor triangle its plane from the level's `.map`: the triangle's face is a
    /// collision face of the map's object named as its room, and that face's plane (drawn or not)
    /// is the triangle's. A triangle whose face is not there keeps none.
    pub fn set_floor_planes(&mut self, objects: &[crate::map::Object]) {
        for room in &mut self.rooms {
            let object = objects.iter().find(|o| o.name == room.name);
            for tri in &mut room.floor_tris {
                let face = object.and_then(|o| {
                    let tag = o.tags.get(tri.face as usize)?;
                    if tag.coord2.2 == u16::MAX {
                        o.collisions.faces.get(tag.face_index_1 as usize)
                    } else {
                        o.object_datas.get(tag.coord2.2 as usize)?.faces.normals.get(tag.face_index_1 as usize)
                    }
                });
                // The plane n . p + d = 0, as a height over the floor
                tri.plane = face.filter(|n| n.y != 0.0).map(|n| [-n.x / n.y, -n.z / n.y, -n.distance_origin_to_face / n.y]);
            }
        }
    }

    /// The room and area `p` is in, as the original finds the floor under a point. Of the rooms
    /// whose own grid box holds `p` (its low corner in, its high corner out), in the file's order:
    /// in each, every area's floor triangles under `p` across the floor whose plane `p` is no more
    /// than 5 below; of those the one `p` is least above is the area's floor, at its plane's
    /// height there; the room's area is the one with the highest floor; and of the rooms', the one
    /// whose triangle reaches highest (its top) wins, the first of equals. None where no floor is
    /// under `p`. The triangles need their planes (`set_floor_planes`); without them only the flat
    /// ones are found.
    pub fn area_of(&self, p: V3) -> Option<(usize, usize)> {
        self.floor_of(p).map(|(at, _)| at)
    }

    /// As `area_of`, with the height of the floor found under `p`
    pub fn floor_of(&self, p: V3) -> Option<((usize, usize), f32)> {
        let mut best: Option<((usize, usize), f32, f32)> = None;
        for (r, room) in self.rooms.iter().enumerate() {
            let b = room.bounds;
            if !(0..3).all(|k| b[k] <= p[k] && p[k] < b[k + 3]) {
                continue;
            }
            // (area, floor height, the triangle's top)
            let mut here: Option<(usize, f32, f32)> = None;
            for (a, area) in room.areas.iter().enumerate() {
                // (height above, floor height, top)
                let mut under: Option<(f32, f32, f32)> = None;
                for tri in area.floors_near(p[0], p[2]).iter().filter_map(|&k| room.floor_tris.get(k as usize)) {
                    if !tri.holds(p[0], p[2]) {
                        continue;
                    }
                    let Some(y) = tri.height_at(p[0], p[2]) else { continue };
                    let above = p[1] - y;
                    if above >= -5.0 && under.map_or(true, |(u, _, _)| above < u) {
                        under = Some((above, y, tri.top));
                    }
                }
                if let Some((_, y, top)) = under {
                    if here.map_or(true, |(_, h, _)| y > h) {
                        here = Some((a, y, top));
                    }
                }
            }
            if let Some((a, y, top)) = here {
                if best.map_or(true, |(_, _, t)| top > t) {
                    best = Some(((r, a), y, top));
                }
            }
        }
        best.map(|(at, y, _)| (at, y))
    }

    /// The area a man in area `at` is in after moving from `from` to `to`: the first of the
    /// area's links (in the file's order) the move crosses takes him to its other end; else he
    /// stays. Only a link changes a man's area; no floor is looked at.
    pub fn step_area(&self, at: (usize, usize), from: V3, to: V3) -> (usize, usize) {
        let Some(area) = self.rooms.get(at.0).and_then(|r| r.areas.get(at.1)) else { return at };
        for link in area.links.iter().filter_map(|&l| self.links.get(l)) {
            if link_crossed(link, from, to) {
                return if link.ends[0] == at { link.ends[1] } else { link.ends[0] };
            }
        }
        at
    }

    /// The height of area `at`'s highest floor under `p` (at most 5 above it)
    fn area_floor(&self, at: (usize, usize), p: V3) -> Option<f32> {
        let room = self.rooms.get(at.0)?;
        let area = room.areas.get(at.1)?;
        area.floors_near(p[0], p[2]).iter().filter_map(|&k| room.floor_tris.get(k as usize))
            .filter(|t| t.holds(p[0], p[2])).filter_map(|t| t.height_at(p[0], p[2]))
            .filter(|y| p[1] - y >= -5.0).max_by(f32::total_cmp)
    }

    /// The highest floor area `at` has at (x, z), however high
    pub fn top_floor(&self, at: (usize, usize), x: f32, z: f32) -> Option<f32> {
        self.area_floor(at, [x, f32::MAX, z])
    }

    /// Where a body in area `at` that moves from `from` to `to` stands, as the original's mover finds its floor: the area is
    /// moved on by the link the move crosses (`step_area`), with `link_floor` only when the link's other area has a floor at
    /// or below the probe 175 over the feet; the floor is the area's highest triangle under `to` at or below that probe; with
    /// none there, of each area of that area's room the triangle nearest the probe that
    /// lies no more than 5 over it, and of those the highest, whose area the body is then in. None where no floor is found.
    pub fn mover_floor(&self, at: (usize, usize), from: V3, to: V3, link_floor: bool) -> Option<((usize, usize), f32)> {
        self.mover_floor_own(at, from, to, link_floor).map(|(at, y, _)| (at, y))
    }

    /// `mover_floor`, and whether the floor is one of the area the body moves on in and not found among the room's
    pub fn mover_floor_own(&self, at: (usize, usize), from: V3, to: V3, link_floor: bool) -> Option<((usize, usize), f32, bool)> {
        const PROBE: f32 = 175.0;
        let probe = to[1] + PROBE;
        fn under<'a>(room: &'a Room, area: &'a Area, x: f32, z: f32) -> impl Iterator<Item = f32> + 'a {
            area.floors_near(x, z).iter().filter_map(|&k| room.floor_tris.get(k as usize)).filter(move |t| t.holds(x, z)).filter_map(move |t| t.height_at(x, z))
        }
        // A link is crossed as seen from above only: with no floor in its other area at or under the probe, the area is kept
        let stepped = self.step_area(at, from, to);
        let floored = |(r, a): (usize, usize)| {
            let Some(room) = self.rooms.get(r) else { return false };
            room.areas.get(a).is_some_and(|a| under(room, a, to[0], to[2]).any(|y| y <= probe))
        };
        let at = if !link_floor || floored(stepped) { stepped } else { at };
        let room = self.rooms.get(at.0)?;
        let heights = |area| under(room, area, to[0], to[2]);
        if let Some(y) = room.areas.get(at.1).and_then(|a| heights(a).filter(|&y| y <= probe).max_by(f32::total_cmp)) {
            return Some((at, y, true));
        }
        room.areas.iter().enumerate()
            .filter_map(|(k, a)| heights(a).filter(|&y| y <= probe + 5.0).min_by(|p, q| (probe - p).abs().total_cmp(&(probe - q).abs())).map(|y| ((at.0, k), y)))
            .max_by(|p, q| p.1.total_cmp(&q.1))
            .map(|(at, y)| (at, y, false))
    }

    /// The area a man is followed in from frame to frame (with where his feet were): moved on by
    /// the links he crosses (`step_area`). He is placed by the floor under him (`area_of`), as a
    /// man is placed when he comes into the level, the first time and whenever the followed
    /// area has no floor under him, or another's floor lies more than a step over it under his feet:
    /// he was put somewhere else, and an area a storey below would never be left by its links.
    pub fn follow_area(&self, prev: Option<((usize, usize), V3)>, feet: V3) -> Option<((usize, usize), V3)> {
        let under = self.floor_of(feet);
        let stepped = prev.map(|(at, from)| self.step_area(at, from, feet))
            .filter(|&at| self.area_floor(at, feet).is_some_and(|y| under.is_none_or(|(_, top)| top - y <= crate::sim::nav::STEP)));
        stepped.or(under.map(|(at, _)| at)).map(|at| (at, feet))
    }
}

/// Whether a move from `from` to `to` crosses `link`, as the original tests it: across the
/// link's line (strictly from one side to the other, or starting on it), and the two segments
/// meet across the floor (x, z)
pub fn link_crossed(link: &Link, from: V3, to: V3) -> bool {
    let [a, b] = link.line;
    let side = |p: V3| (b[0] - a[0]) * (p[2] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let (f0, f1) = (side(from), side(to));
    ((f0 < 0.0 && f1 > 0.0) || (f0 > 0.0 && f1 < 0.0) || f0 == 0.0) && segments_meet([from[0], from[2]], [to[0], to[2]], a, b) == 1
}

/// Where segment p1-p2 meets segment p3-p4 on the plane: 0 they do not, 1 they do (touching
/// counts), 2 they lie along one line
fn segments_meet(p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], p4: [f32; 2]) -> u8 {
    let (ax, bx) = (p2[0] - p1[0], p3[0] - p4[0]);
    let (hi, lo) = if ax >= 0.0 { (p2[0], p1[0]) } else { (p1[0], p2[0]) };
    if bx <= 0.0 {
        if hi < p3[0] || p4[0] < lo {
            return 0;
        }
    } else if hi < p4[0] || p3[0] < lo {
        return 0;
    }
    let (ay, by) = (p2[1] - p1[1], p3[1] - p4[1]);
    let (hi, lo) = if ay >= 0.0 { (p2[1], p1[1]) } else { (p1[1], p2[1]) };
    if by <= 0.0 {
        if hi < p3[1] || p4[1] < lo {
            return 0;
        }
    } else if hi < p4[1] || p3[1] < lo {
        return 0;
    }
    let (cx, cy) = (p1[0] - p3[0], p1[1] - p3[1]);
    let d = cx * by - cy * bx;
    let f = ay * bx - by * ax;
    if f <= 0.0 {
        if d > 0.0 || d < f {
            return 0;
        }
    } else if d < 0.0 || f < d {
        return 0;
    }
    let e = cy * ax - cx * ay;
    let meets = if f <= 0.0 { e <= 0.0 && f <= e } else { e >= 0.0 && e <= f };
    match (meets, f == 0.0) {
        (false, _) => 0,
        (true, true) => 2,
        (true, false) => 1,
    }
}

/// The `.sht` beside a level's `.map` (`map/bt02/bt02.map` has `map/bt02/bt02.sht`)
pub fn beside(map_path: &Path) -> Option<PathBuf> {
    let stem = map_path.file_stem()?.to_string_lossy().into_owned();
    crate::util::find_file(map_path.parent()?, &stem, "sht")
        .or_else(|| crate::util::find_file(map_path.parent()?, &stem, "SHT"))
}

pub fn read(map_path: &Path, portals: usize) -> Result<Sht> {
    let path = beside(map_path).with_context(|| format!("{} has no .sht beside it", map_path.display()))?;
    let bytes = crate::gamedata::read(&path).with_context(|| format!("could not read {}", path.display()))?;
    parse(&bytes, portals).with_context(|| format!("{}", path.display()))
}

/// `read` for the level `level` read from `map_path`, its floor triangles given their planes
/// (`Sht::set_floor_planes`), as `Sht::area_of` needs them
pub fn read_with_planes(map_path: &Path, level: &dyn crate::level::Level) -> Result<Sht> {
    let mut sht = read(map_path, level.portals().len())?;
    level.set_floor_planes(&mut sht);
    Ok(sht)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A level of one flat room over x and z from -`size` to `size` at height 0, whose one area
    /// holds `cover` (each listed in its 100-unit cell), and a second room with no floor whose one
    /// area holds `second` (its first point is the level's panic point)
    pub(crate) fn flat_level(size: f32, cover: Vec<CoverPoint>, second: Vec<CoverPoint>) -> Sht {
        let n = (2.0 * size / 100.0).ceil() as usize;
        let area = |points: Vec<CoverPoint>, floor: bool| {
            let mut grid = Grid { min: [-size, -size], max: [size, size], cells: [n, n], cover: vec![Vec::new(); n * n], walls: vec![Vec::new(); n * n], floors: vec![] };
            for (k, p) in points.iter().enumerate() {
                let (i, j) = grid.cell(p.at[0], p.at[2]).unwrap();
                grid.cover[i * n + j].push(k as u16);
            }
            Area { cover: points, grid, floor_tris: if floor { vec![0] } else { Vec::new() }, ..Default::default() }
        };
        // One triangle over the whole square
        let tri = FloorTri { edges: [[0.0, 1.0, size], [1.0, 0.0, size], [1.0, 1.0, -2.0 * size]], sides: [true, true, false], ..Default::default() };
        let room = Room { floor_tris: vec![tri], areas: vec![area(cover, true)], bounds: [-size, -100.0, -size, size, 1000.0, size], ..Default::default() };
        let other = Room { areas: vec![area(second, false)], ..Default::default() };
        Sht { rooms: vec![room, other], links: Vec::new() }
    }

    #[test]
    fn a_flat_test_level_places_its_floor_and_its_points() {
        let point = CoverPoint { at: [100.0, 0.0, 200.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: false };
        let sht = flat_level(500.0, vec![point], vec![point]);
        assert_eq!(sht.area_of([0.0, 0.0, 0.0]), Some((0, 0)));
        assert_eq!(sht.area_of([499.0, 10.0, -499.0]), Some((0, 0)));
        assert_eq!(sht.area_of([0.0, -50.0, 0.0]), None);
        let (i, j) = sht.rooms[0].areas[0].grid.cell(100.0, 200.0).unwrap();
        assert_eq!(sht.rooms[0].areas[0].grid.cover_in(i, j), [0]);
    }

    /// A writer for small files in the game's layout
    #[derive(Default)]
    pub struct W(pub Vec<u8>);

    impl W {
        pub fn u8(&mut self, v: u8) -> &mut Self { self.0.push(v); self }
        pub fn u16(&mut self, v: u16) -> &mut Self { self.0.extend(v.to_le_bytes()); self }
        pub fn u32(&mut self, v: u32) -> &mut Self { self.0.extend(v.to_le_bytes()); self }
        pub fn f(&mut self, v: f32) -> &mut Self { self.0.extend(v.to_le_bytes()); self }
        pub fn zeros(&mut self, n: usize) -> &mut Self { self.0.extend(vec![0u8; n]); self }
        pub fn bytes(&mut self, b: &[u8]) -> &mut Self { self.0.extend_from_slice(b); self }
        pub fn s(&mut self, s: &str) -> &mut Self {
            self.u32(s.len() as u32 + 1);
            self.0.extend(s.bytes());
            self.0.push(0);
            self
        }
    }

    /// A level of rooms, each a list of areas, each a list of (node position, neighbours); and
    /// links (room, area, node) to (room, area, node); with `portals` portals
    pub fn file(rooms: &[(&str, Vec<Vec<(V3, Vec<u32>)>>)], links: &[((usize, usize, u32), (usize, usize, u32))], portals: usize) -> Vec<u8> {
        file_with_floors(rooms, links, portals, &[])
    }

    /// A shape of a floor holding these lines, each with its own two points
    fn shape(w: &mut W, lines: &[Line]) {
        w.s("shape").u32(0).u8(0).u8(0).u8(0).zeros(32).u32(0).u8(0).u8(0).u32(0).u32(0);
        w.u32(lines.len() as u32 * 2);
        for p in lines.iter().flatten() {
            w.f(p[0]).f(p[1]).f(p[2]);
        }
        w.u32(lines.len() as u32);
        for k in 0..lines.len() as u16 {
            w.u16(2 * k).u16(2 * k + 1);
        }
    }

    /// As `file`, each room with its floors: (planning level, height, the outline's lines)
    pub fn file_with_floors(rooms: &[(&str, Vec<Vec<(V3, Vec<u32>)>>)], links: &[((usize, usize, u32), (usize, usize, u32))], portals: usize, floors: &[Vec<(f32, f32, Vec<Line>)>]) -> Vec<u8> {
        file_full(rooms, links, portals, floors, &[])
    }

    /// One 98-byte wall record: its flags, lowest and highest y, its line (x, z, x, z) and its normal
    pub fn wall_record(flags: u16, bottom: f32, top: f32, line: [f32; 4], normal: [f32; 2]) -> [u8; 98] {
        let mut w = W::default();
        w.u16(flags).f(line[0].min(line[2])).f(bottom).f(line[1].min(line[3])).f(line[0].max(line[2])).f(top).f(line[1].max(line[3]));
        for v in line {
            w.f(v);
        }
        w.zeros(8 + 40).f(normal[0]).f(normal[1]);
        w.0.try_into().unwrap()
    }

    /// As `file_with_floors`, each room with its wall records too
    pub fn file_full(rooms: &[(&str, Vec<Vec<(V3, Vec<u32>)>>)], links: &[((usize, usize, u32), (usize, usize, u32))], portals: usize, floors: &[Vec<(f32, f32, Vec<Line>)>], walls: &[Vec<[u8; 98]>]) -> Vec<u8> {
        let mut w = W::default();
        w.f(VERSION).u32(0).u32(rooms.len() as u32);
        for (r, (name, areas)) in rooms.iter().enumerate() {
            w.s(name).u8(1).u8(0).u8(0).u32(0);
            let mine = walls.get(r).map(Vec::as_slice).unwrap_or(&[]);
            w.u32(mine.len() as u32);
            for rec in mine {
                w.0.extend(rec);
            }
            w.u32(areas.len() as u32);
            for (k, nodes) in areas.iter().enumerate() {
                w.s(&format!("shermanlevel{name}_{k}")).s(name).zeros(24);
                w.u32(0).u32(0).u32(0).u32(0).zeros(24).u32(1).u32(1).u8(1);
                w.u32(0).u32(0).u32(0).zeros(16);
                w.u32(nodes.len() as u32);
                for (p, next) in nodes {
                    w.f(p[0]).f(p[1]).f(p[2]).u32(next.len() as u32);
                    for &n in next {
                        w.u32(n).f(1.0);
                    }
                }
                w.u32(0).u32(0);
            }
            let mine = floors.get(r).map(Vec::as_slice).unwrap_or(&[]);
            w.u32(0).u32(mine.len() as u32);
            for (level, height, lines) in mine {
                w.f(*level).f(*height).u8(0);
                shape(&mut w, lines);
                shape(&mut w, &[]);
                w.u32(0);
            }
            // A one-cell grid
            w.u32(1).u32(1).u32(1).zeros(24).u16(0).u16(0).u8(0);
        }
        for _ in 0..portals {
            w.u32(1).zeros(12).u32(0);
        }
        w.u32(links.len() as u32);
        for (i, (a, b)) in links.iter().enumerate() {
            w.u32(0).s("link").u32(i as u32 + 7).u32(0).u8(0).zeros(16);
            w.s(&format!("shermanlevel{}_{}", rooms[a.0].0, a.1)).s(rooms[a.0].0);
            w.s(&format!("shermanlevel{}_{}", rooms[b.0].0, b.1)).s(rooms[b.0].0);
            w.zeros(44).u32(a.2).u32(b.2);
        }
        w.u32(rooms.len() as u32);
        for (r, (name, areas)) in rooms.iter().enumerate() {
            w.s(name);
            for k in 0..areas.len() {
                let mine: Vec<u32> = links.iter().enumerate().filter(|(_, (a, b))| (a.0, a.1) == (r, k) || (b.0, b.1) == (r, k)).map(|(i, _)| i as u32 + 7).collect();
                w.u32(mine.len() as u32);
                for id in mine {
                    w.u32(id);
                }
            }
        }
        w.0
    }

    /// The file of `sht`, with `portals` empty portal records: what the reader keeps comes back
    /// as it was, but for the floor triangles' planes, which the file does not hold
    pub fn write(sht: &Sht, portals: usize) -> Vec<u8> {
        let mut w = W::default();
        w.f(VERSION).u32(0).u32(sht.rooms.len() as u32);
        for room in &sht.rooms {
            w.s(&room.name).u8(1).u8(0).u8(0);
            w.u32(room.floor_tris.len() as u32);
            for t in &room.floor_tris {
                w.u16(t.face).f(t.top).f(t.bottom).u32(16);
                for e in t.edges {
                    w.f(e[0]).f(e[1]).f(e[2]);
                }
                for s in t.sides {
                    w.u8(s as u8);
                }
            }
            w.u32(room.walls.len() as u32);
            for wall in &room.walls {
                w.0.extend(wall_record(wall.flags, wall.bottom, wall.top, [wall.from[0], wall.from[1], wall.to[0], wall.to[1]], wall.normal));
            }
            w.u32(room.areas.len() as u32);
            for area in &room.areas {
                w.s(&area.name).s(&room.name);
                for v in area.bounds {
                    w.f(v);
                }
                w.u32(area.levels.len() as u32);
                for &v in &area.levels {
                    w.f(v);
                }
                w.u32(area.floor_tris.len() as u32);
                for &k in &area.floor_tris {
                    w.u16(k);
                }
                w.u32(0).u32(0);
                let g = &area.grid;
                let size = |k: usize| if g.cells[k] > 0 { (g.max[k] - g.min[k]) / g.cells[k] as f32 } else { 0.0 };
                w.f(g.min[0]).f(g.min[1]).f(g.max[0]).f(g.max[1]).f(size(0)).f(size(1));
                w.u32(g.cells[0] as u32).u32(g.cells[1] as u32).u8((g.cells[0] * g.cells[1] > 0) as u8);
                for c in 0..g.cells[0] * g.cells[1] {
                    let walls = g.walls.get(c).map(Vec::as_slice).unwrap_or(&[]);
                    w.u32(walls.len() as u32);
                    for &k in walls {
                        w.u16(k);
                    }
                    let list = g.cover.get(c).map(Vec::as_slice).unwrap_or(&[]);
                    w.u32(0).u32(list.len() as u32);
                    for &k in list {
                        w.u16(k);
                    }
                    w.zeros(16);
                }
                w.u32(area.nodes.len() as u32);
                for n in &area.nodes {
                    w.f(n.pos[0]).f(n.pos[1]).f(n.pos[2]).u32(n.edges.len() as u32);
                    for &(to, cost) in &n.edges {
                        w.u32(to).f(cost);
                    }
                }
                w.u32(area.cover.len() as u32);
                for c in &area.cover {
                    w.f(c.at[0]).f(c.at[1]).f(c.at[2]).f(c.d1[0]).f(c.d1[1]).f(c.d2[0]).f(c.d2[1]).u8(c.crouch as u8);
                }
                w.u32(0);
            }
            w.u32(0).u32(room.floors.len() as u32);
            for f in &room.floors {
                w.f(f.level).f(f.height).u8(0);
                shape(&mut w, &f.lines);
                shape(&mut w, &f.windows);
                let mut icons = W::default();
                if !f.icons.is_empty() {
                    icons.u32(f.icons.len() as u32);
                    for i in &f.icons {
                        icons.s(&i.name).f(i.at[0]).f(i.at[1]).f(i.at[2]);
                        for v in i.turn {
                            icons.f(v);
                        }
                        icons.f(i.scale[0]).f(i.scale[1]).f(i.scale[2]);
                    }
                }
                w.u32(icons.0.len() as u32).bytes(&icons.0);
            }
            w.u32(1).u32(1).u32(1);
            for v in room.bounds {
                w.f(v);
            }
            w.u16(0).u16(0).u8(0);
        }
        for _ in 0..portals {
            w.u32(1).zeros(12).u32(0);
        }
        w.u32(sht.links.len() as u32);
        for (i, link) in sht.links.iter().enumerate() {
            w.u32(link.kind).s(&link.name).u32(i as u32 + 7).u32(0).u8(0);
            w.f(link.line[0][0]).f(link.line[0][1]).f(link.line[1][0]).f(link.line[1][1]);
            for (r, a) in link.ends {
                w.s(&sht.rooms[r].areas[a].name).s(&sht.rooms[r].name);
            }
            w.zeros(12).f(link.normal[0]).f(link.normal[1]);
            for p in link.points.iter().flatten() {
                w.f(*p);
            }
            w.u32(link.nodes[0]).u32(link.nodes[1]);
        }
        w.u32(sht.rooms.len() as u32);
        for room in &sht.rooms {
            w.s(&room.name);
            for area in &room.areas {
                w.u32(area.links.len() as u32);
                for &l in &area.links {
                    w.u32(l as u32 + 7);
                }
            }
        }
        w.0
    }

    /// The two flat triangles of the floor from (x0, z0) to (x1, z1) at height `y`
    pub fn square(x0: f32, z0: f32, x1: f32, z1: f32, y: f32) -> [FloorTri; 2] {
        let (w, h) = (x1 - x0, z1 - z0);
        // Below the diagonal: x >= x0, z >= z0, (x - x0) / w + (z - z0) / h <= 1
        let low = FloorTri { face: 0, top: y, bottom: y, edges: [[1.0, 0.0, -x0], [0.0, 1.0, -z0], [-1.0 / w, -1.0 / h, x0 / w + z0 / h + 1.0]], sides: [true, true, true], plane: None };
        // Above it: x <= x1, z <= z1, (x - x0) / w + (z - z0) / h >= 1
        let high = FloorTri { edges: [[1.0, 0.0, -x1], [0.0, 1.0, -z1], [-1.0 / w, -1.0 / h, x0 / w + z0 / h + 1.0]], sides: [false, false, false], ..low };
        [low, high]
    }

    /// A level of two rooms: "1" with two areas, the first with two cover points in a 2 x 2
    /// grid and two floor triangles, and "2" with one area; a link between the first areas of
    /// each, and a wall strip in each room
    pub fn cover_level() -> Sht {
        let point = |x: f32, z: f32, crouch: bool| CoverPoint { at: [x, 0.0, z], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch };
        let tri = |face: u16, sides: [bool; 3]| FloorTri { face, top: 10.0, bottom: 0.0, edges: [[1.0, 0.0, 0.0], [0.0, 1.0, -50.0], [1.0, -1.0, 0.5]], sides, plane: None };
        let wall = Wall { flags: 0x5000, bottom: 0.0, top: 300.0, from: [0.0, 0.0], to: [100.0, 0.0], normal: [0.0, 1.0] };
        let area = |name: &str, cover: Vec<CoverPoint>, cells: Vec<Vec<u16>>, links: Vec<usize>, floor_tris: Vec<u16>| Area {
            name: name.into(),
            bounds: [0.0; 6],
            levels: vec![],
            nodes: vec![Node { pos: [5.0, 0.0, 5.0], edges: vec![] }],
            links,
            floor_tris,
            cover,
            grid: Grid { min: [0.0, 0.0], max: [200.0, 100.0], cells: if cells.is_empty() { [0, 0] } else { [2, 2] }, walls: if cells.is_empty() { vec![] } else { vec![vec![0], vec![], vec![], vec![0]] }, cover: cells, floors: vec![] },
            chains: vec![],
        };
        Sht {
            rooms: vec![
                Room {
                    name: "1".into(),
                    floor_tris: vec![tri(3, [true, false, true]), tri(9, [false, true, false])],
                    walls: vec![wall.clone()],
                    areas: vec![
                        area("shermanlevel1", vec![point(10.0, 10.0, false), point(150.0, 80.0, true)], vec![vec![0], vec![], vec![], vec![1]], vec![0], vec![1, 0]),
                        area("shermanlevel1b", vec![], vec![], vec![], vec![]),
                    ],
                    floors: vec![],
                    bounds: [0.0, -10.0, 0.0, 200.0, 300.0, 100.0],
                    cells: [1; 3],
                },
                Room { name: "2".into(), floor_tris: vec![], walls: vec![Wall { flags: 0x0001, ..wall }], areas: vec![area("shermanlevel2", vec![], vec![], vec![0], vec![])], floors: vec![], bounds: [0.0; 6], cells: [1; 3] },
            ],
            links: vec![Link { ends: [(0, 0), (1, 0)], nodes: [0, u32::MAX], line: [[200.0, 0.0], [200.0, 100.0]], normal: [1.0, 0.0], points: [[150.0, 0.0, 50.0], [250.0, 40.0, 50.0]], ..Default::default() }],
        }
    }

    #[test]
    fn cover_points_are_read_29_bytes_each() {
        let level = cover_level();
        let bytes = write(&level, 2);
        let sht = parse(&bytes, 2).unwrap();
        // The lists of floors by cell are not the file's
        assert_eq!(unlisted(&sht), level);
        let area = &sht.rooms[0].areas[0];
        assert_eq!(area.cover[1], CoverPoint { at: [150.0, 0.0, 80.0], d1: [-1.0, 1.0], d2: [1.0, 1.0], crouch: true });
        assert_eq!(area.grid.cover_in(1, 1), &[1]);
        // and each cell's wall strips
        assert_eq!((area.grid.walls_in(0, 0), area.grid.walls_in(0, 1)), (&[0][..], &[][..]));
        assert_eq!(sht.rooms[0].floor_tris[1].face, 9);
        // Every wall strip is kept; the ladder among them is still found
        assert_eq!(sht.rooms.iter().map(|r| r.walls.len()).sum::<usize>(), 2);
        assert_eq!(sht.ladder_walls().map(|(r, _)| r).collect::<Vec<_>>(), vec![1]);
        for n in 0..bytes.len() {
            assert!(parse(&bytes[..n], 2).is_err(), "cut at {n} of {}", bytes.len());
        }
    }

    #[test]
    fn a_cell_is_the_whole_cells_from_the_grids_low_corner_kept_inside_it() {
        let grid = Grid { min: [100.0, -50.0], max: [400.0, 50.0], cells: [3, 4], cover: vec![], walls: vec![], floors: vec![] };
        // 100 a cell along x, 25 along z
        assert_eq!(grid.cell(100.0, -50.0), Some((0, 0)));
        assert_eq!(grid.cell(199.9, -25.1), Some((0, 0)));
        assert_eq!(grid.cell(200.0, -25.0), Some((1, 1)));
        assert_eq!(grid.cell(399.0, 49.0), Some((2, 3)));
        // Outside, it is kept to the nearest cell
        assert_eq!(grid.cell(-5000.0, 9000.0), Some((0, 3)));
        assert_eq!(grid.cell(450.0, -51.0), Some((2, 0)));
        assert_eq!(Grid::default().cell(0.0, 0.0), None);
        assert!(grid.cover_in(9, 9).is_empty() && grid.walls_in(9, 9).is_empty());
    }

    /// A flat triangle at `y` over (0, 0), (100, 0), (0, 100), and its plane
    fn floor_at(y: f32, face: u16) -> FloorTri {
        // x >= 0, z >= 0, x + z <= 100
        FloorTri { face, top: y, bottom: y, edges: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-1.0, -1.0, 100.0]], sides: [true, true, true], plane: None }
    }

    #[test]
    fn a_floor_triangle_holds_what_is_on_its_side_of_every_edge() {
        let t = floor_at(0.0, 0);
        assert!(t.holds(10.0, 10.0) && t.holds(0.0, 0.0) && t.holds(50.0, 50.0));
        assert!(!t.holds(-0.1, 10.0) && !t.holds(60.0, 50.0));
        // The other side of each edge: a side byte of 0 wants at most 0
        let flipped = FloorTri { sides: [false, true, true], ..t };
        assert!(flipped.holds(-10.0, 10.0) && !flipped.holds(10.0, 10.0));
        // A flat one has its height without its plane; a sloping one needs its plane
        assert_eq!(t.height_at(5.0, 5.0), Some(0.0));
        let slope = FloorTri { top: 100.0, bottom: 0.0, ..t };
        assert_eq!(slope.height_at(5.0, 5.0), None);
        let slope = FloorTri { plane: Some([1.0, 0.0, 0.0]), ..slope };
        assert_eq!(slope.height_at(30.0, 5.0), Some(30.0));
    }

    /// A room `name` whose box is `bounds`, with one area per floor
    fn floor_room(name: &str, floors: Vec<FloorTri>, bounds: [f32; 6]) -> Room {
        let areas = (0..floors.len()).map(|k| Area { name: format!("a{k}"), floor_tris: vec![k as u16], ..Area::default() }).collect();
        Room { name: name.into(), floor_tris: floors, areas, bounds, ..Room::default() }
    }

    #[test]
    fn the_area_of_a_point_is_the_floor_under_it_as_the_original_finds_it() {
        let wide = [-1000.0, -1000.0, -1000.0, 1000.0, 1000.0, 1000.0];
        // One room, a floor at 0 and one at 300 over it
        let sht = Sht { rooms: vec![floor_room("1", vec![floor_at(0.0, 0), floor_at(300.0, 1)], wide)], links: vec![] };
        assert_eq!(sht.area_of([10.0, 0.0, 10.0]), Some((0, 0)));
        // Up to 5 below a floor still counts it
        assert_eq!(sht.area_of([10.0, -5.0, 10.0]), Some((0, 0)));
        assert_eq!(sht.area_of([10.0, -5.5, 10.0]), None);
        // Over both, the highest floor of the room wins
        assert_eq!(sht.area_of([10.0, 400.0, 10.0]), Some((0, 1)));
        assert_eq!(sht.area_of([10.0, 296.0, 10.0]), Some((0, 1)));
        assert_eq!(sht.area_of([10.0, 294.0, 10.0]), Some((0, 0)));
        // Off the triangles
        assert_eq!(sht.area_of([90.0, 0.0, 90.0]), None);
        // Within one area, the triangle the point is least above
        let mut one = floor_room("1", vec![floor_at(0.0, 0), floor_at(200.0, 1)], wide);
        one.areas = vec![Area { floor_tris: vec![0, 1], ..Area::default() }, Area { floor_tris: vec![], ..Area::default() }];
        let sht1 = Sht { rooms: vec![one], links: vec![] };
        assert_eq!(sht1.area_of([10.0, 250.0, 10.0]), Some((0, 0)));
        // Across rooms the triangle that reaches highest wins, whatever the room's order
        let low = floor_room("low", vec![floor_at(0.0, 0)], wide);
        let high = floor_room("high", vec![floor_at(300.0, 0)], wide);
        for (rooms, want) in [(vec![low.clone(), high.clone()], 1), (vec![high.clone(), low.clone()], 0)] {
            assert_eq!(Sht { rooms, links: vec![] }.area_of([10.0, 400.0, 10.0]), Some((want, 0)));
        }
        // A room whose box does not hold the point is not looked in: its low corner is in, its high
        // corner is out
        let boxed = floor_room("1", vec![floor_at(0.0, 0)], [0.0, -10.0, 0.0, 50.0, 100.0, 50.0]);
        let sht = Sht { rooms: vec![boxed], links: vec![] };
        assert_eq!(sht.area_of([0.0, 0.0, 0.0]), Some((0, 0)));
        assert_eq!(sht.area_of([50.0, 0.0, 10.0]), None);
        assert_eq!(sht.area_of([10.0, 100.0, 10.0]), None);
        // A sloping floor by its plane
        let ramp = FloorTri { top: 100.0, bottom: 0.0, plane: Some([1.0, 0.0, 0.0]), ..floor_at(0.0, 0) };
        let sht = Sht { rooms: vec![floor_room("1", vec![ramp, floor_at(20.0, 1)], wide)], links: vec![] };
        // On the ramp at 50 (the flat floor at 20 is lower); under the ramp, on the flat floor
        assert_eq!(sht.area_of([50.0, 50.0, 10.0]), Some((0, 0)));
        assert_eq!(sht.area_of([50.0, 15.0, 10.0]), Some((0, 1)));
    }

    #[test]
    fn reads_the_rooms_areas_nodes_and_links() {
        let bytes = file(&[("101", vec![vec![([1.0, 2.0, 3.0], vec![1]), ([4.0, 5.0, 6.0], vec![0])]]), ("102", vec![vec![], vec![([7.0, 8.0, 9.0], vec![])]])],
            &[((0, 0, 1), (1, 1, 0))], 3);
        let sht = parse(&bytes, 3).unwrap();
        assert_eq!(sht.rooms.len(), 2);
        assert_eq!(sht.rooms[0].name, "101");
        assert_eq!(sht.rooms[0].areas[0].nodes[1].pos, [4.0, 5.0, 6.0]);
        assert_eq!(sht.rooms[0].areas[0].nodes[0].edges, vec![(1, 1.0)]);
        assert_eq!(sht.rooms[1].areas.len(), 2);
        assert_eq!(sht.links, vec![Link { ends: [(0, 0), (1, 1)], nodes: [1, 0], name: "link".into(), ..Default::default() }]);
        assert_eq!(sht.rooms[0].areas[0].links, vec![0]);
        assert_eq!(sht.rooms[1].areas[1].links, vec![0]);
        assert!(sht.rooms[1].areas[0].links.is_empty());
        assert_eq!(sht.links[0].node_in(1, 1), Some(0));
        assert_eq!(sht.links[0].node_in(1, 0), None);
    }

    #[test]
    fn a_wall_strip_flagged_as_a_ladder_is_kept_with_its_line_height_and_foot_side() {
        // A wall flagged 0x5001 (a ladder, among other bits) and one that is not
        let ladder = wall_record(0x5001, 100.0, 800.0, [10.0, 50.0, 610.0, 50.0], [0.0, 1.0]);
        let plain = wall_record(0x5000, 0.0, 300.0, [0.0, 0.0, 5.0, 0.0], [0.0, 1.0]);
        let bytes = file_full(&[("1", vec![vec![]]), ("2", vec![vec![]])], &[], 0, &[], &[vec![plain, ladder], vec![]]);
        let sht = parse(&bytes, 0).unwrap();
        assert!(sht.rooms[1].walls.is_empty());
        let found: Vec<_> = sht.ladder_walls().collect();
        assert_eq!(found.len(), 1);
        let (room, wall) = found[0];
        assert_eq!(room, 0);
        assert_eq!((wall.flags, wall.bottom, wall.top, wall.from, wall.to, wall.normal), (0x5001, 100.0, 800.0, [10.0, 50.0], [610.0, 50.0], [0.0, 1.0]));
        assert_eq!(wall.length(), 600.0);
        // A cut short file with walls is refused at every length
        for n in 0..bytes.len() {
            assert!(parse(&bytes[..n], 0).is_err(), "cut at {n}");
        }
    }

    // The ladder walls of the game's levels: cl01's embassy has five, among them the vine trellis
    // at the back door, 526 long, and the data's levels have 99 in 30 levels
    #[test]
    fn the_data_levels_ladder_walls_include_cl01s_trellis() {
        let Ok(folders) = std::fs::read_dir("data/map") else { return };
        let mut maps: Vec<PathBuf> = folders.flatten().flat_map(|f| std::fs::read_dir(f.path()).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).filter(|p| beside(p).is_some()).collect();
        maps.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        maps.dedup_by_key(|p| p.to_string_lossy().to_lowercase());
        if maps.is_empty() {
            eprintln!("no data: skipped");
            return;
        }
        let (mut walls, mut levels) = (0, 0);
        for map in &maps {
            let Ok(level) = crate::map::read(map) else { continue };
            let sht = read(map, level.portals.portals.len()).unwrap_or_else(|e| panic!("{e:#}"));
            let n = sht.ladder_walls().count();
            walls += n;
            levels += (n > 0) as usize;
            if map.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl01")) {
                let found: Vec<_> = sht.ladder_walls().map(|(_, w)| w).collect();
                assert_eq!(found.len(), 5, "{found:?}");
                let trellis = found.iter().find(|w| w.length() > 500.0).expect("the trellis");
                assert!((trellis.length() - 526.3).abs() < 0.5, "{trellis:?}");
                assert!((trellis.from[1] - 34598.6).abs() < 0.1 && (trellis.bottom - 32665.6).abs() < 0.1 && (trellis.top - 33443.7).abs() < 0.1, "{trellis:?}");
                assert_eq!(trellis.normal, [0.0, 1.0]);
            }
        }
        eprintln!("{walls} ladder walls in {levels} of {} levels", maps.len());
        assert_eq!((walls, levels), (99, 30));
    }

    #[test]
    fn each_rooms_floors_hold_the_lines_of_its_outline() {
        let wall = [[0.0, 50.0, 0.0], [10.0, 50.0, 0.0]];
        let side = [[10.0, 50.0, 0.0], [10.0, 50.0, 777.25]];
        let bytes = file_with_floors(&[("1", vec![vec![]]), ("2", vec![vec![]])], &[], 0, &[vec![(1.0, 50.0, vec![wall, side]), (2.5, 300.0, vec![])], vec![]]);
        let sht = parse(&bytes, 0).unwrap();
        assert_eq!(sht.rooms[0].floors, vec![Floor { level: 1.0, height: 50.0, lines: vec![wall, side], ..Default::default() }, Floor { level: 2.5, height: 300.0, lines: vec![], ..Default::default() }]);
        assert!(sht.rooms[1].floors.is_empty());
        // A line to a point the shape does not have: after the last point (its z 777.25) come the
        // count of lines and the pairs; the second pair's first point made 9 of 4
        let mut bad = bytes.clone();
        let z = 777.25f32.to_le_bytes();
        let last = bad.windows(4).position(|x| x == z).expect("the last point");
        assert_eq!(&bad[last + 4..last + 16], &[2, 0, 0, 0, 0, 0, 1, 0, 2, 0, 3, 0]);
        bad[last + 12] = 9;
        assert!(parse(&bad, 0).is_err());
    }

    #[test]
    fn a_cut_short_file_is_refused_at_every_length() {
        let wall = [[0.0, 50.0, 0.0], [10.0, 50.0, 0.0]];
        let bytes = file_with_floors(&[("1", vec![vec![([1.0, 2.0, 3.0], vec![0])]])], &[((0, 0, 0), (0, 0, 0))], 2, &[vec![(1.0, 50.0, vec![wall])]]);
        assert!(parse(&bytes, 2).is_ok());
        for n in 0..bytes.len() {
            assert!(parse(&bytes[..n], 2).is_err(), "cut at {n} of {}", bytes.len());
        }
    }

    #[test]
    fn the_portal_count_must_match_and_nothing_may_be_left_over() {
        let bytes = file(&[("101", vec![vec![([0.0; 3], vec![])]])], &[], 2);
        assert!(parse(&bytes, 2).is_ok());
        assert!(parse(&bytes, 1).is_err());
        assert!(parse(&bytes, 3).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(parse(&longer, 2).is_err());
        let mut wrong = bytes;
        wrong[0] ^= 1;
        assert!(parse(&wrong, 2).is_err(), "another version");
    }

    // Every level the data has reads to its very end, with the portal count of its map
    #[test]
    fn every_level_of_the_data_reads() {
        let folders = std::fs::read_dir("data/map").map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
        let mut maps: Vec<PathBuf> = folders.iter()
            .flat_map(|f| std::fs::read_dir(f).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
            .filter(|p| beside(p).is_some())
            .collect();
        maps.sort();
        maps.dedup_by_key(|p| p.to_string_lossy().to_lowercase());
        if maps.is_empty() {
            eprintln!("no data: skipped");
            return;
        }
        let mut levels = 0;
        for map in &maps {
            let Ok(level) = crate::map::read(map) else { continue };
            let sht = read(map, level.portals.portals.len()).unwrap_or_else(|e| panic!("{e:#}"));
            assert!(!sht.rooms.is_empty(), "{}", map.display());
            levels += 1;
        }
        assert!(levels > 100, "only {levels} levels read");
    }

    /// The corners of a floor triangle across the floor, where its edges meet
    fn corners(t: &FloorTri) -> Vec<[f32; 2]> {
        [(0, 1), (1, 2), (2, 0)].iter().filter_map(|&(i, j)| {
            let ([a1, b1, c1], [a2, b2, c2]) = (t.edges[i], t.edges[j]);
            let det = a1 * b2 - a2 * b1;
            (det.abs() > 1e-9).then(|| [(b1 * c2 - b2 * c1) / det, (c1 * a2 - c2 * a1) / det])
        }).collect()
    }

    /// What a shipped level's file holds of cover and floors, checked: (cover points, crouch
    /// ones, cover points listed in a cell other than the one that holds them, wall strips, floor
    /// triangles, triangles whose plane misses their heights by over 1, cover points whose
    /// `area_of` is their own area)
    fn cover_counts(map: &Path) -> Option<(usize, usize, usize, usize, usize, usize, usize)> {
        let level = crate::map::read(map).ok()?;
        let sht = read_with_planes(map, &level).unwrap_or_else(|e| panic!("{e:#}"));
        let (mut points, mut crouch, mut off_cell, mut walls, mut tris, mut misfit, mut own) = (0, 0, 0, 0, 0, 0, 0);
        for (r, room) in sht.rooms.iter().enumerate() {
            walls += room.walls.len();
            for t in &room.floor_tris {
                tris += 1;
                let plane = t.plane.unwrap_or_else(|| panic!("{}: a triangle of room {} with no plane", map.display(), room.name));
                if corners(t).iter().any(|c| { let y = plane[0] * c[0] + plane[1] * c[1] + plane[2]; y < t.bottom - 1.0 || y > t.top + 1.0 }) {
                    misfit += 1;
                }
            }
            for (a, area) in room.areas.iter().enumerate() {
                for (k, p) in area.cover.iter().enumerate() {
                    points += 1;
                    crouch += p.crouch as usize;
                    // Each point is listed once, in the cell that holds it but for a few on a cell's
                    // edge, listed in the cell below
                    let (i, j) = area.grid.cell(p.at[0], p.at[2]).expect("a grid");
                    off_cell += !area.grid.cover_in(i, j).contains(&(k as u16)) as usize;
                    assert_eq!(area.grid.cover.iter().flatten().filter(|&&n| n == k as u16).count(), 1);
                    own += (sht.area_of(p.at) == Some((r, a))) as usize;
                }
                assert!(area.floor_tris.iter().all(|&k| (k as usize) < room.floor_tris.len()));
            }
        }
        Some((points, crouch, off_cell, walls, tris, misfit, own))
    }

    // cl01's file holds 303 cover points (44 of them for a crouch) in its areas and 6404 wall
    // strips in its rooms; every floor triangle has its plane in the map and fits its heights
    #[test]
    fn cl01_has_303_cover_points_and_6404_wall_strips() {
        let map = Path::new("data/map/cl01/cl01.map");
        if !map.exists() {
            eprintln!("no data: skipped");
            return;
        }
        let counts = cover_counts(map).expect("cl01 reads");
        eprintln!("cl01 {counts:?}");
        assert_eq!(counts, (303, 44, 0, 6404, 1038, 0, 303));
    }

    // cl01's area grids list the room's wall strips near each cell (10081 in all), each one a strip
    // of that room
    #[test]
    fn cl01s_area_cells_list_wall_strips_of_their_own_room() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Ok(level) = crate::map::read(map) else {
            eprintln!("no data: skipped");
            return;
        };
        let sht = read_with_planes(map, &level).unwrap();
        let mut listed = 0;
        for room in &sht.rooms {
            for area in &room.areas {
                assert_eq!(area.grid.walls.len(), area.grid.cells[0] * area.grid.cells[1], "{}", area.name);
                for &k in area.grid.walls.iter().flatten() {
                    assert!((k as usize) < room.walls.len(), "{}: strip {k} of {}", area.name, room.walls.len());
                    listed += 1;
                }
            }
        }
        eprintln!("cl01: {listed} wall strips listed in cells");
        assert_eq!(listed, 10081);
    }

    // Every shipped level reads with its cover points, each in the cell of its area's grid that
    // holds it, and every floor triangle finds its plane in the level's map
    /// The same level with no triangle listed by its cells: every floor is looked for among all of an area's
    fn unlisted(sht: &Sht) -> Sht {
        let mut s = sht.clone();
        s.rooms.iter_mut().flat_map(|r| &mut r.areas).for_each(|a| a.grid.floors.clear());
        s
    }

    /// Asserts that `sht` finds the floors at `p` that it finds with every triangle looked at
    fn finds_as_unlisted(sht: &Sht, full: &Sht, at: (usize, usize), p: V3) {
        assert_eq!(sht.floor_of(p), full.floor_of(p), "the floor at {p:?}");
        assert_eq!(sht.area_floor(at, p), full.area_floor(at, p), "the floor of area {at:?} at {p:?}");
        assert_eq!(sht.mover_floor_own(at, p, p, true), full.mover_floor_own(at, p, p, true), "a body's floor from {at:?} at {p:?}");
    }

    /// The triangle of the corners `c` across the floor, at height `y`
    fn tri_of(c: [[f32; 2]; 3], y: f32) -> FloorTri {
        let mut t = FloorTri { top: y, bottom: y, plane: Some([0.0, 0.0, y]), ..Default::default() };
        for k in 0..3 {
            let (p, q, r) = (c[k], c[(k + 1) % 3], c[(k + 2) % 3]);
            let (a, b) = (q[1] - p[1], p[0] - q[0]);
            let long = a.hypot(b).max(f32::MIN_POSITIVE);
            let e = [a / long, b / long, -(a * p[0] + b * p[1]) / long];
            t.edges[k] = e;
            t.sides[k] = e[0] * r[0] + e[1] * r[1] + e[2] >= 0.0;
        }
        t
    }

    #[test]
    fn a_floor_listed_by_its_cell_is_found_as_among_all_of_them() {
        // A yard of 400 triangles, some past its grid's edge and some nearly a line, at a level's far end
        let mut n = 7u32;
        let mut next = |low: f32, high: f32| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            low + (n >> 8) as f32 / (1 << 24) as f32 * (high - low)
        };
        let o = 30000.0;
        let mut corners: Vec<[[f32; 2]; 3]> = (0..400).map(|_| {
            let (x, z) = (next(o - 200.0, o + 1200.0), next(o - 200.0, o + 1200.0));
            [[x, z], [x + next(-150.0, 150.0), z + next(-150.0, 150.0)], [x + next(-150.0, 150.0), z + next(-150.0, 150.0)]]
        }).collect();
        corners.extend((0..20).map(|k| [[o, o + 50.0 * k as f32], [o + 1000.0, o + 50.0 * k as f32], [o + 500.0, o + 50.0 * k as f32 + 0.01]]));
        let tris: Vec<_> = corners.iter().enumerate().map(|(k, &c)| tri_of(c, k as f32)).collect();
        let grid = Grid { min: [o, o], max: [o + 1000.0, o + 1000.0], cells: [20, 25], ..Default::default() };
        let area = Area { floor_tris: (0..tris.len() as u16).collect(), grid, ..Default::default() };
        let mut room = Room { floor_tris: tris, areas: vec![area], bounds: [o - 500.0, -100.0, o - 500.0, o + 1500.0, 1000.0, o + 1500.0], ..Default::default() };
        room.list_floors();
        let s = Sht { rooms: vec![room], links: Vec::new() };
        let full = unlisted(&s);
        let longest = s.rooms[0].areas[0].grid.floors.iter().map(Vec::len).max().unwrap();
        assert!(longest < 100, "a cell lists {longest} of the 420");
        let mut found = 0;
        for c in &corners {
            for k in 0..3 {
                let mid = [(c[k][0] + c[(k + 1) % 3][0]) / 2.0, (c[k][1] + c[(k + 1) % 3][1]) / 2.0];
                for [x, z] in [c[k], mid, [next(o - 300.0, o + 1300.0), next(o - 300.0, o + 1300.0)]] {
                    let p = [x, next(0.0, 500.0), z];
                    finds_as_unlisted(&s, &full, (0, 0), p);
                    found += full.floor_of(p).is_some() as usize;
                }
            }
        }
        assert!(found > 1000, "only {found} points over a floor");
    }

    #[test]
    fn every_shipped_levels_floors_are_found_by_their_cells_as_among_all_of_them() {
        let (mut points, mut listed) = (0, 0);
        for map in shipped_maps() {
            let Ok(level) = crate::map::read(&map) else { continue };
            let Ok(sht) = read_with_planes(&map, &level) else { continue };
            let full = unlisted(&sht);
            for (r, room) in sht.rooms.iter().enumerate() {
                for (a, area) in room.areas.iter().enumerate() {
                    listed += area.grid.floors.iter().map(Vec::len).sum::<usize>();
                    // Some of each area's triangles: on their corners and just by them, where rounding tells
                    for t in area.floor_tris.iter().step_by(area.floor_tris.len() / 8 + 1).filter_map(|&k| room.floor_tris.get(k as usize)) {
                        for [x, z] in corners(t) {
                            for d in [-0.05, 0.0, 0.05] {
                                finds_as_unlisted(&sht, &full, (r, a), [x + d, t.top + 1.0, z - d]);
                                points += 1;
                            }
                        }
                    }
                }
            }
        }
        eprintln!("{points} points, {listed} triangles listed");
    }

    /// Every level of the install with a `.sht` beside it
    fn shipped_maps() -> Vec<PathBuf> {
        let folders = std::fs::read_dir("data/map").map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
        let mut maps: Vec<PathBuf> = folders.iter()
            .flat_map(|f| std::fs::read_dir(f).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map")))
            .filter(|p| beside(p).is_some())
            .collect();
        maps.sort();
        maps.dedup_by_key(|p| p.to_string_lossy().to_lowercase());
        maps
    }

    #[test]
    fn every_shipped_sht_reads_with_its_cover_points() {
        let maps = shipped_maps();
        if maps.is_empty() {
            eprintln!("no data: skipped");
            return;
        }
        let (mut levels, mut sum) = (0, [0; 7]);
        for map in &maps {
            let Some(c) = cover_counts(map) else { continue };
            levels += 1;
            for (s, n) in sum.iter_mut().zip([c.0, c.1, c.2, c.3, c.4, c.5, c.6]) {
                *s += n;
            }
        }
        eprintln!("{levels} levels: {sum:?}");
        assert!(levels > 100, "only {levels} levels read");
        // 59 points sit on the edge of the cell below the one that holds them; 51 triangles (of
        // 149515) miss their heights by over 1; 14 points are over the floor of another area
        assert_eq!(sum, [48559, 5761, 59, 394029, 149515, 51, 48545]);
    }

    /// Two rooms, one area each, whose floors overlap from x 90 to 110 (a doorway), joined by one
    /// link along x = 100
    fn doorway() -> Sht {
        let floor = |x0: f32, x1: f32| {
            let [a, b] = square(x0, 0.0, x1, 100.0, 0.0);
            Room { floor_tris: vec![a, b], areas: vec![Area { links: vec![0], floor_tris: vec![0, 1], ..Default::default() }], bounds: [x0, -100.0, 0.0, x1, 1000.0, 100.0], ..Default::default() }
        };
        let link = Link { ends: [(0, 0), (1, 0)], nodes: [0, 0], line: [[100.0, 0.0], [100.0, 100.0]], normal: [1.0, 0.0], points: [[100.0, 0.0, 0.0], [100.0, 0.0, 100.0]], ..Default::default() };
        Sht { rooms: vec![floor(0.0, 110.0), floor(90.0, 200.0)], links: vec![link] }
    }

    #[test]
    fn a_man_changes_area_only_by_crossing_a_link() {
        let s = doorway();
        assert_eq!(s.step_area((0, 0), [95.0, 0.0, 50.0], [105.0, 0.0, 50.0]), (1, 0));
        assert_eq!(s.step_area((1, 0), [105.0, 0.0, 50.0], [95.0, 0.0, 50.0]), (0, 0));
        // Not crossing it: the area is kept, though the other's floor is under him too
        assert_eq!(s.step_area((1, 0), [120.0, 0.0, 50.0], [105.0, 0.0, 50.0]), (1, 0));
        // Crossing the link's line beyond its ends is no crossing
        assert_eq!(s.step_area((0, 0), [95.0, 0.0, 150.0], [105.0, 0.0, 150.0]), (0, 0));
        // Starting on the line counts; moving along it does not
        assert_eq!(s.step_area((0, 0), [100.0, 0.0, 50.0], [105.0, 0.0, 50.0]), (1, 0));
        assert_eq!(s.step_area((0, 0), [100.0, 0.0, 50.0], [100.0, 0.0, 60.0]), (0, 0));
    }

    #[test]
    fn the_followed_area_holds_in_the_doorway_and_is_found_again_off_its_floor() {
        let s = doorway();
        // Found by the floor at first: both floors are under x 105, the first room's is taken
        let first = s.follow_area(None, [105.0, 0.0, 50.0]);
        assert_eq!(first.map(|f| f.0), Some((0, 0)));
        // Come in from the second room: it is kept in the doorway, frame after frame
        let mut f = s.follow_area(None, [150.0, 0.0, 50.0]);
        for x in [130.0, 110.0, 105.0, 104.0, 105.5, 103.0] {
            f = s.follow_area(f, [x, 0.0, 50.0]);
            assert_eq!(f.map(|f| f.0), Some((1, 0)), "at {x}");
        }
        f = s.follow_area(f, [95.0, 0.0, 50.0]);
        assert_eq!(f.map(|f| f.0), Some((0, 0)));
        // Put somewhere off the followed area's floor (a jump our mover allows): found again
        let f = s.follow_area(Some(((0, 0), [50.0, 0.0, 50.0])), [180.0, 0.0, 50.0]);
        assert_eq!(f.map(|f| f.0), Some((1, 0)));
    }

    // BT09's stairs: room 259 right over room 159. The view was a storey off, and so drew sky and
    // black, for as long as the man climbed
    #[test]
    fn a_followed_area_a_storey_below_him_is_left_for_the_floor_he_stands_on() {
        let storey = |y: f32| {
            let [a, b] = square(0.0, 0.0, 100.0, 100.0, y);
            Room { floor_tris: vec![a, b], areas: vec![Area { floor_tris: vec![0, 1], ..Default::default() }], bounds: [0.0, -100.0, 0.0, 100.0, 1000.0, 100.0], ..Default::default() }
        };
        let s = Sht { rooms: vec![storey(0.0), storey(460.0)], links: Vec::new() };
        let from = |room: usize, p: V3| s.follow_area(Some(((room, 0), p)), p).map(|f| f.0);
        assert_eq!(from(0, [50.0, 460.0, 50.0]), Some((1, 0)), "up there, he is in the room above");
        assert_eq!(from(1, [50.0, 0.0, 50.0]), Some((0, 0)), "and down here in the one below");
        // On his own floor, and in a jump over it, he is where he was followed to
        assert_eq!(from(0, [50.0, 0.0, 50.0]), Some((0, 0)));
        assert_eq!(from(0, [50.0, 120.0, 50.0]), Some((0, 0)));
        assert_eq!(from(1, [50.0, 520.0, 50.0]), Some((1, 0)));
    }

    /// Two rooms joined by a link along x = 100: the first holds the floor at 0 from x 0 to 200, the second one area per
    /// height of `floors`, its first the one the link leads to
    fn link_over(floors: &[f32]) -> Sht {
        let areas = |floors: &[f32], x0: f32, x1: f32| {
            let tris: Vec<_> = floors.iter().flat_map(|&y| square(x0, 0.0, x1, 100.0, y)).collect();
            let areas = (0..floors.len() as u16).map(|k| Area { links: if k == 0 { vec![0] } else { vec![] }, floor_tris: vec![2 * k, 2 * k + 1], ..Default::default() }).collect();
            Room { floor_tris: tris, areas, bounds: [x0, -100.0, 0.0, x1, 1000.0, 100.0], ..Default::default() }
        };
        let link = Link { ends: [(0, 0), (1, 0)], nodes: [0, 0], line: [[100.0, 0.0], [100.0, 100.0]], normal: [1.0, 0.0], points: [[100.0, 460.0, 0.0], [100.0, 460.0, 100.0]], ..Default::default() };
        Sht { rooms: vec![areas(&[0.0], 0.0, 200.0), areas(floors, 0.0, 200.0)], links: vec![link] }
    }

    /// A hostage under a link of a storey above: it is crossed only as seen from above, and there is no floor there at or
    /// under the probe, so he keeps his area and walks on. Another area of the far room does not take him either
    #[test]
    fn a_hostage_keeps_his_area_under_a_link_whose_other_area_has_no_floor_there() {
        for floors in [&[460.0][..], &[460.0, 20.0]] {
            let s = link_over(floors);
            let mut at = (0, 0);
            let mut x = 95.0;
            while x < 150.0 {
                let found = s.mover_floor(at, [x, 0.0, 50.0], [x + 10.0, 0.0, 50.0], true);
                assert_eq!(found, Some(((0, 0), 0.0)), "at {x} with {floors:?}");
                at = found.unwrap().0;
                x += 10.0;
            }
        }
        // Without the rule the link is taken and the step is refused, as recordings before it were played
        assert_eq!(link_over(&[460.0]).mover_floor((0, 0), [95.0, 0.0, 50.0], [105.0, 0.0, 50.0], false), None);
    }

    #[test]
    fn a_hostage_takes_a_link_whose_other_area_has_a_floor_under_him() {
        for rule in [false, true] {
            // Under the probe 175 over the feet: a step up, and the storey below
            for y in [20.0, 175.0, -460.0] {
                assert_eq!(link_over(&[y]).mover_floor((0, 0), [95.0, 0.0, 50.0], [105.0, 0.0, 50.0], rule), Some(((1, 0), y)), "{y} {rule}");
            }
        }
    }
}

#[cfg(test)]
mod doors_windows_icons {
    // BT02's .sht: its links are doorways (kind 0, named for the map's portal with a number in
    // front) and stair transitions (kind 2); its floors give the stair icons, each where it stands
    #[test]
    fn bt02s_links_name_its_doorways_and_its_floors_give_the_stair_icons() {
        let path = std::path::Path::new("data/map/BT02/bt02.map");
        let Ok(map) = crate::map::read(path) else {
            println!("SKIPPED: no game data");
            return;
        };
        let sht = super::read(path, map.portals.portals.len()).unwrap();
        let count = |k: u32| sht.links.iter().filter(|l| l.kind == k).count();
        assert_eq!((count(0), count(2)), (49, 35));
        let door = sht.links.iter().find(|l| l.name == "0pd303_302").expect("the doorway");
        assert_eq!((door.kind, door.line), (0, [[32497.0, 34405.18], [32497.0, 34285.18]]));
        let icons: Vec<&super::Icon> = sht.rooms.iter().flat_map(|r| &r.floors).flat_map(|f| &f.icons).collect();
        assert!(icons.iter().any(|i| i.name == "stairupicon" && i.at == [33827.0, 32424.5, 31042.0] && i.scale == [1.4; 3]));
        assert!(icons.iter().all(|i| ["stairupicon", "stairdownicon", "ladderupicon", "ladderdownicon"].contains(&i.name.as_str())));
        // Every area lists the planning levels it is on
        assert!(sht.rooms.iter().flat_map(|r| &r.areas).all(|a| !a.levels.is_empty()));
    }

    // A floor's windows and icons and a link's kind and name are written as they are read
    #[test]
    fn windows_icons_and_link_names_go_round_the_writer() {
        let mut sht = super::Sht::default();
        let floor = super::Floor { level: 1.0, height: 5.0, lines: vec![], windows: vec![[[1.0, 5.0, 2.0], [3.0, 5.0, 4.0]]],
            icons: vec![super::Icon { name: "ladderupicon".into(), at: [1.0, 2.0, 3.0], turn: [0.0, 0.0, 0.0, 1.0], scale: [1.4; 3] }] };
        let area = super::Area { name: "a".into(), levels: vec![1.0], ..Default::default() };
        sht.rooms.push(super::Room { name: "1".into(), areas: vec![area.clone(), area], floors: vec![floor], ..Default::default() });
        sht.links.push(super::Link { kind: 0, name: "0pd1_1".into(), ends: [(0, 0), (0, 1)], ..Default::default() });
        sht.rooms[0].areas[0].links = vec![0];
        sht.rooms[0].areas[1].links = vec![0];
        let back = super::parse(&super::tests::write(&sht, 0), 0).unwrap();
        assert_eq!(back.rooms[0].floors, sht.rooms[0].floors);
        assert_eq!((back.links[0].kind, back.links[0].name.as_str()), (0, "0pd1_1"));
        assert_eq!(back.rooms[0].areas[0].levels, [1.0]);
    }
}
