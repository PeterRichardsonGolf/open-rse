//! The geometry of the room orders, as the original works it out: the doorway a room step means, the spots of the stack on both sides
//! of it, the point on the doorway the thrower aims at, the frag's check for teammates where it
//! will land, and the sectors of a room clear. Pure: the world comes in as closures, so each rule
//! is tested on its own.

type V3 = [f32; 3];

/// How far a room step's point may be from the doorway it means (350 units)
pub const DOORWAY_NEAR: f32 = 350.0;
/// The stack: how far out from the doorway on the team's side, and the gap past the doorway's
/// edge before the first spot; when the door swings to the team's side, further out and a smaller
/// gap
pub const STACK_OUT: f32 = 40.0;
pub const STACK_OUT_SWING: f32 = 140.0;
pub const STACK_GAP: f32 = 20.0;
pub const STACK_GAP_SWING: f32 = 10.0;
/// The spacing of the spots along the wall, and how many there may be on a side (the
/// probe is 360 = 90 * 4.0 long past the gap)
pub const STACK_SPACING: f32 = 90.0;
pub const STACK_PER_SIDE: usize = 4;
/// The thrower's aim on the doorway: kept this far in from an end
pub const AIM_IN: f32 = 20.0;
/// The power the thrower holds the throw to before it lets go
pub const THROW_POWER: f32 = 0.9;
/// The thrower walks back to its spot when it is further than this from it (2500 = 50^2)
pub const BACK_TO_SPOT: f32 = 50.0;
/// After the throw, how long the team waits before it drops the step: a flashbang, a frag
pub const AFTER_FLASH: f32 = 2.0;
pub const AFTER_FRAG: f32 = 4.0;
/// The frag's check: a level line this long from the throw, bouncing off
/// walls with what is left of it times this, so many times at most; the throw is called off with a
/// teammate this near the end with a clear line to it, or this near it at all
pub const FRAG_LINE: f32 = 2000.0;
pub const FRAG_BOUNCE_KEEP: f32 = 0.09;
pub const FRAG_BOUNCES: usize = 10;
pub const FRAG_CLEAR_NEAR: f32 = 600.0;
pub const FRAG_ANY_NEAR: f32 = 200.0;
/// A room clear: how far from the room's point each sector is, and for a team of one
pub const CLEAR_REACH: f32 = 180.0;
pub const CLEAR_REACH_ALONE: f32 = 70.0;
/// It ends this long after it began, once all are at their sectors
pub const CLEAR_SECONDS: f32 = 3.5;
/// BreachDoor: the carrier places the charge from this near the door's handle, and
/// then goes this far back along the doorway's normal
pub const CHARGE_REACH: f32 = 65.0;
pub const CHARGE_BACK: f32 = 200.0;
/// ShotgunBreach: the shooter fires from within 65 of the point (4225 = 65^2), here
/// standing this far out from the door on the team's side, and with a teammate in its line it
/// waits, signalling every 4.4 s
pub const SHOOT_REACH: f32 = 65.0;
pub const SHOOT_STAND: f32 = 50.0;
pub const SHOOT_SIGNAL: f32 = 4.4;

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn mul(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn flat_unit(v: V3) -> Option<V3> {
    let l = (v[0] * v[0] + v[2] * v[2]).sqrt();
    (l > 1e-4).then(|| [v[0] / l, 0.0, v[2] / l])
}

fn dist(a: V3, b: V3) -> f32 {
    dot(sub(a, b), sub(a, b)).sqrt()
}

/// A doorway: its middle on the floor, the unit along the wall, the unit out of it toward the
/// team's side, and how wide it is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doorway {
    pub centre: V3,
    pub along: V3,
    pub normal: V3,
    pub width: f32,
}

impl Doorway {
    /// A doorway from its middle, a direction along it and its width; the normal is the
    /// horizontal at a right angle to `along`, either way (see `toward`)
    pub fn new(centre: V3, along: V3, width: f32) -> Option<Doorway> {
        let along = flat_unit(along)?;
        Some(Doorway { centre, along, normal: [along[2], 0.0, -along[0]], width: width.max(1.0) })
    }

    /// The same doorway with its normal turned toward `side`: the side the team stands on
    pub fn toward(mut self, side: V3) -> Doorway {
        if dot(sub(side, self.centre), self.normal) < 0.0 {
            self.normal = mul(self.normal, -1.0);
        }
        self
    }

    /// How far `p` is past the doorway into the room (the side away from the team); negative on
    /// the team's side
    pub fn depth(&self, p: V3) -> f32 {
        -dot(sub(p, self.centre), self.normal)
    }

    /// How far along the doorway `p` is from its middle
    pub fn across(&self, p: V3) -> f32 {
        dot(sub(p, self.centre), self.along)
    }

    /// A point inside the room, `depth` past the doorway's middle
    pub fn inside(&self, depth: f32) -> V3 {
        add(self.centre, mul(self.normal, -depth))
    }
}

/// Which side of the doorway a stack spot is on: along `-along` or `+along`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Minus,
    Plus,
}

/// The spots of the stack for a team of `count` (file order), with `opener` and `thrower` its
/// indices (the same when there is one member), as the original lays them out: from a
/// base point out from the doorway on the team's side, along the wall each way as far as `probe`
/// (from, unit direction, length: the distance to what stops a body, if anything) finds room, a
/// spot each `STACK_SPACING`, at most `STACK_PER_SIDE` a side. The opener takes the first on the
/// minus side, the thrower the first on the other; the rest fill the plus side behind the thrower,
/// then the minus side. `swing` is whether the door swings to the team's side. A member with no
/// room gets none.
pub fn stack_spots(d: &Doorway, swing: bool, count: usize, opener: usize, thrower: usize, probe: impl Fn(V3, V3, f32) -> Option<f32>) -> Vec<Option<(V3, Side)>> {
    let (out, gap) = if swing { (STACK_OUT_SWING, STACK_GAP_SWING) } else { (STACK_OUT, STACK_GAP) };
    let base = add(d.centre, mul(d.normal, out));
    let half = d.width * 0.5;
    let room_on = |dir: V3| -> usize {
        let reach = STACK_SPACING * STACK_PER_SIDE as f32 + gap + half;
        let free = probe(base, dir, reach).map_or(STACK_SPACING * STACK_PER_SIDE as f32, |hit| hit - half);
        ((free / STACK_SPACING).floor().max(0.0) as usize).min(STACK_PER_SIDE)
    };
    let dir_of = |s: Side| if s == Side::Plus { d.along } else { mul(d.along, -1.0) };
    let capacity = [room_on(dir_of(Side::Minus)), room_on(dir_of(Side::Plus))];
    let mut used = [0usize; 2];
    let index = |s: Side| if s == Side::Plus { 1 } else { 0 };
    let mut spots: Vec<Option<(V3, Side)>> = vec![None; count];
    let take = |s: Side, used: &mut [usize; 2]| -> Option<(V3, Side)> {
        let i = index(s);
        if used[i] >= capacity[i] {
            return None;
        }
        let k = used[i] as f32;
        used[i] += 1;
        Some((add(base, mul(dir_of(s), half + gap + (k + 0.5) * STACK_SPACING)), s))
    };
    let other = |s: Side| if s == Side::Plus { Side::Minus } else { Side::Plus };
    // The opener first, on the minus side if it has room
    if opener < count && opener != thrower {
        spots[opener] = take(Side::Minus, &mut used).or_else(|| take(Side::Plus, &mut used));
    }
    // The thrower on the other side from the opener
    if thrower < count {
        let first = match spots.get(opener).copied().flatten() {
            Some((_, s)) if opener != thrower => other(s),
            _ => Side::Plus,
        };
        spots[thrower] = take(first, &mut used).or_else(|| take(other(first), &mut used));
    }
    // The rest, in file order: the plus side, then the minus side
    for k in 0..count {
        if k == opener || k == thrower {
            continue;
        }
        spots[k] = take(Side::Plus, &mut used).or_else(|| take(Side::Minus, &mut used));
    }
    spots
}

/// Where the thrower at `eye` aims: a point on the doorway's line at the
/// eye's height, the first of these that `clear` (from, to) finds a clear line to: the point of
/// the doorway nearest the eye when it is more than `AIM_IN` from both ends, `AIM_IN` in from the
/// near end, the middle, `AIM_IN` in from the far end
pub fn aim_point(d: &Doorway, eye: V3, clear: impl Fn(V3, V3) -> bool) -> Option<V3> {
    let half = d.width * 0.5;
    let at = d.across(eye);
    // From the near end, where the eye is
    let sign = if at >= 0.0 { 1.0 } else { -1.0 };
    let near_end = sign * half;
    let s_proj = (near_end - at) * sign;
    let point = |s: f32| {
        let off = near_end - sign * s;
        [d.centre[0] + d.along[0] * off, eye[1], d.centre[2] + d.along[2] * off]
    };
    let mut tries = Vec::new();
    if s_proj > AIM_IN && s_proj < d.width - AIM_IN {
        tries.push(s_proj);
    }
    tries.extend([AIM_IN.min(half), half, (d.width - AIM_IN).max(half)]);
    tries.into_iter().map(point).find(|&p| clear(eye, p))
}

/// Where a level line from `from` toward `to` ends: `FRAG_LINE` long, and at each wall
/// `cast` (from, unit direction, length: distance and the surface's normal) finds it turns off
/// it with what is left of it times `FRAG_BOUNCE_KEEP`, at most `FRAG_BOUNCES` times
pub fn frag_landing(from: V3, to: V3, cast: impl Fn(V3, V3, f32) -> Option<(f32, V3)>) -> V3 {
    let Some(mut dir) = flat_unit(sub(to, from)) else { return from };
    let mut at = from;
    let mut left = FRAG_LINE;
    for _ in 0..=FRAG_BOUNCES {
        match cast(at, dir, left) {
            Some((hit, normal)) if left > 1.0 => {
                let hit = hit.max(0.0).min(left);
                at = add(at, mul(dir, (hit - 1.0).max(0.0)));
                left = (left - hit) * FRAG_BOUNCE_KEEP;
                let n = flat_unit(normal).unwrap_or(mul(dir, -1.0));
                let r = sub(dir, mul(n, 2.0 * dot(dir, n)));
                dir = flat_unit(r).unwrap_or(mul(dir, -1.0));
            }
            _ => return add(at, mul(dir, left)),
        }
    }
    at
}

/// Whether a frag thrown to land at `landing` is called off: a teammate within
/// `FRAG_CLEAR_NEAR` of it with a clear line (`clear`), or any within `FRAG_ANY_NEAR`
pub fn frag_unsafe(landing: V3, mates: &[V3], clear: impl Fn(V3, V3) -> bool) -> bool {
    mates.iter().any(|&m| {
        let d = dist(m, landing);
        d < FRAG_ANY_NEAR || (d < FRAG_CLEAR_NEAR && clear(landing, m))
    })
}

/// The sectors of a room clear around the room's point `at`, for the way `ahead` the team comes
/// in: ahead, left, right, ahead-left at 45 degrees, ahead-right, each `CLEAR_REACH`
/// from it (`CLEAR_REACH_ALONE` for a team of one)
pub fn clear_sectors(at: V3, ahead: V3, alone: bool) -> Vec<V3> {
    let Some(f) = flat_unit(ahead) else { return Vec::new() };
    let left = [f[2], 0.0, -f[0]];
    let reach = if alone { CLEAR_REACH_ALONE } else { CLEAR_REACH };
    let k = std::f32::consts::FRAC_1_SQRT_2;
    [f, left, mul(left, -1.0), add(mul(f, k), mul(left, k)), sub(mul(f, k), mul(left, k))].into_iter().map(|d| add(at, mul(d, reach))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A doorway 90 wide in the plane z = 0 along x, the team on the -z side
    fn door90() -> Doorway {
        Doorway::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 90.0).unwrap().toward([0.0, 0.0, -300.0])
    }

    #[test]
    fn the_normal_points_to_the_teams_side_and_depth_is_into_the_room() {
        let d = door90();
        assert_eq!(d.normal, [0.0, 0.0, -1.0]);
        assert!((d.depth([0.0, 0.0, 250.0]) - 250.0).abs() < 1e-3);
        assert!(d.depth([0.0, 0.0, -100.0]) < 0.0);
        assert_eq!(d.inside(100.0), [0.0, 0.0, 100.0]);
    }

    #[test]
    fn the_stack_puts_the_opener_and_the_thrower_first_on_each_side_and_the_rest_behind_the_thrower() {
        let d = door90();
        let spots = stack_spots(&d, false, 4, 1, 0, |_, _, _| None);
        let s: Vec<(V3, Side)> = spots.iter().map(|s| s.unwrap()).collect();
        // Thrower (0): plus side, first spot: 45 + 20 + 45 along, 40 out
        assert_eq!(s[0].1, Side::Plus);
        assert!((s[0].0[0] - 110.0).abs() < 1e-3 && (s[0].0[2] + 40.0).abs() < 1e-3, "{:?}", s[0]);
        // Opener (1): minus side, first spot
        assert_eq!(s[1].1, Side::Minus);
        assert!((s[1].0[0] + 110.0).abs() < 1e-3 && (s[1].0[2] + 40.0).abs() < 1e-3, "{:?}", s[1]);
        // The rest behind the thrower, 90 apart
        assert_eq!((s[2].1, s[3].1), (Side::Plus, Side::Plus));
        assert!((s[2].0[0] - 200.0).abs() < 1e-3 && (s[3].0[0] - 290.0).abs() < 1e-3);
    }

    #[test]
    fn a_door_swinging_to_the_team_puts_the_stack_further_out_with_a_smaller_gap() {
        let s = stack_spots(&door90(), true, 2, 1, 0, |_, _, _| None);
        let (t, o) = (s[0].unwrap().0, s[1].unwrap().0);
        assert!((t[2] + 140.0).abs() < 1e-3 && (t[0] - 100.0).abs() < 1e-3, "{t:?}");
        assert!((o[0] + 100.0).abs() < 1e-3);
    }

    #[test]
    fn a_wall_near_one_side_sends_the_rest_to_the_other_and_four_a_side_at_most() {
        let d = door90();
        // The plus side has a wall 150 off the middle: room for one past the edge (150 - 45 = 105 -> 1)
        let probe = |_: V3, dir: V3, _: f32| (dir[0] > 0.0).then_some(150.0);
        let s = stack_spots(&d, false, 6, 1, 0, probe);
        let sides: Vec<Option<Side>> = s.iter().map(|x| x.map(|x| x.1)).collect();
        assert_eq!(sides, [Some(Side::Plus), Some(Side::Minus), Some(Side::Minus), Some(Side::Minus), Some(Side::Minus), None]);
        // Nine members: four a side and the one left over gets none
        let s = stack_spots(&d, false, 9, 1, 0, |_, _, _| None);
        assert_eq!(s.iter().filter(|x| x.is_some()).count(), 8);
        assert!(s[8].is_none());
    }

    #[test]
    fn with_one_member_it_both_opens_and_throws_from_the_plus_side() {
        let s = stack_spots(&door90(), false, 1, 0, 0, |_, _, _| None);
        assert_eq!(s[0].unwrap().1, Side::Plus);
    }

    #[test]
    fn the_aim_is_on_the_doorway_at_eye_height_near_the_throwers_end() {
        let d = door90();
        let eye = [110.0, 160.0, -40.0];
        let p = aim_point(&d, eye, |_, _| true).unwrap();
        // 20 in from the near (plus) end: x = 45 - 20
        assert!((p[0] - 25.0).abs() < 1e-3 && p[1] == 160.0 && p[2].abs() < 1e-3, "{p:?}");
        // Standing square in front, the point nearest the eye
        let p = aim_point(&d, [10.0, 150.0, -200.0], |_, _| true).unwrap();
        assert!((p[0] - 10.0).abs() < 1e-3, "{p:?}");
        // The near end blocked: the middle
        let p = aim_point(&d, eye, |_, to| to[0] < 20.0).unwrap();
        assert!(p[0].abs() < 1e-3, "{p:?}");
        assert!(aim_point(&d, eye, |_, _| false).is_none());
    }

    #[test]
    fn the_frag_line_runs_level_and_turns_off_walls_keeping_a_little() {
        // A wall at z = 500 facing -z
        let cast = |from: V3, dir: V3, len: f32| {
            if dir[2] <= 0.0 {
                return None;
            }
            let t = (500.0 - from[2]) / dir[2];
            (t >= 0.0 && t <= len).then_some((t, [0.0, 0.0, -1.0]))
        };
        let end = frag_landing([0.0, 150.0, 0.0], [0.0, 150.0, 10.0], cast);
        // 500 to the wall, then (2000 - 500) * 0.09 = 135 back
        assert!((end[2] - (500.0 - 1.0 - 135.0)).abs() < 2.0, "{end:?}");
        assert_eq!(end[1], 150.0);
    }

    #[test]
    fn a_frag_is_called_off_with_a_mate_near_where_it_lands() {
        let land = [0.0, 0.0, 0.0];
        assert!(frag_unsafe(land, &[[150.0, 0.0, 0.0]], |_, _| false), "any within 200");
        assert!(frag_unsafe(land, &[[500.0, 0.0, 0.0]], |_, _| true), "in sight within 600");
        assert!(!frag_unsafe(land, &[[500.0, 0.0, 0.0]], |_, _| false), "out of sight beyond 200");
        assert!(!frag_unsafe(land, &[[700.0, 0.0, 0.0]], |_, _| true));
    }

    #[test]
    fn the_room_clear_has_five_sectors_ahead_left_right_and_the_two_diagonals() {
        let s = clear_sectors([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], false);
        assert_eq!(s.len(), 5);
        assert!(dist(s[0], [0.0, 0.0, 180.0]) < 1e-3);
        assert!((s[1][2]).abs() < 1e-3 && (s[1][0].abs() - 180.0).abs() < 1e-3);
        assert!((s[1][0] + s[2][0]).abs() < 1e-3, "left and right are opposite");
        assert!((s[3][2] - 127.28).abs() < 0.1 && (s[4][2] - 127.28).abs() < 0.1);
        assert!(dist(clear_sectors([0.0; 3], [1.0, 0.0, 0.0], true)[0], [70.0, 0.0, 0.0]) < 1e-3);
    }
}
