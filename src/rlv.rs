//! The level's table (`.rlv`) of the two lights that fall on a man standing in each part of each room. Each room
//! is cut into the grid its `.sht` gives, and each cell names up to two lights of the room's list.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::sht;
use crate::map::object_room;

type V3 = [f32; 3];

/// The first word of the file
const KIND: u32 = 1;
/// The box is this much larger on every side when the size of a cell is taken
const MARGIN: f32 = 5.0;

/// The lights of one cell: their places in the room's list, the first the man's first light
pub type Picks = [Option<usize>; 2];

struct Room {
    low: V3,
    size: V3,
    cells: [usize; 3],
    picks: Vec<Picks>,
}

/// The table of a level
pub struct Rlv {
    rooms: HashMap<u32, Room>,
}

/// The `.rlv` beside the level's map
pub fn beside(map: &Path) -> Option<PathBuf> {
    let stem = map.file_stem()?.to_string_lossy().into_owned();
    crate::util::find_file(map.parent()?, &stem, "rlv")
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    ensure!(n <= bytes.len(), "the file is cut short");
    let (head, rest) = bytes.split_at(n);
    *bytes = rest;
    Ok(head)
}

fn word(bytes: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(bytes, 4)?.try_into()?))
}

/// Reads the table of a level whose rooms are `rooms` (its `.sht`'s); `lights` says how many lights the room of a
/// number has, past which no place may point. A file that does not fit them is refused.
pub fn parse(mut bytes: &[u8], rooms: &[sht::Room], lights: &dyn Fn(u32) -> usize) -> Result<Rlv> {
    ensure!(word(&mut bytes)? == KIND, "not a table of lights");
    let count = word(&mut bytes)?;
    let mut read = HashMap::new();
    for _ in 0..count {
        let length = word(&mut bytes)? as usize;
        let name = take(&mut bytes, length)?;
        let name = String::from_utf8_lossy(name.strip_suffix(&[0]).unwrap_or(name)).into_owned();
        let Some(room) = rooms.iter().find(|r| r.name == name) else { bail!("no room {name} in the .sht") };
        let cells = room.cells;
        let n = cells.iter().try_fold(1usize, |n, &c| n.checked_mul(c)).context("the grid is too large")?;
        let data = take(&mut bytes, n.checked_mul(4).context("the grid is too large")?)?;
        let number = object_room(&name);
        let most = number.map_or(0, lights);
        let mut picks = Vec::with_capacity(n);
        for cell in data.chunks_exact(4) {
            let mut two = [None; 2];
            for (place, raw) in two.iter_mut().zip(cell.chunks_exact(2)) {
                let at = i16::from_le_bytes(raw.try_into()?);
                if at >= 0 {
                    ensure!((at as usize) < most, "room {name} has no light {at}");
                    *place = Some(at as usize);
                }
            }
            picks.push(two);
        }
        let low = [room.bounds[0], room.bounds[1], room.bounds[2]];
        let size = [0, 1, 2].map(|k| (room.bounds[k + 3] - room.bounds[k] + 2.0 * MARGIN) / cells[k].max(1) as f32);
        if let Some(number) = number {
            read.insert(number, Room { low, size, cells, picks });
        }
    }
    ensure!(bytes.is_empty(), "the file goes on past its last room");
    Ok(Rlv { rooms: read })
}

impl Rlv {
    /// Of the cells of `room`, how many name no light, and how many there are
    #[cfg(test)]
    pub(crate) fn without_light(&self, room: u32) -> Option<(usize, usize)> {
        let picks = &self.rooms.get(&room)?.picks;
        Some((picks.iter().filter(|p| p[0].is_none()).count(), picks.len()))
    }

    /// The lights of the cell of `room` that holds `at`, the low corner of a man's box, held inside the room's
    /// grid; none for a room the table does not hold
    pub fn picks(&self, room: u32, at: V3) -> Option<Picks> {
        let r = self.rooms.get(&room)?;
        if r.picks.is_empty() {
            return None;
        }
        let [i, j, k] = [0, 1, 2].map(|k| (((at[k] - r.low[k]) / r.size[k]) as i64).clamp(0, r.cells[k] as i64 - 1) as usize);
        r.picks.get((i * r.cells[1] + j) * r.cells[2] + k).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(name: &str, cells: [usize; 3]) -> sht::Room {
        sht::Room { name: name.to_string(), bounds: [0.0, 0.0, 0.0, 190.0, 290.0, 390.0], cells, ..Default::default() }
    }

    /// A table of the rooms `rooms`, each a name and its cells' two places
    fn file(kind: u32, rooms: &[(&str, Vec<[i16; 2]>)]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend((rooms.len() as u32).to_le_bytes());
        for (name, cells) in rooms {
            out.extend((name.len() as u32 + 1).to_le_bytes());
            out.extend(name.as_bytes());
            out.push(0);
            out.extend(cells.iter().flatten().flat_map(|v| v.to_le_bytes()));
        }
        out
    }

    /// Two rooms: room 1 of 2 x 3 x 4 cells, each naming its own number and no second; room 2 of one cell
    fn two() -> (Vec<sht::Room>, Vec<u8>) {
        let rooms = vec![room("1_a", [2, 3, 4]), room("2_b", [1, 1, 1])];
        let one = (0..24).map(|i| [i, -1]).collect();
        let bytes = file(1, &[("2_b", vec![[3, 1]]), ("1_a", one)]);
        (rooms, bytes)
    }

    #[test]
    fn cells_run_with_x_outermost_then_y_then_z() {
        let (rooms, bytes) = two();
        let table = parse(&bytes, &rooms, &|_| 24).unwrap();
        // Cells of (190 + 10) / 2, (290 + 10) / 3 and (390 + 10) / 4: 100 each way, from the box's own low corner
        assert_eq!(table.picks(1, [0.0, 0.0, 0.0]), Some([Some(0), None]));
        assert_eq!(table.picks(1, [0.0, 0.0, 100.0]), Some([Some(1), None]));
        assert_eq!(table.picks(1, [0.0, 100.0, 0.0]), Some([Some(4), None]));
        assert_eq!(table.picks(1, [100.0, 0.0, 0.0]), Some([Some(12), None]));
        assert_eq!(table.picks(1, [99.0, 199.0, 299.0]), Some([Some(6), None]));
        assert_eq!(table.picks(2, [10.0, 10.0, 10.0]), Some([Some(3), Some(1)]));
        assert_eq!(table.picks(3, [0.0; 3]), None);
    }

    #[test]
    fn a_man_at_the_box_s_edge_or_outside_it_takes_the_nearest_cell() {
        let (rooms, bytes) = two();
        let table = parse(&bytes, &rooms, &|_| 24).unwrap();
        assert_eq!(table.picks(1, [-500.0, -500.0, -500.0]), Some([Some(0), None]));
        assert_eq!(table.picks(1, [190.0, 190.0, 390.0]), Some([Some(19), None]));
        assert_eq!(table.picks(1, [5000.0, 5000.0, 5000.0]), Some([Some(23), None]));
    }

    #[test]
    fn a_cut_file_a_wrong_number_and_a_place_past_the_list_are_refused() {
        let (rooms, bytes) = two();
        for cut in 0..bytes.len() {
            assert!(parse(&bytes[..cut], &rooms, &|_| 24).is_err(), "cut at {cut}");
        }
        assert!(parse(&file(2, &[("2_b", vec![[0, -1]])]), &rooms, &|_| 1).is_err());
        assert!(parse(&file(1, &[("9_z", vec![[0, -1]])]), &rooms, &|_| 1).is_err());
        assert!(parse(&file(1, &[("2_b", vec![[1, -1]])]), &rooms, &|_| 1).is_err());
        assert!(parse(&[&bytes[..], &[0]].concat(), &rooms, &|_| 24).is_err());
    }
}
