//! The walk sweep: whether a character could walk straight from one point to another across the
//! level's floor areas (the level's `.sht`), as the original asks before a patrol's wait and before
//! a peek out of cover.
//!
//! The line is followed across the floor, area by area: where it leaves an area through one of the
//! area's links it goes on in the area at the link's other end, with no test of height there. In
//! each area the room's wall strips listed in the area's grid cells near the line are tested, but
//! for ladders. A strip the line crosses is looked at by the swept area's floors two units along
//! the line either side of it (`wall`): on equal floors, a strip a step or more above them
//! blocks the way unless it is wholly overhead; between two floors less than a step apart it
//! blocks when it stands a step or more above either; floors a step to 175 apart are passed
//! whatever the strip; further apart, the way is blocked. A strip crossed and not blocking is a
//! ledge on the way. A strip whose end comes within a character's radius of the line blocks it
//! too (the body would catch the corner). Doors are not strips: a way through a shut door is
//! clear. Recordings made before version 102 replay with the rule before (`wall_before`).

use crate::sht::{Sht, Wall, LADDER_FLAG};

type V3 = [f32; 3];

/// A character's radius, as the original's rules give it: how near the end of a wall the line may
/// pass (and, by the rule before version 102, half how far out the floors either side of a wall
/// are looked for)
pub const RADIUS: f32 = 36.25;
/// The highest a wall may stand over the floor and not block the way, and the least height
/// between two floors that makes a ledge
pub const STEP: f32 = 61.0;
/// The most height between two floors that is still a ledge, not a drop or a wall
pub const LEDGE: f32 = 175.0;
/// The sweep's height: a strip starting this far over equal floors either side of it, or more,
/// is passed under (by the rule before version 102, the floors were looked for from this far above
/// the line)
pub const HEIGHT: f32 = 180.0;
/// How near on x and on z the two ends of a walk are for it to go nowhere across the floor
const SAME: f32 = 0.0001;
/// The most areas a line is followed through
const MOST_AREAS: usize = 64;
/// How near two stops of a wall line are for them to be at one place
const TIE: f32 = 0.001;
/// How far past a link's line a wall line looks for its next link from
const PAST: f32 = 1.0;

/// What the sweep found on the way
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sweep {
    /// Nothing in the way
    Clear,
    /// A strip crossed on the way that does not block it (a low wall, a step, or a floor a step or
    /// more higher or lower)
    Ledge,
    /// A wall, a drop, or no floor
    Blocked,
}

impl Sweep {
    /// Whether the way is clear: no wall and no ledge
    pub fn clear(self) -> bool {
        self == Sweep::Clear
    }
}

/// The walk sweep from `from` to `to` (see the module's text) at the default character `RADIUS`.
/// A start over no floor of the level is blocked.
pub fn sweep(sht: &Sht, from: V3, to: V3) -> Sweep {
    sweep_with_radius(sht, from, to, RADIUS)
}

/// The walk sweep from `from` to `to` with an explicit clearance `radius` (and `HEIGHT` = 180).
pub fn sweep_with_radius(sht: &Sht, from: V3, to: V3, radius: f32) -> Sweep {
    sweep_by(sht, from, to, radius, true)
}

/// The walk sweep from `from` to `to` starting in area `area` (the walker's own, as its walk keeps
/// it), by the rule of version 102: with no area, or no way to go across the floor (both ends within
/// `SAME` on x and on z), the way is clear with nothing looked at. Each area's piece of the walk runs
/// on one unit past the link it leaves by, and the next area's piece starts there.
pub fn sweep_from(sht: &Sht, area: Option<(usize, usize)>, from: V3, to: V3, radius: f32) -> Sweep {
    let Some(mut at) = area else { return Sweep::Clear };
    if (to[0] - from[0]).abs() <= SAME && (to[2] - from[2]).abs() <= SAME {
        return Sweep::Clear;
    }
    let (a, b) = ([from[0], from[2]], [to[0], to[2]]);
    let past = 1.0 / (b[0] - a[0]).hypot(b[1] - a[1]);
    let mut t0 = 0.0;
    let mut came: Option<usize> = None;
    let mut found = Sweep::Clear;
    for _ in 0..MOST_AREAS {
        let Some(area) = sht.rooms.get(at.0).and_then(|r| r.areas.get(at.1)) else { return Sweep::Blocked };
        let exit = area.links.iter().filter(|&&l| Some(l) != came)
            .filter_map(|&l| {
                let link = sht.links.get(l)?;
                let (t, _) = crossing(a, b, link.line[0], link.line[1])?;
                (t > t0 + 1e-6).then_some((t, l))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let t1 = exit.map_or(1.0, |e| e.0 + past);
        found = found.max(walls(sht, at, lerp(from, to, t0), lerp(from, to, t1), radius, true));
        if found == Sweep::Blocked {
            return found;
        }
        let Some((_, l)) = exit else { return found };
        let link = &sht.links[l];
        let Some(k) = (0..2).find(|&k| link.ends[k] == at) else { return Sweep::Blocked };
        (at, came, t0) = (link.ends[1 - k], Some(l), t1);
    }
    Sweep::Blocked
}

/// Where a wall line is stopped: how far along it across the floor, the unit normal (x, z) of the strip that stops
/// it, and the floor area it was found in
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineHit {
    pub dist: f32,
    pub normal: [f32; 2],
    pub area: (usize, usize),
}

/// The line's test on the floor map's walls, seen from above, as the original has it for a frag: it starts in the
/// floor area `start` and goes on from area to area by the links it crosses. In each it asks the strips of the cells
/// of the area's grid along the line. A strip it crosses stops it when it is a ladder's, or starts no higher than
/// `HEIGHT` over the line's start and stands `STEP` or more over it, the start's height in every area. Doors, men and
/// objects are not asked. The nearest stop, none when the line is clear.
pub fn wall_line(sht: &Sht, start: (usize, usize), from: V3, to: V3) -> Option<LineHit> {
    let (a, b) = ([from[0], from[2]], [to[0], to[2]]);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    if len <= SAME {
        return None;
    }
    let way = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let (mut at, mut here, mut found) = (from, start, None::<LineHit>);
    for _ in 0..MOST_AREAS {
        let (room, area) = (sht.rooms.get(here.0)?, sht.rooms.get(here.0)?.areas.get(here.1)?);
        cells_along(&area.grid, a, b, |i, j| {
            for w in area.grid.walls_in(i, j).iter().filter_map(|&k| room.walls.get(k as usize)) {
                let counts = w.flags & LADDER_FLAG != 0 || (w.bottom - from[1] <= HEIGHT && w.top - from[1] >= STEP);
                let Some((t, _)) = crossing(a, b, w.from, w.to).filter(|_| counts) else { continue };
                let dist = t * len;
                // Of two strips at one place the ladder's is kept
                if found.is_none_or(|h| dist < h.dist - TIE || (dist < h.dist + TIE && w.flags & LADDER_FLAG != 0)) {
                    found = Some(LineHit { dist, normal: w.normal, area: here });
                }
            }
        });
        // On into the area at the other end of the first link crossed, from a unit past that link's line
        let Some((link, next)) = area.links.iter().filter_map(|&l| sht.links.get(l)).find_map(|l| {
            let k = (0..2).find(|&k| l.ends[k] == here)?;
            crate::sht::link_crossed(l, at, to).then_some((l, l.ends[1 - k]))
        }) else { break };
        let off = ((at[0] - link.line[0][0]) * link.normal[0] + (at[2] - link.line[0][1]) * link.normal[1]).abs();
        at = [at[0] + way[0] * (off + PAST), at[1], at[2] + way[1] * (off + PAST)];
        here = next;
    }
    found
}

/// The cells of `grid` along the line from `a` to `b`, each end taken into the grid
fn cells_along(grid: &crate::sht::Grid, a: [f32; 2], b: [f32; 2], mut ask: impl FnMut(usize, usize)) {
    let (Some(first), Some(last)) = (grid.cell(a[0], a[1]), grid.cell(b[0], b[1])) else { return };
    let d = [b[0] - a[0], b[1] - a[1]];
    let mut c = [first.0, first.1];
    loop {
        ask(c[0], c[1]);
        if (c[0], c[1]) == last {
            return;
        }
        // How far along the line it leaves this cell by x and by z
        let leaves = |k: usize| {
            let size = (grid.max[k] - grid.min[k]) / grid.cells[k] as f32;
            let edge = grid.min[k] + size * (c[k] + usize::from(d[k] > 0.0)) as f32;
            if d[k].abs() <= SAME { f32::MAX } else { (edge - a[k]) / d[k] }
        };
        let k = usize::from(leaves(1) <= leaves(0));
        let Some(next) = c[k].checked_add_signed(if d[k] > 0.0 { 1 } else { -1 }).filter(|&n| n < grid.cells[k]) else { return };
        c[k] = next;
    }
}

/// Whether a strip of the area `at` that would stop a walking body (`push`: by its height over the feet, on the side it
/// faces) stands across the short step from `from` to `to`, for feet somewhere from `low` to `high`
pub fn strip_between(sht: &Sht, (r, a): (usize, usize), from: V3, to: V3, low: f32, high: f32) -> bool {
    let (room, p, q) = (&sht.rooms[r], [from[0], from[2]], [to[0], to[2]]);
    let grid = &room.areas[a].grid;
    let (Some(lo), Some(hi)) = (grid.cell(p[0].min(q[0]), p[1].min(q[1])), grid.cell(p[0].max(q[0]), p[1].max(q[1]))) else { return false };
    (lo.0..=hi.0).any(|i| (lo.1..=hi.1).any(|j| grid.walls_in(i, j).iter().filter_map(|&k| room.walls.get(k as usize)).any(|w| {
        let faces = (p[0] - w.from[0]) * w.normal[0] + (p[1] - w.from[1]) * w.normal[1] >= 0.0;
        w.flags & LADDER_FLAG == 0 && faces && w.bottom < high + HEIGHT && w.top > low + STEP && crossing(p, q, w.from, w.to).is_some()
    })))
}

/// Whether a wall strip stands across the line a man walks at his enemy along, from his feet `from` to `to`, with no
/// radius: one that starts no higher than `HEIGHT` over his feet and stands a step or more over them, and a ladder's strip
/// whatever its height. Only his own area's strips are read, and the line no further than the edge of that area's grid
pub fn strip_across(sht: &Sht, from: V3, to: V3) -> bool {
    let Some((room, area)) = sht.area_of(from).and_then(|at| sht.rooms.get(at.0).and_then(|r| Some((r, r.areas.get(at.1)?)))) else { return false };
    let (a, b) = ([from[0], from[2]], [to[0], to[2]]);
    let grid = &area.grid;
    // How far along the line it leaves the grid
    let edge = (0..2).filter(|&k| b[k] != a[k]).map(|k| ((if b[k] > a[k] { grid.max[k] } else { grid.min[k] }) - a[k]) / (b[k] - a[k])).fold(1.0f32, f32::min);
    let counts = |w: &Wall| w.flags & LADDER_FLAG != 0 || (w.bottom - from[1] <= HEIGHT && w.top - from[1] >= STEP);
    grid.walls.iter().flatten().filter_map(|&k| room.walls.get(k as usize)).any(|w| counts(w) && crossing(a, b, w.from, w.to).is_some_and(|(t, _)| t <= edge))
}

/// The walk sweep with `exact` saying which rule a strip is read by: off, the rule before
/// recording version 102 (`wall_before`), which recordings made then replay with
pub fn sweep_by(sht: &Sht, from: V3, to: V3, radius: f32, exact: bool) -> Sweep {
    if exact {
        return sweep_from(sht, sht.area_of(from), from, to, radius);
    }
    let Some(mut at) = sht.area_of(from) else { return Sweep::Blocked };
    let (a, b) = ([from[0], from[2]], [to[0], to[2]]);
    let mut t0 = 0.0;
    let mut came: Option<usize> = None;
    let mut found = Sweep::Clear;
    for _ in 0..MOST_AREAS {
        let Some(area) = sht.rooms.get(at.0).and_then(|r| r.areas.get(at.1)) else { return Sweep::Blocked };
        // Where the line leaves this area: the first link it crosses further on
        let exit = area.links.iter().filter(|&&l| Some(l) != came)
            .filter_map(|&l| {
                let link = sht.links.get(l)?;
                let (t, _) = crossing(a, b, link.line[0], link.line[1])?;
                (t > t0 + 1e-6).then_some((t, l))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0));
        let t1 = exit.map_or(1.0, |e| e.0);
        found = found.max(walls(sht, at, lerp(from, to, t0), lerp(from, to, t1), radius, exact));
        if found == Sweep::Blocked {
            return found;
        }
        let Some((t, l)) = exit else { return found };
        let link = &sht.links[l];
        let Some(k) = (0..2).find(|&k| link.ends[k] == at) else { return Sweep::Blocked };
        (at, came, t0) = (link.ends[1 - k], Some(l), t);
    }
    Sweep::Blocked
}

/// The worst the wall strips listed in area `(room, area)`'s cells near the line from `p` to `q`
/// make of it
fn walls(sht: &Sht, (r, a): (usize, usize), p: V3, q: V3, radius: f32, exact: bool) -> Sweep {
    let room = &sht.rooms[r];
    let grid = &room.areas[a].grid;
    let (Some(lo), Some(hi)) = (grid.cell(p[0].min(q[0]) - radius, p[2].min(q[2]) - radius), grid.cell(p[0].max(q[0]) + radius, p[2].max(q[2]) + radius)) else {
        return Sweep::Clear;
    };
    let mut tested = Vec::new();
    let mut found = Sweep::Clear;
    for i in lo.0..=hi.0 {
        for j in lo.1..=hi.1 {
            for &k in grid.walls_in(i, j) {
                if tested.contains(&k) {
                    continue;
                }
                tested.push(k);
                let Some(w) = room.walls.get(k as usize).filter(|w| w.flags & LADDER_FLAG == 0) else { continue };
                found = found.max(if exact { wall(sht, (r, a), w, p, q, radius) } else { wall_before(sht, w, p, q, radius) });
                if found == Sweep::Blocked {
                    return found;
                }
            }
        }
    }
    found
}

/// What wall strip `w` of area `at` makes of the line from `p` to `q` (`from` and `to` of the
/// whole walk lie on it): its end within the radius of the line blocks it, as the body would
/// catch the corner. The line crossing it is looked at by the floors two units along the walk
/// either side of the crossing, each the highest floor of the swept area there; a side with none
/// is looked for in the area the walk from the other side to it leads into, and if that is the
/// same area or has none either, the way is blocked. Then: on equal floors a strip whose bottom
/// is the sweep's height over them or more is passed under, and one starting lower blocks when
/// it stands a step or more over them; floors less than a step apart block when the strip
/// stands a step or more over either; floors a step to 175 apart are passed with no look at
/// the strip, further apart they block. A strip crossed and not blocking is a ledge.
fn wall(sht: &Sht, at: (usize, usize), w: &Wall, p: V3, q: V3, radius: f32) -> Sweep {
    let (a, b) = ([p[0], p[2]], [q[0], q[2]]);
    let caught = [w.from, w.to].into_iter().any(|e| to_segment(e, a, b) < radius);
    let Some((s, _)) = crossing(a, b, w.from, w.to) else { return if caught { Sweep::Blocked } else { Sweep::Clear } };
    let c = lerp(p, q, s);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let ahead = [c[0] + 2.0 * d[0], c[1], c[2] + 2.0 * d[1]];
    let behind = [c[0] - 2.0 * d[0], c[1], c[2] - 2.0 * d[1]];
    let (ya, yb) = match (highest_floor(sht, at, ahead), highest_floor(sht, at, behind)) {
        (Some(ya), Some(yb)) => (ya, yb),
        (None, None) => return Sweep::Blocked,
        (Some(ya), None) => match beyond(sht, at, ahead, behind) {
            Some(yb) => (ya, yb),
            None => return Sweep::Blocked,
        },
        (None, Some(yb)) => match beyond(sht, at, behind, ahead) {
            Some(ya) => (ya, yb),
            None => return Sweep::Blocked,
        },
    };
    let stands = |y: f32| w.top - y >= STEP;
    let blocked = if ya == yb {
        w.bottom < ya + HEIGHT && stands(ya)
    } else {
        let dy = (ya - yb).abs();
        if dy < STEP { stands(ya) || stands(yb) } else { dy > LEDGE }
    };
    if blocked || caught { Sweep::Blocked } else { Sweep::Ledge }
}

/// The highest floor of area `at` under `p` across the floor, at any height
fn highest_floor(sht: &Sht, at: (usize, usize), p: V3) -> Option<f32> {
    let room = sht.rooms.get(at.0)?;
    room.areas.get(at.1)?.floor_tris.iter().filter_map(|&k| room.floor_tris.get(k as usize))
        .filter(|t| t.holds(p[0], p[2])).filter_map(|t| t.height_at(p[0], p[2])).max_by(f32::total_cmp)
}

/// The floor under `missing`, which area `at` has none at, in the area a walk from `found` to it
/// leads into through `at`'s links; none when it leads nowhere else or that area has none there
fn beyond(sht: &Sht, at: (usize, usize), found: V3, missing: V3) -> Option<f32> {
    let next = sht.step_area(at, found, missing);
    if next == at {
        return None;
    }
    highest_floor(sht, next, missing)
}

/// What wall strip `w` makes of the line from `p` to `q`, by the rule before recording version
/// 102: the floors twice a radius out along the strip's normal, and one area taken for one floor
fn wall_before(sht: &Sht, w: &Wall, p: V3, q: V3, radius: f32) -> Sweep {
    let (a, b) = ([p[0], p[2]], [q[0], q[2]]);
    // Its end within a character's radius of the line: the body would catch it
    if [w.from, w.to].into_iter().any(|e| to_segment(e, a, b) < radius) {
        return Sweep::Blocked;
    }
    let Some((s, _)) = crossing(a, b, w.from, w.to) else { return Sweep::Clear };
    let c = lerp(p, q, s);
    let side = |k: f32| sht.floor_of([c[0] + k * 2.0 * radius * w.normal[0], c[1] + HEIGHT, c[2] + k * 2.0 * radius * w.normal[1]]);
    let (Some((area_a, ya)), Some((area_b, yb))) = (side(1.0), side(-1.0)) else { return Sweep::Blocked };
    let stands = |y: f32| w.top - y > STEP;
    if area_a == area_b {
        return if stands(ya) { Sweep::Blocked } else { Sweep::Ledge };
    }
    let dy = (ya - yb).abs();
    if dy < STEP {
        if stands(ya) || stands(yb) { Sweep::Blocked } else { Sweep::Clear }
    } else if dy <= LEDGE {
        Sweep::Ledge
    } else {
        Sweep::Blocked
    }
}

/// Where the lines from `a` to `b` and from `c` to `d` cross, as a share of each (both from 0 to
/// 1); none when they do not, or run side by side
pub(super) fn crossing(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> Option<(f32, f32)> {
    let (r, s) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
    let den = r[0] * s[1] - r[1] * s[0];
    if den.abs() < 1e-9 {
        return None;
    }
    let (ex, ez) = (c[0] - a[0], c[1] - a[1]);
    let t = (ex * s[1] - ez * s[0]) / den;
    let u = (ex * r[1] - ez * r[0]) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

/// The mover's wall test on the level's wall strips, as the original's walking test makes it for a
/// move from `from` to `to` (feet): the strips the grid of the area under `from` lists in the cells
/// round `to` are taken one after another, and each that stops the end point pushes it out to
/// `radius` and a half unit more on the side the strip faces. A strip stops a point that lies
/// strictly within `radius` of its line, along it (or within half the radius past an end and within
/// the radius of that end), with `from` on the side it faces; and only where it starts below
/// `height` over the point and rises more than a step (61) over it. After a push the same strips
/// are looked at once more: if the pushed point is still stopped by one, it goes back to `from`.
/// None when no strip stops the end point, or `from` is over no area; else where it ends.
/// A stair's steps are no strips (on cl08's stairs only the stairwell's walls are), where the
/// level's faces would stop a walk up a stair at its second step.
pub fn push(sht: &Sht, from: V3, to: V3, radius: f32, height: f32) -> Option<V3> {
    let (end, stopped) = push_out(sht, from, to, radius, height)?;
    Some(if stopped { from } else { end })
}

/// `push` for a body that, with `squeeze_out`, may walk out of a squeeze. Two strips facing each other closer together than
/// a body stop every point between them, so by `push` a man who got in there (the strips of an opening are not listed for
/// the room he came from) can not move again: a plain bug of the original's. With `squeeze_out`, a man who a strip already
/// stops at `from` and whom the pushes leave stopped takes his step from `from` without the part that goes nearer to such a
/// strip; it stands where no strip stops him there but those, none nearer than before. Every other move is `push`'s.
pub fn walk_push(sht: &Sht, from: V3, to: V3, radius: f32, height: f32, squeeze_out: bool) -> Option<V3> {
    let (end, stopped) = push_out(sht, from, to, radius, height)?;
    Some(if !stopped {
        end
    } else if squeeze_out {
        out_of_squeeze(sht, from, to, radius, height).unwrap_or(from)
    } else {
        from
    })
}

/// How much nearer to a strip the rounding of a slanted one may put a step along it
const ALONG: f32 = 0.01;

/// The step of `walk_push` out of a squeeze; none when no strip stops `from`, or the step may not be taken
fn out_of_squeeze(sht: &Sht, from: V3, to: V3, radius: f32, height: f32) -> Option<V3> {
    let walls = listed(sht, from, to, radius)?;
    let held: Vec<(&Wall, f32)> = walls.iter().filter_map(|&w| stops(w, from, from, radius, height).map(|d| (w, d))).collect();
    if held.is_empty() {
        return None;
    }
    let (mut dx, mut dz) = (to[0] - from[0], to[2] - from[2]);
    for (w, _) in &held {
        let n = w.normal;
        let away = dx * n[0] + dz * n[1];
        if away < 0.0 {
            dx -= away * n[0];
            dz -= away * n[1];
        }
    }
    let end = [from[0] + dx, to[1], from[2] + dz];
    walls.iter().all(|&w| stops(w, from, end, radius, height).is_none_or(|d| held.iter().any(|&(h, was)| std::ptr::eq(h, w) && d >= was - ALONG))).then_some(end)
}

/// The strips the grid of the area under `from` lists in the cells round `to`, each once
fn listed<'a>(sht: &'a Sht, from: V3, to: V3, radius: f32) -> Option<Vec<&'a Wall>> {
    let (r, a) = sht.area_of(from)?;
    let room = sht.rooms.get(r)?;
    let grid = &room.areas.get(a)?.grid;
    let reach = radius * 2.0;
    let (lo, hi) = (grid.cell(to[0] - reach, to[2] - reach)?, grid.cell(to[0] + reach, to[2] + reach)?);
    let mut listed: Vec<u16> = Vec::new();
    for i in lo.0..=hi.0 {
        for j in lo.1..=hi.1 {
            listed.extend_from_slice(grid.walls_in(i, j));
        }
    }
    listed.sort_unstable();
    listed.dedup();
    Some(listed.iter().filter_map(|&k| room.walls.get(k as usize)).collect())
}

/// How far in front of strip `w` the point `p` is, when `w` stops it for a move from `from` (see `push`)
pub(crate) fn stops(w: &Wall, from: V3, p: V3, radius: f32, height: f32) -> Option<f32> {
    if !(w.bottom < p[1] + height && w.top > p[1] + STEP) {
        return None;
    }
    let n = w.normal;
    let d = |q: V3| (q[0] - w.from[0]) * n[0] + (q[2] - w.from[1]) * n[1];
    let (dp, df) = (d(p), d(from));
    if !(dp > -radius && dp < radius) || df < 0.0 {
        return None;
    }
    // Along the strip, or within half the radius past an end and the radius of that end
    let len = w.length();
    if len < 1e-4 {
        return None;
    }
    let along = [(w.to[0] - w.from[0]) / len, (w.to[1] - w.from[1]) / len];
    let s = (p[0] - w.from[0]) * along[0] + (p[2] - w.from[1]) * along[1];
    let near = |e: [f32; 2]| (p[0] - e[0]).hypot(p[2] - e[1]) < radius;
    let on = (0.0..=len).contains(&s) || (s < 0.0 && -s <= radius / 2.0 && near(w.from)) || (s > len && s - len <= radius / 2.0 && near(w.to));
    on.then_some(dp)
}

/// `push` as far as the pushes go: where they leave the end point, and whether a strip still stops it there. None when no
/// strip stops it
pub fn push_out(sht: &Sht, from: V3, to: V3, radius: f32, height: f32) -> Option<(V3, bool)> {
    let walls = listed(sht, from, to, radius)?;
    let stops = |w: &Wall, p: V3| stops(w, from, p, radius, height);
    let mut end = to;
    let mut hit = false;
    for w in &walls {
        if let Some(d) = stops(w, end) {
            let by = radius - d + 0.5;
            end[0] += w.normal[0] * by;
            end[2] += w.normal[1] * by;
            hit = true;
        }
    }
    if !hit {
        return None;
    }
    let stopped = end != from && walls.iter().any(|w| stops(w, end).is_some());
    Some((end, stopped))
}

/// How far `e` is from the line from `a` to `b`, across the floor
fn to_segment(e: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    let t = if len2 > 0.0 { (((e[0] - a[0]) * dx + (e[1] - a[1]) * dz) / len2).clamp(0.0, 1.0) } else { 0.0 };
    ((a[0] + t * dx - e[0]).powi(2) + (a[1] + t * dz - e[1]).powi(2)).sqrt()
}

fn lerp(p: V3, q: V3, t: f32) -> V3 {
    [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sht::tests::square;
    use crate::sht::{Area, Grid, Link, Room};

    /// One room of two areas side by side, each 1000 square: the first's floor at 0 over x 0 to
    /// 1000, the second's at `y` over x 1000 to 2000, a link between them along x = 1000; the room's
    /// `walls`, each listed in the single cell of the areas whose numbers it names
    pub(in crate::sim) fn level(y: f32, walls: Vec<(Wall, Vec<usize>)>) -> Sht {
        let mut floor_tris = Vec::new();
        floor_tris.extend(square(0.0, 0.0, 1000.0, 1000.0, 0.0));
        floor_tris.extend(square(1000.0, 0.0, 2000.0, 1000.0, y));
        let area = |k: usize, x0: f32| {
            let listed: Vec<u16> = walls.iter().enumerate().filter(|(_, (_, areas))| areas.contains(&k)).map(|(n, _)| n as u16).collect();
            Area {
                name: format!("shermanlevel1_{k}"),
                floor_tris: vec![2 * k as u16, 2 * k as u16 + 1],
                links: vec![0],
                grid: Grid { min: [x0, 0.0], max: [x0 + 1000.0, 1000.0], cells: [1, 1], cover: vec![vec![]], walls: vec![listed], floors: vec![] },
                ..Area::default()
            }
        };
        let room = Room {
            cells: [1; 3],
            name: "1".into(), floor_tris, walls: walls.iter().map(|(w, _)| w.clone()).collect(),
            areas: vec![area(0, 0.0), area(1, 1000.0)], floors: vec![], bounds: [0.0, -1000.0, 0.0, 2000.0, 1000.0, 1000.0],
        };
        let link = Link { ends: [(0, 0), (0, 1)], nodes: [0, 0], line: [[1000.0, 0.0], [1000.0, 1000.0]], normal: [1.0, 0.0], points: [[990.0, 0.0, 500.0], [1010.0, y, 500.0]], ..Default::default() };
        Sht { rooms: vec![room], links: vec![link] }
    }

    /// A strip along z = 500 from x `x0` to `x1`, `top` high, facing +z
    fn across(x0: f32, x1: f32, top: f32) -> Wall {
        Wall { flags: 0, bottom: 0.0, top, from: [x0, 500.0], to: [x1, 500.0], normal: [0.0, 1.0] }
    }

    /// A strip along x = `x` from `bottom` to `top`, facing -x
    fn upright(x: f32, bottom: f32, top: f32, flags: u16) -> Wall {
        Wall { flags, bottom, top, from: [x, 300.0], to: [x, 700.0], normal: [-1.0, 0.0] }
    }

    const EASTWARD: (V3, V3) = ([200.0, 100.0, 500.0], [800.0, 100.0, 500.0]);

    fn stops(wall: Wall) -> bool {
        wall_line(&level(0.0, vec![(wall, vec![0])]), (0, 0), EASTWARD.0, EASTWARD.1).is_some()
    }

    #[test]
    fn the_wall_line_is_stopped_by_a_wall_from_the_starts_height() {
        assert!(stops(upright(500.0, 0.0, 400.0, 0)), "a full wall");
        assert!(!stops(upright(500.0, 0.0, 160.0, 0)), "top under 61 over the start");
        assert!(stops(upright(500.0, 0.0, 161.0, 0)), "top 61 over the start");
        assert!(!stops(upright(500.0, 281.0, 500.0, 0)), "starts over 180 above the start");
        assert!(stops(upright(500.0, 280.0, 500.0, 0)), "starts 180 above the start");
        assert!(stops(upright(500.0, 0.0, 110.0, LADDER_FLAG)), "a strip with flag bit 0, whatever its height");
        assert!(!stops(upright(900.0, 0.0, 400.0, 0)), "past the end");
    }

    #[test]
    fn the_wall_line_tells_where_it_is_stopped_first() {
        let sht = level(0.0, vec![(upright(700.0, 0.0, 400.0, 0), vec![0]), (upright(500.0, 0.0, 400.0, 0), vec![0])]);
        let hit = wall_line(&sht, (0, 0), EASTWARD.0, EASTWARD.1).expect("stopped");
        assert!((hit.dist - 300.0).abs() < 0.01 && hit.normal == [-1.0, 0.0] && hit.area == (0, 0), "{hit:?}");
    }

    #[test]
    fn the_wall_line_goes_on_by_the_links_with_the_heights_still_from_its_start() {
        let (from, to) = ([200.0, 100.0, 500.0], [1800.0, 100.0, 500.0]);
        let beyond = |top: f32| level(0.0, vec![(upright(1500.0, 0.0, top, 0), vec![1])]);
        let hit = wall_line(&beyond(400.0), (0, 0), from, to).expect("stopped in the second area");
        assert!((hit.dist - 1300.0).abs() < 0.01 && hit.area == (0, 1), "{hit:?}");
        assert_eq!(wall_line(&beyond(400.0), (0, 0), from, [900.0, 100.0, 500.0]), None, "a line that does not reach the link");
        assert_eq!(wall_line(&beyond(160.0), (0, 0), from, to), None);
        // At a slant, so that the step past the link takes more than one go
        let sht = level(0.0, vec![(Wall { from: [1500.0, 0.0], to: [1500.0, 1000.0], ..upright(1500.0, 0.0, 400.0, 0) }, vec![1])]);
        assert!(wall_line(&sht, (0, 0), [990.0, 100.0, 100.0], [1600.0, 100.0, 900.0]).is_some_and(|h| h.area == (0, 1)));
    }

    // Only the strips listed in the cells the line passes through are asked
    #[test]
    fn the_wall_line_asks_the_cells_along_it() {
        let mut sht = level(0.0, vec![(upright(800.0, 0.0, 400.0, 0), vec![])]);
        sht.rooms[0].areas[0].grid = Grid { min: [0.0, 0.0], max: [1000.0, 1000.0], cells: [4, 4], cover: vec![], walls: vec![vec![]; 16], floors: vec![] };
        // Cell 3 along x, 2 along z
        sht.rooms[0].areas[0].grid.walls[3 * 4 + 2] = vec![0];
        assert!(wall_line(&sht, (0, 0), [100.0, 100.0, 600.0], [900.0, 100.0, 600.0]).is_some(), "forward");
        assert!(wall_line(&sht, (0, 0), [900.0, 100.0, 600.0], [100.0, 100.0, 600.0]).is_some(), "back");
        assert!(wall_line(&sht, (0, 0), [-300.0, 100.0, 600.0], [900.0, 100.0, 600.0]).is_some(), "from outside the grid");
        assert_eq!(wall_line(&sht, (0, 0), [100.0, 100.0, 350.0], [900.0, 100.0, 350.0]), None, "by other cells");
    }

    /// The sweep by the rule before recording version 102
    fn before(sht: &Sht, from: V3, to: V3) -> Sweep {
        sweep_by(sht, from, to, RADIUS, false)
    }

    fn before_with_radius(sht: &Sht, from: V3, to: V3, radius: f32) -> Sweep {
        sweep_by(sht, from, to, radius, false)
    }

    const NORTH: (V3, V3) = ([500.0, 0.0, 200.0], [500.0, 0.0, 800.0]);

    /// Two strips facing each other 70 apart, along z, at x = 500 and x = 570, as the sides of a window frame
    fn frame() -> Sht {
        let side = |x: f32, n: f32| Wall { flags: 0, bottom: 0.0, top: 250.0, from: [x, 400.0], to: [x, 600.0], normal: [n, 0.0] };
        one_area(&[[0.0, 0.0, 1000.0, 1000.0, 0.0]], vec![side(500.0, 1.0), side(570.0, -1.0)])
    }

    /// Where a man at `from` gets to by a step of (`dx`, `dz`)
    fn walked(sht: &Sht, from: V3, [dx, dz]: [f32; 2], out: bool) -> V3 {
        let to = [from[0] + dx, from[1], from[2] + dz];
        walk_push(sht, from, to, RADIUS, 175.0, out).unwrap_or(to)
    }

    #[test]
    fn a_man_in_a_squeeze_walks_out_along_it() {
        let sht = frame();
        for x in [535.0, 512.0, 560.0] {
            let at = [x, 0.0, 500.0];
            for step in [[0.0, 10.0], [0.0, -10.0]] {
                assert_eq!(walked(&sht, at, step, false), at, "the rule before holds him");
                assert_eq!(walked(&sht, at, step, true), [x, 0.0, 500.0 + step[1]]);
            }
        }
    }

    #[test]
    fn a_man_in_a_squeeze_never_goes_nearer_a_wall() {
        let sht = frame();
        // In reach of both walls: a step at either is taken out, a step along the gap stays
        let at = [535.0, 0.0, 500.0];
        for dx in [-10.0, 10.0] {
            assert_eq!(walked(&sht, at, [dx, 0.0], true), at);
            assert_eq!(walked(&sht, at, [dx, 10.0], true), [535.0, 0.0, 510.0]);
        }
        // In reach of the one wall only: he may go away from it, as far as the other lets him
        let by = [510.0, 0.0, 500.0];
        assert_eq!(walked(&sht, by, [-10.0, 10.0], true), [510.0, 0.0, 510.0]);
        for step in [[-10.0, 0.0], [30.0, 0.0], [25.0, 10.0]] {
            let at = walked(&sht, by, step, true);
            assert!(at[0] >= by[0] && at[0] <= 560.0, "{step:?}: {at:?}");
        }
    }

    #[test]
    fn a_man_can_not_walk_into_a_squeeze() {
        let sht = frame();
        let mut at = [535.0, 0.0, 300.0];
        for _ in 0..40 {
            let next = walked(&sht, at, [0.0, 10.0], true);
            assert_eq!(next, walked(&sht, at, [0.0, 10.0], false));
            at = next;
        }
    }

    // The line a man walks at his enemy along: any strip across it counts that stands a step over his feet and starts no
    // higher than the sweep's height, and a ladder's strip whatever its height, of his own area
    #[test]
    fn a_strip_across_the_line_to_the_enemy_counts_by_its_height_or_its_flag() {
        let across_it = |w: Wall| strip_across(&level(0.0, vec![(w, vec![0])]), NORTH.0, NORTH.1);
        assert!(!strip_across(&level(0.0, vec![]), NORTH.0, NORTH.1));
        assert!(across_it(across(0.0, 1000.0, 300.0)));
        assert!(across_it(across(0.0, 1000.0, 61.0)) && !across_it(across(0.0, 1000.0, 60.0)));
        assert!(across_it(Wall { bottom: 180.0, ..across(0.0, 1000.0, 300.0) }));
        assert!(!across_it(Wall { bottom: 181.0, ..across(0.0, 1000.0, 300.0) }));
        assert!(across_it(Wall { flags: LADDER_FLAG, ..across(0.0, 1000.0, 10.0) }));
        // No radius: a strip that ends beside the line is passed
        assert!(!across_it(across(505.0, 1000.0, 300.0)));
        let far = Wall { flags: 0, bottom: 0.0, top: 300.0, from: [1500.0, 0.0], to: [1500.0, 1000.0], normal: [1.0, 0.0] };
        // Only the strips of his own area, and no further than its edge
        assert!(!strip_across(&level(0.0, vec![(far.clone(), vec![1])]), [500.0, 0.0, 500.0], [1800.0, 0.0, 500.0]));
        assert!(!strip_across(&level(0.0, vec![(far, vec![0])]), [500.0, 0.0, 500.0], [1800.0, 0.0, 500.0]));
    }

    #[test]
    fn an_open_floor_is_clear_and_a_tall_wall_across_it_blocks() {
        assert_eq!(before(&level(0.0, vec![]), NORTH.0, NORTH.1), Sweep::Clear);
        let sht = level(0.0, vec![(across(0.0, 1000.0, 300.0), vec![0])]);
        assert_eq!(before(&sht, NORTH.0, NORTH.1), Sweep::Blocked);
        // Only the strips listed in the area's cells are tested
        let unlisted = level(0.0, vec![(across(0.0, 1000.0, 300.0), vec![1])]);
        assert_eq!(before(&unlisted, NORTH.0, NORTH.1), Sweep::Clear);
        // A line that stops short of it is clear
        assert!(before(&sht, NORTH.0, [500.0, 0.0, 450.0]).clear());
    }

    #[test]
    fn a_wall_no_more_than_a_step_over_one_floor_is_a_ledge_and_a_ladder_is_passed_over() {
        let low = level(0.0, vec![(across(0.0, 1000.0, 61.0), vec![0])]);
        assert_eq!(before(&low, NORTH.0, NORTH.1), Sweep::Ledge);
        assert!(!Sweep::Ledge.clear());
        let ladder = level(0.0, vec![(Wall { flags: LADDER_FLAG, ..across(0.0, 1000.0, 300.0) }, vec![0])]);
        assert_eq!(before(&ladder, NORTH.0, NORTH.1), Sweep::Clear);
    }

    #[test]
    fn a_wall_end_within_a_radius_of_the_line_blocks_it() {
        // The strip ends 30 short of the line: the body would catch its corner
        let near = level(0.0, vec![(across(0.0, 470.0, 300.0), vec![0])]);
        assert_eq!(before(&near, NORTH.0, NORTH.1), Sweep::Blocked);
        let far = level(0.0, vec![(across(0.0, 460.0, 300.0), vec![0])]);
        assert_eq!(before(&far, NORTH.0, NORTH.1), Sweep::Clear);
    }

    /// From the middle of the first area to the middle of the second, across the link
    const EAST: (V3, V3) = ([500.0, 0.0, 500.0], [1500.0, 0.0, 500.0]);

    /// The edge between the two areas, a strip along x = 1000 facing +x, `top` high
    fn edge(top: f32) -> Wall {
        Wall { flags: 0, bottom: 0.0, top, from: [1000.0, 0.0], to: [1000.0, 1000.0], normal: [1.0, 0.0] }
    }

    #[test]
    fn the_line_goes_on_through_a_link_and_the_next_areas_walls_count() {
        assert_eq!(before(&level(0.0, vec![]), EAST.0, EAST.1), Sweep::Clear);
        // A wall in the second area, listed only in its cells
        let wall = Wall { flags: 0, bottom: 0.0, top: 300.0, from: [1500.0, 0.0], to: [1500.0, 1000.0], normal: [1.0, 0.0] };
        let sht = level(0.0, vec![(Wall { from: [1300.0, 0.0], to: [1300.0, 1000.0], ..wall }, vec![1])]);
        assert_eq!(before(&sht, EAST.0, EAST.1), Sweep::Blocked);
    }

    #[test]
    fn floors_either_side_of_a_strip_a_step_to_175_apart_are_a_ledge_and_further_a_drop() {
        for (y, want) in [(40.0, Sweep::Clear), (100.0, Sweep::Ledge), (175.0, Sweep::Ledge), (300.0, Sweep::Blocked)] {
            let to = [EAST.1[0], y, EAST.1[2]];
            let sht = level(y, vec![(edge(y), vec![0])]);
            assert_eq!(before(&sht, EAST.0, to), want, "{y}");
            // Down as well as up
            assert_eq!(before(&sht, to, EAST.0), want, "{y} down");
        }
        // Floors less than a step apart with a wall over them both blocks
        let sht = level(40.0, vec![(edge(200.0), vec![0])]);
        assert_eq!(before(&sht, EAST.0, [1500.0, 40.0, 500.0]), Sweep::Blocked);
    }

    #[test]
    fn a_start_over_no_floor_is_blocked() {
        assert_eq!(before(&level(0.0, vec![]), [-500.0, 0.0, 500.0], NORTH.1), Sweep::Blocked);
    }

    #[test]
    fn sweep_with_radius_uses_the_given_clearance_and_rejects_ledges() {
        // Wall end 34 units from the line: blocked at RADIUS (36.25), clear at 0.9 * RADIUS (32.625)
        let corner = level(0.0, vec![(across(0.0, 466.0, 300.0), vec![0])]);
        assert_eq!(before(&corner, NORTH.0, NORTH.1), Sweep::Blocked);
        assert!(before_with_radius(&corner, NORTH.0, NORTH.1, 0.9 * RADIUS).clear());
        // Wall end 30 units from the line: blocked even at 0.9 * RADIUS
        let tighter = level(0.0, vec![(across(0.0, 470.0, 300.0), vec![0])]);
        assert_eq!(before_with_radius(&tighter, NORTH.0, NORTH.1, 0.9 * RADIUS), Sweep::Blocked);
        // Ledge on the way is not clear at 0.9 * RADIUS either
        let ledge = level(0.0, vec![(across(0.0, 1000.0, 61.0), vec![0])]);
        assert_eq!(before_with_radius(&ledge, NORTH.0, NORTH.1, 0.9 * RADIUS), Sweep::Ledge);
        assert!(!before_with_radius(&ledge, NORTH.0, NORTH.1, 0.9 * RADIUS).clear());
    }

    /// One room of one area over x 0 to 1000, z 0 to 1000, its floor made of `floors` (x0, z0,
    /// x1, z1, height), and the room's `walls`, all listed in the area's single cell
    pub(crate) fn one_area(floors: &[[f32; 5]], walls: Vec<Wall>) -> Sht {
        area_over([0.0, 0.0, 1000.0, 1000.0], floors, walls)
    }

    /// As `one_area`, the area over x `x0` to `x1`, z `z0` to `z1`
    pub(crate) fn area_over([x0, z0, x1, z1]: [f32; 4], floors: &[[f32; 5]], walls: Vec<Wall>) -> Sht {
        let floor_tris: Vec<_> = floors.iter().flat_map(|f| square(f[0], f[1], f[2], f[3], f[4])).collect();
        let area = Area {
            name: "shermanlevel1_0".into(),
            floor_tris: (0..floor_tris.len() as u16).collect(),
            grid: Grid { min: [x0, z0], max: [x1, z1], cells: [1, 1], cover: vec![vec![]], walls: vec![(0..walls.len() as u16).collect()], floors: vec![] },
            ..Area::default()
        };
        let room = Room { cells: [1; 3], name: "1".into(), floor_tris, walls, areas: vec![area], floors: vec![], bounds: [x0, -1000.0, z0, x1, 1000.0, z1] };
        Sht { rooms: vec![room], links: vec![] }
    }

    /// The area's floor at `low` south of z = 500 and at `high` north of it, with a strip along
    /// z = 500 from `bottom` to `top`
    pub(crate) fn stepped(low: f32, high: f32, bottom: f32, top: f32) -> Sht {
        one_area(&[[0.0, 0.0, 1000.0, 500.0, low], [0.0, 500.0, 1000.0, 1000.0, high]], vec![Wall { bottom, ..across(0.0, 1000.0, top) }])
    }

    #[test]
    fn floors_of_one_area_a_step_to_175_apart_are_a_ledge_with_no_test_of_the_strip_up_or_down() {
        // The start of a team on a platform 96 over the floor beside it, both faces of one area
        for (high, want) in [(96.0, Sweep::Ledge), (61.0, Sweep::Ledge), (175.0, Sweep::Ledge), (176.0, Sweep::Blocked), (300.0, Sweep::Blocked)] {
            let sht = stepped(0.0, high, 0.0, high);
            let (a, b) = ([500.0, 0.0, 200.0], [500.0, high, 800.0]);
            assert_eq!(sweep(&sht, a, b), want, "{high} up");
            assert_eq!(sweep(&sht, b, a), want, "{high} down");
        }
        // However tall the strip between them
        let tall = stepped(0.0, 96.0, 0.0, 400.0);
        assert_eq!(sweep(&tall, [500.0, 0.0, 200.0], [500.0, 96.0, 800.0]), Sweep::Ledge);
        // The rule before took the one area for one floor and the strip for a wall
        assert_eq!(before(&tall, [500.0, 0.0, 200.0], [500.0, 96.0, 800.0]), Sweep::Blocked);
    }

    #[test]
    fn floors_less_than_a_step_apart_make_a_ledge_of_a_low_strip_and_a_wall_of_a_tall_one() {
        let (a, b) = ([500.0, 0.0, 200.0], [500.0, 40.0, 800.0]);
        assert_eq!(sweep(&stepped(0.0, 40.0, 0.0, 40.0), a, b), Sweep::Ledge);
        // The strip stands more than a step over the lower floor
        assert_eq!(sweep(&stepped(0.0, 40.0, 0.0, 62.0), a, b), Sweep::Blocked);
        assert_eq!(sweep(&stepped(0.0, 40.0, 0.0, 61.0), a, b), Sweep::Blocked);
        assert_eq!(sweep(&stepped(0.0, 40.0, 0.0, 60.9), a, b), Sweep::Ledge);
        // The rule before found such a step clear
        assert_eq!(before(&level(40.0, vec![(edge(40.0), vec![0])]), EAST.0, [1500.0, 40.0, 500.0]), Sweep::Clear);
    }

    #[test]
    fn on_equal_floors_a_strip_a_step_high_is_a_ledge_and_one_wholly_overhead_is_too() {
        let (a, b) = NORTH;
        assert_eq!(sweep(&stepped(0.0, 0.0, 0.0, 61.0), a, b), Sweep::Blocked);
        assert_eq!(sweep(&stepped(0.0, 0.0, 0.0, 60.9), a, b), Sweep::Ledge);
        assert_eq!(sweep(&stepped(0.0, 0.0, 0.0, 62.0), a, b), Sweep::Blocked);
        // A strip whose bottom is the sweep's height over the floor or more is passed under
        assert_eq!(sweep(&stepped(0.0, 0.0, 180.0, 400.0), a, b), Sweep::Ledge);
        assert_eq!(sweep(&stepped(0.0, 0.0, 179.0, 400.0), a, b), Sweep::Blocked);
        // The rule before had no such case
        assert_eq!(before(&stepped(0.0, 0.0, 180.0, 400.0), a, b), Sweep::Blocked);
    }

    #[test]
    fn the_floors_are_looked_for_two_units_along_the_walk_either_side_of_the_strip() {
        // A lip 10 deep and 100 high just past the strip, the floor at 0 beyond it: two units on,
        // the lip; two radii on, the floor
        let sht = one_area(&[[0.0, 0.0, 1000.0, 500.0, 0.0], [0.0, 500.0, 1000.0, 510.0, 100.0], [0.0, 510.0, 1000.0, 1000.0, 0.0]], vec![across(0.0, 1000.0, 100.0)]);
        assert_eq!(sweep(&sht, NORTH.0, [500.0, 100.0, 505.0]), Sweep::Ledge);
        assert_eq!(before(&sht, NORTH.0, [500.0, 100.0, 505.0]), Sweep::Blocked);
        // Along the walk, not along the strip's normal: a slanting walk across the same strip
        let slant = one_area(&[[0.0, 0.0, 1000.0, 500.0, 0.0], [0.0, 500.0, 1000.0, 501.5, 100.0], [0.0, 501.5, 1000.0, 1000.0, 0.0]], vec![across(0.0, 1000.0, 100.0)]);
        // Two units along a walk at 60 degrees off the normal go one unit across the strip, onto a
        // lip 1.5 deep; two units along the normal would be past it, on an equal floor under a
        // strip 100 high
        let (a, b) = ([300.0, 0.0, 500.0 - 300.0 * 0.577_350_3], [700.0, 0.0, 500.0 + 100.0 * 0.577_350_3]);
        assert_eq!(sweep(&slant, a, b), Sweep::Ledge, "slant");
    }

    #[test]
    fn the_floor_either_side_is_the_highest_of_the_swept_area_there() {
        // A balcony of the same area 300 over the floor beyond a low strip: the floor beyond is
        // the balcony, too high
        let sht = one_area(&[[0.0, 0.0, 1000.0, 1000.0, 0.0], [0.0, 500.0, 1000.0, 1000.0, 300.0]], vec![across(0.0, 1000.0, 30.0)]);
        assert_eq!(sweep(&sht, NORTH.0, [500.0, 0.0, 700.0]), Sweep::Blocked);
    }

    #[test]
    fn a_side_with_no_floor_of_the_area_is_looked_for_in_the_area_a_link_leads_to_and_else_blocks() {
        // The strip on the areas' edge: the floor beyond is the next area's, through the link
        for (y, want) in [(0.0, Sweep::Ledge), (40.0, Sweep::Ledge), (100.0, Sweep::Ledge), (175.0, Sweep::Ledge), (300.0, Sweep::Blocked)] {
            let sht = level(y, vec![(edge(y), vec![0, 1])]);
            let to = [EAST.1[0], y, EAST.1[2]];
            assert_eq!(sweep(&sht, EAST.0, to), want, "{y}");
            assert_eq!(sweep(&sht, to, EAST.0), want, "{y} back");
        }
        // No floor beyond and no link: blocked
        let edge_of = one_area(&[[0.0, 0.0, 1000.0, 500.0, 0.0]], vec![across(0.0, 1000.0, 10.0)]);
        assert_eq!(sweep(&edge_of, NORTH.0, [500.0, 0.0, 450.0]), Sweep::Clear);
        assert_eq!(sweep(&edge_of, NORTH.0, NORTH.1), Sweep::Blocked);
        // No floor on either side: blocked
        let gap = one_area(&[[0.0, 0.0, 1000.0, 400.0, 0.0], [0.0, 600.0, 1000.0, 1000.0, 0.0]], vec![across(0.0, 1000.0, 10.0)]);
        assert_eq!(sweep(&gap, NORTH.0, NORTH.1), Sweep::Blocked);
    }

    #[test]
    fn a_walk_from_no_area_or_going_nowhere_is_clear() {
        let sht = level(0.0, vec![(across(0.0, 1000.0, 300.0), vec![0])]);
        // From where no area's floor is, as the walker's own area is none
        assert_eq!(sweep(&sht, [-500.0, 0.0, 500.0], NORTH.1), Sweep::Clear);
        assert_eq!(sweep_from(&sht, None, NORTH.0, NORTH.1, RADIUS), Sweep::Clear);
        // From the start's area, the wall blocks
        assert_eq!(sweep_from(&sht, Some((0, 0)), NORTH.0, NORTH.1, RADIUS), Sweep::Blocked);
        // Going nowhere across the floor
        assert_eq!(sweep(&sht, [500.0, 0.0, 500.0], [500.0, 50.0, 500.00005]), Sweep::Clear);
        // The rule before blocked a start over no floor
        assert_eq!(before(&sht, [-500.0, 0.0, 500.0], NORTH.1), Sweep::Blocked);
    }

    #[test]
    fn each_areas_piece_of_the_walk_runs_one_unit_past_the_link_it_leaves_by() {
        // A wall just past the link, listed only in the first area's cells: its piece reaches it
        let wall = Wall { flags: 0, bottom: 0.0, top: 300.0, from: [1000.5, 0.0], to: [1000.5, 1000.0], normal: [1.0, 0.0] };
        let sht = level(0.0, vec![(wall, vec![0])]);
        assert_eq!(sweep(&sht, EAST.0, EAST.1), Sweep::Blocked);
        // The rule before ended the piece at the link
        assert_eq!(before(&sht, EAST.0, EAST.1), Sweep::Clear);
    }

    #[test]
    fn a_wall_end_within_the_radius_blocks_and_a_narrower_sweep_passes_it() {
        // The strip ends 30 short of the line: the body would catch its corner
        let near = level(0.0, vec![(across(0.0, 470.0, 300.0), vec![0])]);
        assert_eq!(sweep(&near, NORTH.0, NORTH.1), Sweep::Blocked);
        let far = level(0.0, vec![(across(0.0, 460.0, 300.0), vec![0])]);
        assert_eq!(sweep(&far, NORTH.0, NORTH.1), Sweep::Clear);
        // 34 from the line: blocked at the radius, clear at 0.9 of it
        let corner = level(0.0, vec![(across(0.0, 466.0, 300.0), vec![0])]);
        assert_eq!(sweep(&corner, NORTH.0, NORTH.1), Sweep::Blocked);
        assert_eq!(sweep_with_radius(&corner, NORTH.0, NORTH.1, 0.9 * RADIUS), Sweep::Clear);
        assert_eq!(sweep_with_radius(&near, NORTH.0, NORTH.1, 0.9 * RADIUS), Sweep::Blocked);
        // A low strip crossed at 0.9 of the radius is a ledge, a ladder is passed over, and a strip
        // not listed in the area's cells is not seen
        let low = level(0.0, vec![(across(0.0, 1000.0, 30.0), vec![0])]);
        assert_eq!(sweep_with_radius(&low, NORTH.0, NORTH.1, 0.9 * RADIUS), Sweep::Ledge);
        let ladder = level(0.0, vec![(Wall { flags: LADDER_FLAG, ..across(0.0, 1000.0, 300.0) }, vec![0])]);
        assert_eq!(sweep(&ladder, NORTH.0, NORTH.1), Sweep::Clear);
        let unlisted = level(0.0, vec![(across(0.0, 1000.0, 300.0), vec![1])]);
        assert_eq!(sweep(&unlisted, NORTH.0, NORTH.1), Sweep::Clear);
    }

}
