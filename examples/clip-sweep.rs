use rogue_reborn::collision::{CollisionWorld, Params, Player};
use rogue_reborn::combat::NpcState;
use rogue_reborn::sim::characters::{self, Characters, Npc, CORPSE_POKE, LONG_DEAD, LOW_FALLS, STANDING_FALLS};
use std::collections::BTreeMap;
use std::path::Path;

type V3 = [f32; 3];

const MODEL: &str = "data/character/team_hrt/blue_M_a.CRP";

/// How far bodies reach into walls, measured over levels:
///
/// - `clip-sweep travel`: for each fall, where its root ends and how far its farthest point
///   reaches from where the character stood, in map units (forward is where it faced)
/// - `clip-sweep dead MAP...`: at spots near walls where a body fits standing, every standing fall
///   facing 8 ways: how many end with the drawn body more than `CORPSE_POKE` into a wall, as the
///   fall is given and after `lay_down`
/// - `clip-sweep alive MAP...`: the level's mission played for a while with nobody in it: every
///   living character's drawn body (and the gun in front of it) each half second, and how often
///   it reaches into a wall
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let chars = Characters::load(Path::new(MODEL), "up_none_cyc").ok_or_else(|| anyhow::anyhow!("no {MODEL}"))?;
    match args.get(1).map(String::as_str) {
        Some("travel") => travel(&chars),
        Some("dead") => {
            for map in &args[2..] {
                dead(&chars, map)?;
            }
        }
        Some("alive") => {
            for map in &args[2..] {
                alive(map)?;
            }
        }
        Some("probe") => {
            let level = rogue_reborn::map::read(Path::new(&args[2]))?;
            let world = CollisionWorld::from_map(&level, Params::default());
            let num = |i: usize| args[i].parse::<f32>().unwrap();
            let feet = [num(3), num(4), num(5)];
            println!("capsule clearance {:.1}", world.wall_clearance(&Player::new(feet)));
            for (k, d) in world.doors().enumerate() {
                let c = d.center(0.0);
                if (c[0] - feet[0]).hypot(c[2] - feet[2]) < 200.0 {
                    println!("  door {k} {} portal {:?} shut centre ({:.0}, {:.0}, {:.0})", d.name, d.portal, c[0], c[1], c[2]);
                }
            }
            for room in world.floor_rooms(feet) {
                println!("  in room {room}: {:.1} (nav's, without doors or glass {:.1})", world.wall_clearance_in(&Player::new(feet), room), world.structural_clearance_in(&Player::new(feet), room));
            }
            for up in [20.0f32, 100.0, 150.0] {
                for k in 0..16 {
                    let a = (k as f32 * 22.5f32).to_radians();
                    let dir = [a.cos(), 0.0, a.sin()];
                    let o = [feet[0], feet[1] + up, feet[2]];
                    if let Some(h) = world.raycast_hit(o, dir, 60.0) {
                        let at = [o[0] + dir[0] * h.dist, o[1], o[2] + dir[2] * h.dist];
                        let material = h.material.and_then(|m| level.materials.materials.get(m)).map_or("-", |m| m.filename.as_str());
                        println!("  {up:3.0} up, bearing {:5.1}: {:4.1} away, room {:?}, {material}, door {:?}", k as f32 * 22.5, h.dist, h.room, world.door_struck(at, h.normal));
                    }
                }
            }
        }
        _ => eprintln!("clip-sweep travel | dead MAP... | alive MAP... | probe MAP x y z"),
    }
    Ok(())
}

fn lying(motion: &'static str, pos: V3, yaw: f32) -> Npc {
    let mut n = Npc { pos, floor: pos[1], yaw, ..Npc::default() };
    n.health.state = NpcState::Dead { motion, start: LONG_DEAD };
    n
}

fn travel(chars: &Characters) {
    println!("{:12} {:>6} {:>8} {:>8} {:>9} {:>9} {:>9}", "fall", "frames", "root fwd", "root side", "far now", "far ever", "far dir");
    for &m in STANDING_FALLS.iter().chain(&LOW_FALLS) {
        let frames = chars.frames(m);
        let mut far_ever = 0.0f32;
        let mut end = (0.0, [0.0; 3], [0.0; 3]);
        let n_frames = frames.max(1.0) as usize;
        for f in 0..n_frames {
            let mut n = lying(m, [0.0; 3], 0.0);
            n.health.state = NpcState::Dead { motion: m, start: 0.0 };
            let t = f as f32 / 30.0;
            let posed = chars.pose(&n, t, 1.0, 0.0);
            let bones = chars.bones(&n, t, 1.0, 0.0).unwrap_or_default();
            let (far, at) = posed.iter().map(|p| (p[0].hypot(p[2]), *p)).fold((0.0, [0.0; 3]), |a, b| if b.0 > a.0 { b } else { a });
            far_ever = far_ever.max(far);
            if f + 1 == n_frames {
                end = (far, at, bones.first().map_or([0.0; 3], |b| b.pos));
            }
        }
        let (far, at, root) = end;
        let dir = match (at[2].abs() > at[0].abs(), at[2] > 0.0, at[0] > 0.0) {
            (true, true, _) => "front",
            (true, false, _) => "back",
            (false, _, true) => "side+x",
            (false, _, false) => "side-x",
        };
        println!("{m:12} {frames:6.0} {:8.0} {:8.0} {far:9.0} {far_ever:9.0} {dir:>9}", root[2], root[0]);
    }
}

/// Spots across every room's floors, a body's width apart, where a body fits standing and a wall
/// is within `near` across the floor at the waist
fn spots(world: &CollisionWorld, step: f32, near: f32) -> (usize, Vec<V3>) {
    let (mut fit, mut out) = (0, Vec::new());
    for room in world.rooms_with_floors() {
        let Some([x0, z0, x1, z1]) = world.floor_bounds(room) else { continue };
        let mut x = x0 + step / 2.0;
        while x < x1 {
            let mut z = z0 + step / 2.0;
            while z < z1 {
                for y in world.floors_in(room, x, z) {
                    let p = Player::new([x, y, z]);
                    if world.wall_clearance_in(&p, room) < 0.0 || world.wall_clearance(&p) < 0.0 {
                        continue;
                    }
                    fit += 1;
                    let waist = [x, y + 90.0, z];
                    let walled = (0..16).any(|k| {
                        let a = (k as f32 * 22.5f32).to_radians();
                        world.raycast_hit(waist, [a.cos(), 0.0, a.sin()], near).is_some()
                    });
                    if walled {
                        out.push([x, y, z]);
                    }
                }
                z += step;
            }
            x += step;
        }
    }
    (fit, out)
}

fn dead(chars: &Characters, map: &str) -> anyhow::Result<()> {
    let level = rogue_reborn::map::read(Path::new(map))?;
    let world = CollisionWorld::from_map(&level, Params::default());
    let (fit, mut near) = spots(&world, 80.0, 150.0);
    // At most 150 spots a level, spread over its list
    let every = near.len().div_ceil(150).max(1);
    near = near.into_iter().step_by(every).collect();
    let mut per: BTreeMap<&str, (u32, u32, u32, u32)> = BTreeMap::new();
    let mut chosen: BTreeMap<&str, u32> = BTreeMap::new();
    let kinds: std::cell::RefCell<BTreeMap<&str, u32>> = Default::default();
    let in_room = |p: V3| !level.rooms.containing(p).is_empty();
    // As a live game reads a fallen body's floor: among its own room's sections
    let floor_names = |feet: V3, p: V3| rogue_reborn::sim::fall_floor_names(&level, &world, feet, p);
    let faces = |a: V3, b: V3, r: f32, h: f32| world.mover_push(a, b, r, h);
    let ground = characters::FallGround { world: &world, in_room: &in_room, floor_names: &floor_names, push: &faces, as_original: false, whole: false, rooms: None };
    // The host's fall speed for terrorists (the sweep's bodies are terrorists): CLIP_FALLS, 1 unless set
    let falls: f32 = std::env::var("CLIP_FALLS").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    for &at in &near {
        for k in 0..8u32 {
            let yaw = 45.0 * k as f32;
            for m in STANDING_FALLS {
                let mut n = lying(m, at, yaw);
                let depth = |n: &Npc| characters::corpse_through_walls(chars, &world, n, 1).map_or(0.0, |(d, _)| d);
                let raw = depth(&n) > CORPSE_POKE;
                // Held off the walls through the fall, tick by tick (a fall that ends clear is taken
                // to stay clear: the hold only moves a body away from a wall)
                // As the game now plays it: the original's choice of fall, then held off the walls
                // through it tick by tick; `clear` also lays it down clear after the choice (the
                // `corpse_clear` setting). A fall kept as given that ends clear is taken to stay clear:
                // the hold only moves a body away from a wall.
                let play = |clear: bool| -> bool {
                    let mut h = Npc { terrorist: true, ..n.clone() };
                    h.health.state = NpcState::Dead { motion: m, start: 0.0 };
                    characters::choose_fall(chars, &ground, &mut h, rogue_reborn::combat::Facing::Back, &mut || k.wrapping_mul(0x2545_f491));
                    if !clear {
                        let NpcState::Dead { motion, .. } = h.health.state else { return false };
                        let kind = match (motion == m, h.fall) {
                            (true, characters::FallHold::Head) => "as given, head held (flat)",
                            (_, characters::FallHold::Ease { .. }) if motion != m => "stairs, eased",
                            (true, characters::FallHold::Ease { .. }) => "as given, eased (fits)",
                            (false, _) => "cramped (no fit or a drop)",
                        };
                        *kinds.borrow_mut().entry(kind).or_insert(0u32) += 1;
                    }
                    if clear {
                        characters::lay_down(chars, &world, &mut h);
                    }
                    let NpcState::Dead { motion, .. } = h.health.state else { return false };
                    if !raw && motion == m && h.yaw == n.yaw {
                        return false;
                    }
                    let end = chars.frames(motion) / 30.0 / falls;
                    let mut now = 0.0;
                    while now < end {
                        now += rogue_reborn::sim::TICK;
                        characters::hold_off_walls(chars, &faces, &mut h, now, falls);
                    }
                    h.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                    depth(&h) > CORPSE_POKE
                };
                let (held, cleared) = (play(false), play(true));
                *chosen.entry(m).or_default() += cleared as u32;
                characters::lay_down(chars, &world, &mut n);
                let laid = depth(&n) > CORPSE_POKE;
                let e = per.entry(m).or_default();
                e.0 += 1;
                e.1 += raw as u32;
                e.2 += laid as u32;
                e.3 += held as u32;
            }
        }
    }
    let pct = |a: u32, n: u32| 100.0 * a as f32 / n.max(1) as f32;
    let (n, raw, laid, held) = per.values().fold((0, 0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3));
    let cleared: u32 = chosen.values().sum();
    println!("DEAD {map}: {fit} spots fit a body, {} of them near a wall tried; falls {n}: through a wall as given {raw} ({:.1}%), the original's choice and hold {held} ({:.1}%), with corpse_clear {cleared} ({:.1}%), lay_down alone {laid} ({:.1}%)",
        near.len(), pct(raw, n), pct(held, n), pct(cleared, n), pct(laid, n));
    println!("  chosen: {:?}", kinds.borrow());
    for (m, (n, raw, laid, held)) in per {
        let c = chosen.get(m).copied().unwrap_or(0);
        println!("  {m:12} {n:5} given {raw:5} ({:4.1}%) chosen {held:5} ({:4.1}%) clear {c:5} ({:4.1}%) laid {laid:4} ({:4.1}%)", pct(raw, n), pct(held, n), pct(c, n), pct(laid, n));
    }
    Ok(())
}

/// How far the drawn body (and its gun) reaches into a wall: the deepest of its points that lie past
/// a steep face seen from the waist, and whether that point is the gun's
fn into_wall(chars: &Characters, world: &CollisionWorld, n: &Npc, now: f32) -> Option<(f32, bool, String)> {
    let posed = chars.pose(n, now, 1.0, Characters::idle_frame(n, now));
    let place = chars.placement(n);
    let mut points: Vec<(V3, bool)> = posed.into_iter().map(|v| (place.to_world(v), false)).collect();
    if n.weapon.is_some() {
        // As poke_into_walls: the gun in front, which the model does not carry
        let f = place.forward();
        points.push(([n.pos[0] + f[0] * 70.0, place.pos[1] + 110.0 * n.scale[1], n.pos[2] + f[2] * 70.0], true));
    }
    let waist = [n.pos[0], place.pos[1] + 90.0 * n.scale[1], n.pos[2]];
    let mut worst: Option<(f32, bool, String)> = None;
    for (p, gun) in points {
        let d = [p[0] - waist[0], p[1] - waist[1], p[2] - waist[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1.0 {
            continue;
        }
        if let Some(h) = world.raycast_hit(waist, [d[0] / len, d[1] / len, d[2] / len], len) {
            let depth = len - h.dist;
            if h.normal[1].abs() < 0.7 && depth > 0.5 && worst.as_ref().is_none_or(|(w, _, _)| depth > *w) {
                // The wall's height: what a level ray from the feet up meets along the same bearing
                let flat = d[0].hypot(d[2]).max(1e-3);
                let rows: String = [10.0f32, 40.0, 70.0, 100.0, 130.0, 160.0].iter().map(|&up| {
                    let o = [n.pos[0], place.pos[1] + up, n.pos[2]];
                    if world.raycast_hit(o, [d[0] / flat, 0.0, d[2] / flat], flat + 5.0).is_some() { '#' } else { '.' }
                }).collect();
                let what = format!("point {:.0} up, {:.0} out; face room {:?} material {:?}, wall by height 10..160 [{rows}]",
                    p[1] - place.pos[1], flat, h.room, h.material);
                worst = Some((depth, gun, what));
            }
        }
    }
    worst
}

fn alive(map: &str) -> anyhow::Result<()> {
    use rogue_reborn::mission::Difficulty;
    use rogue_reborn::net::proto::{Setup, UNIFORMS};
    let Some(mission) = rogue_reborn::mission::find(Path::new(map), Difficulty::Medium) else {
        println!("ALIVE {map}: no mission");
        return Ok(());
    };
    let setup = Setup {
        seats: Vec::new(), map: map.to_string(), model: MODEL.to_string(), idle: "up_none_cyc".to_string(),
        magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 7, culling: true, pvp: false,
        friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false,
        difficulty: Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: UNIFORMS.map(String::from), base_pairs: Vec::new(),
        doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
    };
    let mut sim = rogue_reborn::net::setup::build_sim(&setup)?;
    let tick = rogue_reborn::sim::TICK;
    // (samples, into a wall over CORPSE_POKE, of those the gun alone, the body) for walking and standing
    let mut walk = [0u32; 4];
    let mut stand = [0u32; 4];
    let mut worst: Vec<(f32, String)> = Vec::new();
    let mut causes: BTreeMap<&str, u32> = BTreeMap::new();
    let seconds = 120;
    // Each character's capsule clearance at its feet, the tick before, and where it was
    let clearance = |sim: &rogue_reborn::sim::Sim, n: &Npc| sim.world.wall_clearance(&Player::new([n.pos[0], n.floor, n.pos[2]]));
    let mut before: Vec<(f32, V3)> = sim.npcs.iter().map(|n| (clearance(&sim, n), n.pos)).collect();
    let mut entered = 0;
    let (mut goals, mut walks, mut short): (Vec<Option<V3>>, u32, Vec<usize>) = (vec![None; sim.npcs.len()], 0, Vec::new());
    for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| !n.health.is_dead()) {
        if before[i].0 < -5.0 {
            println!("  START #{i} at ({:.0}, {:.0}, {:.0}) capsule clearance {:.0}", n.pos[0], n.floor, n.pos[2], before[i].0);
        }
    }
    for t in 0..seconds * 60 {
        sim.tick(&[], tick);
        // Each walk a terrorist sets out on: where its way ends, and whether it gets there
        for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| !n.health.is_dead()) {
            let end = n.mind.as_ref().and_then(|m| m.path.last().map(|p| p.0));
            match (goals[i], end, n.walking) {
                (None, Some(e), true) => goals[i] = Some(e),
                (Some(g), Some(e), true) if (g[0] - e[0]).hypot(g[2] - e[2]) > 1.0 => {
                    // A new way before the old one ended: the old one counts as given up only if it
                    // was not near its end
                    walks += 1;
                    if (n.pos[0] - g[0]).hypot(n.pos[2] - g[2]) > 100.0 { short.push(i); }
                    goals[i] = Some(e);
                }
                (Some(g), _, false) | (Some(g), None, _) => {
                    walks += 1;
                    if (n.pos[0] - g[0]).hypot(n.pos[2] - g[2]) > 100.0 { short.push(i); }
                    goals[i] = None;
                }
                _ => {}
            }
        }
        for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| !n.health.is_dead()) {
            let c = clearance(&sim, n);
            if before[i].0 >= -5.0 && c < -5.0 {
                entered += 1;
                if entered <= 12 {
                    let path: Vec<String> = n.mind.as_ref().map(|m| m.path.iter().take(3).map(|(p, d)| format!("({:.0}, {:.0}, {:.0}){}", p[0], p[1], p[2], if d.is_some() { " door" } else { "" })).collect()).unwrap_or_default();
                    let m = n.mind.as_ref();
                    println!("  ENTER #{i} t={:.2} from ({:.0}, {:.0}) clear {:.0} to ({:.0}, {:.0}, {:.0}) clear {c:.0}, walking {}, step {:?} errand {:?} seek {:?}, path {path:?}",
                        sim.time, before[i].1[0], before[i].1[2], before[i].0, n.pos[0], n.floor, n.pos[2], n.walking, m.map(|m| m.step), m.and_then(|m| m.errand), m.and_then(|m| m.seek.map(|s| s.0)));
                }
            }
            before[i] = (c, n.pos);
        }
        if t % 30 != 0 {
            continue;
        }
        let Some(chars) = sim.characters.as_ref() else { break };
        for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| !n.health.is_dead()) {
            let tally = if n.walking { &mut walk } else { &mut stand };
            tally[0] += 1;
            if let Some((d, gun, what)) = into_wall(chars, &sim.world, n, sim.time).filter(|(d, _, _)| *d > CORPSE_POKE) {
                tally[1] += 1;
                tally[if gun { 2 } else { 3 }] += 1;
                let clear = sim.world.wall_clearance(&Player::new([n.pos[0], n.floor, n.pos[2]]));
                // Why: its feet in a wall's reach (the way it walks or stands), the wall too low for the
                // body's capsule (under 100 here), else the drawn body or gun reaching past the capsule
                let low = what.split('[').nth(1).is_some_and(|r| !r[3..6].contains('#'));
                // In a wall: is the nearest face round the waist a door's leaf, the frame of a doorway the
                // character is passing (a portal within reach), or a plain wall
                let nearest = (0..16).filter_map(|k| {
                    let a = (k as f32 * 22.5f32).to_radians();
                    let (o, dir) = ([n.pos[0], n.floor + 100.0, n.pos[2]], [a.cos(), 0.0, a.sin()]);
                    let h = sim.world.raycast_hit(o, dir, 40.0)?;
                    Some((h.dist, sim.world.door_struck([o[0] + dir[0] * h.dist, o[1], o[2] + dir[2] * h.dist], h.normal).is_some()))
                }).min_by(|a, b| a.0.total_cmp(&b.0));
                let in_doorway = n.mind.as_ref().is_some_and(|m| m.path.first().is_some_and(|p| p.1.is_some()));
                let why = if clear < -0.5 {
                    match (nearest.is_some_and(|h| h.1), in_doorway) {
                        (true, _) => "feet in a door leaf",
                        (false, true) => "feet in a doorway's frame",
                        (false, false) => "feet in a wall",
                    }
                } else if low { "low wall" } else if gun { "gun reach" } else { "body reach" };
                *causes.entry(why).or_insert(0u32) += 1;
                worst.push((d, format!("#{i} t={:.1} at ({:.0}, {:.0}, {:.0}) yaw {:.0} {} {:?} {} [{why}]: {d:.0} in, capsule clearance {clear:.0}; rooms {:?}; {what}",
                    sim.time, n.pos[0], n.floor, n.pos[2], n.yaw, if n.walking { "walking" } else { "standing" }, n.stance, if gun { "gun" } else { "body" },
                    sim.rooms_of([n.pos[0], n.floor, n.pos[2]]))));
            }
        }
    }
    let pct = |a: u32, b: u32| 100.0 * a as f32 / b.max(1) as f32;
    println!("ALIVE {map}: {} characters, {seconds} s; walking {} samples, {} into a wall ({:.1}%: gun {} body {}); standing {} samples, {} into a wall ({:.1}%: gun {} body {})",
        sim.npcs.len(), walk[0], walk[1], pct(walk[1], walk[0]), walk[2], walk[3], stand[0], stand[1], pct(stand[1], stand[0]), stand[2], stand[3]);
    println!("  causes: {causes:?}; walked into a wall's reach {entered} times");
    let walks_short = short.len();
    short.sort();
    short.dedup();
    println!("  walks {walks}, ended short of their way's end {} times; terrorists that ever stopped short: {short:?}",
        walks_short);
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    // The deepest few, one per character
    let mut shown = Vec::new();
    for (_, w) in worst.iter().filter(|(_, w)| {
        let who = w.split(' ').next().unwrap_or("").to_string();
        let new = !shown.contains(&who);
        if new {
            shown.push(who);
        }
        new
    }).take(8) {
        println!("  {w}");
    }
    Ok(())
}
