//! Focus moving between the original's widgets with a pad's d-pad or stick, or the arrow keys: to
//! the nearest widget in that direction on the 640x480 grid.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// A widget that can take the focus: its rectangle on the grid
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Spot {
    pub fn centre(&self) -> [f32; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }
}

/// The spot to move to from `from` going `dir`, or None when nothing lies that way. A spot counts
/// as that way when its centre is past the current one's edge in that direction (or past its
/// centre, for spots that overlap); the nearest wins, the distance across the direction weighing
/// twice the distance along it, so a column or a row is followed before a jump to the side.
pub fn step(spots: &[Spot], from: usize, dir: Dir) -> Option<usize> {
    let a = *spots.get(from)?;
    let [ax, ay] = a.centre();
    let mut best: Option<(f32, usize)> = None;
    for (i, b) in spots.iter().enumerate() {
        if i == from {
            continue;
        }
        let [bx, by] = b.centre();
        let (along, across) = match dir {
            Dir::Up => (ay - by, (bx - ax).abs()),
            Dir::Down => (by - ay, (bx - ax).abs()),
            Dir::Left => (ax - bx, (by - ay).abs()),
            Dir::Right => (bx - ax, (by - ay).abs()),
        };
        if along <= 0.5 {
            continue;
        }
        let score = along + 2.0 * across;
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(x: f32, y: f32) -> Spot {
        Spot { x, y, w: 100.0, h: 20.0 }
    }

    #[test]
    fn a_column_is_walked_in_order_and_ends() {
        // The main menu: eight buttons 30 apart
        let col: Vec<Spot> = (0..8).map(|k| spot(430.0, 230.0 + 30.0 * k as f32)).collect();
        assert_eq!(step(&col, 0, Dir::Down), Some(1));
        assert_eq!(step(&col, 3, Dir::Up), Some(2));
        assert_eq!(step(&col, 7, Dir::Down), None);
        assert_eq!(step(&col, 0, Dir::Left), None);
    }

    #[test]
    fn sideways_goes_to_the_nearest_in_that_direction() {
        // Custom mission: three lists side by side, buttons below the first
        let spots = [spot(25.0, 61.0), spot(179.0, 61.0), spot(405.0, 61.0), spot(24.0, 399.0), spot(24.0, 429.0), spot(483.0, 429.0)];
        assert_eq!(step(&spots, 0, Dir::Right), Some(1));
        assert_eq!(step(&spots, 1, Dir::Right), Some(2));
        assert_eq!(step(&spots, 2, Dir::Left), Some(1));
        assert_eq!(step(&spots, 0, Dir::Down), Some(3));
        assert_eq!(step(&spots, 4, Dir::Right), Some(5));
        assert_eq!(step(&spots, 5, Dir::Up), Some(2));
    }
}
