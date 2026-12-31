//! Starts, an addition of this engine, for the terrorists of the modes whose number the player sets (Terrorist Hunt and
//! Lone Wolf), in place of the game's draw (`rules::hunt_starts`): fire teams of one to four, spread
//! over the whole level and kept away from every insertion zone.

use crate::collision::CollisionWorld;
use crate::sht::Sht;
use crate::sim::rules::{draw, hunt_points_of};

type V3 = [f32; 3];

/// One terrorist's start: where he stands, which way he faces (256ths of a turn), and his fire team
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spawn {
    pub at: V3,
    pub heading: f32,
    pub team: usize,
    /// Whether he starts in plain sight of an insertion zone or of a place the team starts at
    pub in_sight: bool,
    /// The widest of `ZONE_CLEAR` he keeps from every insertion zone, 0 when none
    pub clear: f32,
}

/// What a level's starts have to respect
pub struct Place<'a> {
    /// The insertion zones, each its lower and higher corner: all of them, used or not
    pub zones: &'a [(V3, V3)],
    /// Whether a point is in plain sight of an insertion zone
    pub seen: &'a dyn Fn(V3) -> bool,
    /// Whether a point is in plain sight of a place the team starts at (`away_from`). Given, the hidden points are
    /// taken first; none, the starts are drawn as before recording version 182
    pub team_seen: Option<&'a dyn Fn(V3) -> bool>,
    /// The player has no team (Lone Wolf): singles and pairs only
    pub alone: bool,
    /// Where the player's team starts, and how far starts keep from it (the setting `hunt_safe_distance`; 0 is off)
    pub away_from: &'a [V3],
    pub clear: f32,
}

/// How far starts keep from an insertion zone, walls or not (map units): the first that leaves the level points enough
pub const ZONE_CLEAR: [f32; 3] = [3000.0, 2000.0, 1000.0];
/// How near two terrorists may start: the first gap that fits, and never nearer than the last
pub const GAPS: [f32; 3] = [150.0, 110.0, 80.0];
/// Men are bunched where more than `CROWD_MEN` of them, the man himself counted, stand within `CROWD_REACH`
pub const CROWD_REACH: f32 = 300.0;
pub const CROWD_MEN: usize = 4;
/// How far from its first man a fire team's others stand at most
pub const TEAM_REACH: f32 = 600.0;

/// The size of the square of floor a room's size is counted in (map units)
const CELL: f32 = 200.0;
/// How many such squares one terrorist takes before a room counts as full
const CELLS_A_MAN: usize = 3;
/// How many places are drawn for a fire team, of which it takes the one furthest from the others
const CANDIDATES: usize = 24;
/// How many times the starts are drawn over while some are left out or bunched
const LAYOUTS: usize = 8;
/// How much more a step up or down counts than one along the floor, so that the floors of a building fill alike
const STOREY: f32 = 3.0;

/// How far apart two points are for the spread, a storey counted as far
fn apart(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + ((a[1] - b[1]) * STOREY).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn straight(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// How far `p` is from the box of `zone`, 0 inside it
fn from_zone(p: V3, zone: &(V3, V3)) -> f32 {
    straight(p, [0, 1, 2].map(|k| p[k].clamp(zone.0[k], zone.1[k])))
}

/// The sizes of the fire teams `count` terrorists make: mostly singles and pairs, some of three and four
fn team_sizes(count: usize, alone: bool, rng: &mut u64) -> Vec<usize> {
    let (mut left, mut sizes) = (count, Vec::new());
    while left > 0 {
        let size = match draw(rng, 1, 100) {
            1..=35 => 1,
            _ if alone => 1 + (draw(rng, 1, 100) <= 45) as usize,
            36..=70 => 2,
            71..=90 => 3,
            _ => 4,
        }.min(left);
        sizes.push(size);
        left -= size;
    }
    sizes
}

/// Whether a point, a man's feet, is in plain sight of one of `zones`: from a standing man's eyes at the zone's middle
/// and corners to his head and chest there, past nothing of `world` that stops a line
pub fn seen_from<'a>(world: &'a CollisionWorld, zones: &[(V3, V3)]) -> impl Fn(V3) -> bool + 'a {
    let head = world.params().eye_height;
    let eyes: Vec<V3> = zones.iter().flat_map(|&(min, max)| {
        let middle = [(min[0] + max[0]) / 2.0, (min[2] + max[2]) / 2.0];
        [middle, [min[0], min[2]], [min[0], max[2]], [max[0], min[2]], [max[0], max[2]]]
            .map(|[x, z]| [x, world.ground_at(x, z, max[1]).unwrap_or(min[1]) + head, z])
    }).collect();
    seen_by(world, eyes)
}

/// `seen_from` for a standing man at each of `places`, their feet
pub fn seen_from_places<'a>(world: &'a CollisionWorld, places: &[V3]) -> impl Fn(V3) -> bool + 'a {
    let head = world.params().eye_height;
    seen_by(world, places.iter().map(|&[x, y, z]| [x, y + head, z]).collect())
}

/// Whether any of `eyes` has a clear line to the head or the chest of a man whose feet are at the point
fn seen_by<'a>(world: &'a CollisionWorld, eyes: Vec<V3>) -> impl Fn(V3) -> bool + 'a {
    let (head, chest) = (world.params().eye_height, world.params().crouch_eye_height);
    move |p| eyes.iter().any(|&eye| [head, chest].iter().any(|&up| {
        let to = [p[0] - eye[0], p[1] + up - eye[1], p[2] - eye[2]];
        let far = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        far <= 0.0 || world.line_hit(eye, to.map(|c| c / far), far).is_none()
    }))
}

/// Before version 182: the level's points a start may take, clear of the zones by the widest of `ZONE_CLEAR` that leaves
/// enough of them, and out of the zones' sight when enough are left
fn free_points(sht: &Sht, count: usize, place: &Place) -> Vec<(usize, V3)> {
    let mut all = hunt_points_of(sht);
    all.retain(|(_, p)| place.away_from.iter().all(|&q| straight(*p, q) >= place.clear));
    let enough = |points: &[(usize, V3)]| points.len() >= count * 4;
    let mut kept = Vec::new();
    for clear in ZONE_CLEAR {
        kept = all.iter().copied().filter(|(_, p)| place.zones.iter().all(|z| from_zone(*p, z) >= clear)).collect::<Vec<_>>();
        if enough(&kept) {
            break;
        }
    }
    let hidden: Vec<(usize, V3)> = kept.iter().copied().filter(|(_, p)| !(place.seen)(*p)).collect();
    if enough(&hidden) { hidden } else { kept }
}

/// The rooms' points and how many men each has and may have
#[derive(Clone)]
struct Rooms {
    points: Vec<Vec<V3>>,
    /// The square root of the room's floor: a large room draws more than a small one, but not all
    weight: Vec<f32>,
    most: Vec<usize>,
    men: Vec<usize>,
}

impl Rooms {
    fn new(rooms: usize, points: &[(usize, V3)]) -> Rooms {
        let mut of = vec![Vec::new(); rooms];
        points.iter().for_each(|&(r, p)| of[r].push(p));
        let cells: Vec<usize> = of.iter().map(|ps: &Vec<V3>| ps.iter().map(|p| p.map(|c| (c / CELL).floor() as i32)).collect::<std::collections::HashSet<_>>().len()).collect();
        Rooms { weight: cells.iter().map(|&c| (c as f32).sqrt()).collect(), most: cells.iter().map(|&c| if c == 0 { 0 } else { (c / CELLS_A_MAN).max(1) }).collect(), men: vec![0; rooms], points: of }
    }

    /// A room with space for `size` more, drawn by its floor; with `full` one that is full does too
    fn pick(&self, size: usize, full: bool, rng: &mut u64) -> Option<usize> {
        let open = |r: &usize| !self.points[*r].is_empty() && (full || self.men[*r] + size <= self.most[*r]);
        let total: f32 = (0..self.points.len()).filter(open).map(|r| self.weight[r]).sum();
        let mut at = draw(rng, 0, 999_999) as f32 / 1_000_000.0 * total;
        let mut last = None;
        for r in (0..self.points.len()).filter(open) {
            last = Some(r);
            at -= self.weight[r];
            if at < 0.0 {
                break;
            }
        }
        last
    }
}

/// `count` starts on the level's walking graph, every draw from `rng`; fewer when the level has no more points
pub fn spawns(sht: &Sht, count: usize, rng: &mut u64, place: &Place) -> Vec<Spawn> {
    match place.team_seen {
        Some(team_seen) => {
            let points = Points::new(sht, place, team_seen);
            // The fewest in plain sight first, then the fewest nearer a zone than the widest distance
            best_of(count, rng, |rng| marked(points.layout(count, rng, place.alone), place),
                |got| (got.iter().filter(|s| s.in_sight).count(), got.iter().filter(|s| s.clear < ZONE_CLEAR[0]).count()))
        }
        None => {
            let points = free_points(sht, count, place);
            let got = best_of(count, rng, |rng| {
                let mut out = Vec::new();
                fill(&mut out, &Rooms::new(sht.rooms.len(), &points), count, rng, place.alone, true);
                out
            }, |_| (0, 0));
            marked(got, place)
        }
    }
}

/// The best of up to `LAYOUTS` of `draw_one`'s starts, the first with nothing wrong taken at once: the most men
/// started, then the fewest of each of `faults`, then the fewest bunched
fn best_of(count: usize, rng: &mut u64, mut draw_one: impl FnMut(&mut u64) -> Vec<Spawn>, faults: impl Fn(&[Spawn]) -> (usize, usize)) -> Vec<Spawn> {
    let mut best: Option<((usize, (usize, usize), usize), Vec<Spawn>)> = None;
    for _ in 0..LAYOUTS {
        let got = draw_one(rng);
        let bad = (count - got.len(), faults(&got), bunched(&got));
        let done = bad == (0, (0, 0), 0);
        if best.as_ref().is_none_or(|b| bad < b.0) {
            best = Some((bad, got));
        }
        if done {
            break;
        }
    }
    best.map_or_else(Vec::new, |b| b.1)
}

/// Each start told whether it is in plain sight and how far from the zones it keeps
fn marked(mut starts: Vec<Spawn>, place: &Place) -> Vec<Spawn> {
    for s in &mut starts {
        s.in_sight = (place.seen)(s.at) || place.team_seen.is_some_and(|seen| seen(s.at));
        s.clear = ZONE_CLEAR.into_iter().find(|&clear| place.zones.iter().all(|z| from_zone(s.at, z) >= clear)).unwrap_or(0.0);
    }
    starts
}

/// The level's points for the hidden-first starts, none of them nearer a zone than the least of `ZONE_CLEAR`
struct Points {
    rooms: usize,
    /// Those nobody sees, at least each of `ZONE_CLEAR` from every zone, the widest first
    hidden: [Vec<(usize, V3)>; 3],
    /// Those in plain sight: first those no place of the team sees, each half the farthest from the zones and the
    /// team first
    shown: Vec<(usize, V3)>,
}

impl Points {
    fn new(sht: &Sht, place: &Place, team_seen: &dyn Fn(V3) -> bool) -> Points {
        let nearest_zone = |p: V3| place.zones.iter().map(|z| from_zone(p, z)).fold(f32::MAX, f32::min);
        let mut all = hunt_points_of(sht);
        all.retain(|(_, p)| place.away_from.iter().all(|&q| straight(*p, q) >= place.clear) && nearest_zone(*p) >= ZONE_CLEAR[2]);
        let mut hidden = Vec::new();
        let mut shown: Vec<(bool, f32, usize, V3)> = Vec::new();
        for (room, p) in all {
            let by_team = team_seen(p);
            if by_team || (place.seen)(p) {
                let far = place.away_from.iter().map(|&q| straight(p, q)).fold(nearest_zone(p), f32::min);
                shown.push((by_team, far, room, p));
            } else {
                hidden.push((room, p));
            }
        }
        shown.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        Points {
            rooms: sht.rooms.len(),
            hidden: ZONE_CLEAR.map(|clear| hidden.iter().copied().filter(|&(_, p)| nearest_zone(p) >= clear).collect()),
            shown: shown.into_iter().map(|(_, _, room, p)| (room, p)).collect(),
        }
    }

    /// One draw: the hidden points first, a distance given up only for the men left over; those still left at the far
    /// end of the seen points; bunched only when no other place is left
    fn layout(&self, count: usize, rng: &mut u64, alone: bool) -> Vec<Spawn> {
        let mut out = Vec::new();
        let shown = Rooms::new(self.rooms, &self.shown);
        for crowding in [false, true] {
            for points in &self.hidden {
                let left = count - out.len();
                fill(&mut out, &Rooms::new(self.rooms, points), left, rng, alone, crowding);
            }
            // As many of the far end as the men left take with their gaps, then twice as many, and so on
            let mut want = count - out.len();
            while want > 0 && out.len() < count {
                let end = self.holding(&out, want);
                let mut rooms = shown.clone();
                rooms.points.iter_mut().for_each(Vec::clear);
                self.shown[..end].iter().for_each(|&(r, p)| rooms.points[r].push(p));
                let left = count - out.len();
                fill(&mut out, &rooms, left, rng, alone, crowding);
                if end == self.shown.len() {
                    break;
                }
                want *= 2;
            }
        }
        out
    }

    /// How many of the seen points, from the far end, hold `men` more beside those of `out`
    fn holding(&self, out: &[Spawn], men: usize) -> usize {
        let mut taken: Vec<V3> = out.iter().map(|s| s.at).collect();
        let already = taken.len();
        for (i, &(_, p)) in self.shown.iter().enumerate() {
            if taken.iter().all(|&m| straight(p, m) >= GAPS[0]) && !crowds(p, &taken) {
                taken.push(p);
                if taken.len() - already == men {
                    return i + 1;
                }
            }
        }
        self.shown.len()
    }
}

/// How many of `starts` have more than `CROWD_MEN` of them, themselves counted, within `CROWD_REACH`
fn bunched(starts: &[Spawn]) -> usize {
    starts.iter().filter(|a| starts.iter().filter(|b| straight(a.at, b.at) < CROWD_REACH).count() > CROWD_MEN).count()
}

/// Up to `count` more starts on `points`' rooms, in fire teams beside those of `out`; `crowding` whether men may be
/// bunched
fn fill(out: &mut Vec<Spawn>, points: &Rooms, count: usize, rng: &mut u64, alone: bool, crowding: bool) {
    if count == 0 {
        return;
    }
    let mut rooms = points.clone();
    out.iter().for_each(|s| {
        if let Some(r) = rooms.points.iter().position(|ps| ps.contains(&s.at)) {
            rooms.men[r] += 1;
        }
    });
    // The largest first, while the rooms that hold them are empty
    let mut sizes = team_sizes(count, alone, rng);
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let mut next_size = 0;
    let mut team = out.last().map_or(0, |s| s.team + 1);
    while next_size < sizes.len() {
        let size = sizes[next_size];
        let taken: Vec<V3> = out.iter().map(|s| s.at).collect();
        let Some((room, first)) = first_man(&rooms, &taken, size, rng, crowding) else {
            // No room for so many together: they go one by one, and one alone has no place at all
            if size == 1 {
                break;
            }
            sizes[next_size] = 1;
            sizes.extend(std::iter::repeat_n(1, size - 1));
            continue;
        };
        let facing = draw(rng, 0, 255);
        let mut men = vec![first];
        while men.len() < size {
            let Some(next) = next_man(&rooms.points[room], &taken, &men, rng, crowding) else { break };
            men.push(next);
        }
        // Those the room had no place for start alone elsewhere
        sizes.extend(std::iter::repeat_n(1, size - men.len()));
        rooms.men[room] += men.len();
        // Each looks another way, the circle shared between them
        let turn = 256 / men.len() as u32;
        out.extend(men.iter().enumerate().map(|(k, &at)| Spawn { at, heading: ((facing + k as u32 * turn) % 256) as f32, team, in_sight: false, clear: 0.0 }));
        team += 1;
        next_size += 1;
    }
}

/// Whether a man at `p` would leave anybody of `men`, or himself, bunched
fn crowds(p: V3, men: &[V3]) -> bool {
    let near: Vec<V3> = men.iter().copied().filter(|&m| straight(p, m) < CROWD_REACH).collect();
    near.len() >= CROWD_MEN || near.iter().any(|&a| men.iter().filter(|&&b| straight(a, b) < CROWD_REACH).count() >= CROWD_MEN)
}

/// The tries for a place, each worse than the one before: the gap, whether a full room does, and whether men may be
/// bunched by it
const TRIES: [(f32, bool, bool); 7] = [
    (GAPS[0], false, false),
    (GAPS[1], false, false),
    (GAPS[1], true, false),
    (GAPS[2], true, false),
    (GAPS[1], false, true),
    (GAPS[1], true, true),
    (GAPS[2], true, true),
];

/// Where a fire team of `size` starts: of the places drawn, the one furthest from everybody
fn first_man(rooms: &Rooms, out: &[V3], size: usize, rng: &mut u64, crowding: bool) -> Option<(usize, V3)> {
    let nearest = |p: V3| out.iter().map(|&s| apart(p, s)).fold(f32::MAX, f32::min);
    let fits = |p: V3, gap: f32, crowded: bool| out.iter().all(|&s| straight(p, s) >= gap) && (crowded || !crowds(p, out));
    for (gap, full, crowded) in TRIES {
        // A team of several takes no full room: it breaks up first
        if full && size > 1 || crowded && !crowding {
            continue;
        }
        let mut best: Option<(f32, usize, V3)> = None;
        for _ in 0..CANDIDATES {
            let Some(r) = rooms.pick(size, full, rng) else { break };
            let p = rooms.points[r][draw(rng, 0, rooms.points[r].len() as u32 - 1) as usize];
            let d = nearest(p);
            if best.is_none_or(|b| d > b.0) && fits(p, gap, crowded) {
                best = Some((d, r, p));
            }
        }
        if let Some((_, r, p)) = best {
            return Some((r, p));
        }
    }
    if size > 1 {
        return None;
    }
    // The draws found nothing: any point still free, one that bunches nobody before one that does
    [false, true].into_iter().filter(|&crowded| crowding || !crowded).find_map(|crowded| {
        let free: Vec<(usize, V3)> = rooms.points.iter().enumerate().flat_map(|(r, ps)| ps.iter().map(move |&p| (r, p))).filter(|&(_, p)| fits(p, GAPS[2], crowded)).collect();
        (!free.is_empty()).then(|| free[draw(rng, 0, free.len() as u32 - 1) as usize])
    })
}

/// Where the next of a team stands: a free point of its room within `TEAM_REACH` of the first man
fn next_man(points: &[V3], out: &[V3], men: &[V3], rng: &mut u64, crowding: bool) -> Option<V3> {
    let all: Vec<V3> = out.iter().chain(men).copied().collect();
    [false, true].into_iter().filter(|&crowded| crowding || !crowded).find_map(|crowded| GAPS.iter().find_map(|&gap| {
        let free: Vec<V3> = points.iter().copied().filter(|&p| straight(p, men[0]) <= TEAM_REACH && all.iter().all(|&m| straight(p, m) >= gap) && (crowded || !crowds(p, &all))).collect();
        (!free.is_empty()).then(|| free[draw(rng, 0, free.len() as u32 - 1) as usize])
    }))
}

#[cfg(test)]
mod tests;
