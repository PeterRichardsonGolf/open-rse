use anyhow::Result;
use rogue_reborn::collision::{CollisionWorld, Params};
use rogue_reborn::occlusion::Render;
use rogue_reborn::sim::{Config, Sim};
use rogue_reborn::sound::{distance_gain, send_gain, volume_gain};
use rogue_reborn::{map, mission, soundway, stp};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;

/// How the level mixes a sound heard from each room around a listener, before and after
/// the portal rules: `sound-through-rooms MAP MISSION LISTENER_ROOM`
///
/// "before" is the rule of build 3e0a785: a sound in another room than the listener's is heard as
/// it is (direct and reverb send untouched, only its distance law). "after" is `soundway::way`.
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let level = Rc::new(map::read(Path::new(&a[1]))?);
    let text = String::from_utf8_lossy(&std::fs::read(&a[2])?).into_owned();
    let flags = mission::room_flags_in(&text);
    let listener_room: u32 = a[3].parse()?;
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let sim = Sim::new(level.clone(), world, config, None, Vec::new());
    let surfaces = stp::Surfaces::read(&Path::new(&a[1]).with_extension("stp")).unwrap_or_default();
    let ways = soundway::Level::new(&level, flags.clone());
    let index = |n: u32| (0..level.rooms.rooms.len()).find(|&i| sim.visibility.number_of(i) == Some(n));
    let me = sim.visibility.center(listener_room).expect("the listener's room");
    let me = [me[0], me[1], me[2]];
    println!("listener in room {listener_room} at ({:.0},{:.0},{:.0}), flags {:?}", me[0], me[1], me[2], flags.get(&listener_room));
    if let Ok(points) = std::env::var("POINTS") {
        for p in points.split(';') {
            let v: Vec<f32> = p.split(',').filter_map(|n| n.parse().ok()).collect();
            let room = level.rooms.locate([v[0], v[1] + 50.0, v[2]], None).and_then(|i| sim.visibility.number_of(i));
            let floor = sim.world.raycast_hit([v[0], v[1] + 300.0, v[2]], [0.0, -1.0, 0.0], 900.0).map(|h| v[1] + 300.0 - h.dist);
            println!("point {p} is in room {room:?}, floor below at y {floor:?}");
        }
    }
    if std::env::var_os("PORTALS").is_some() {
        for (i, p) in level.portals.portals.iter().enumerate() {
            if p.room == listener_room || p.opposite_room == listener_room {
                let c = &ways.graph.portals[i];
                println!("portal {i} {} rooms {}-{} centre ({:.0},{:.0},{:.0}) area {:.0} open={}", p.name, p.room, p.opposite_room, c.center[0], c.center[1], c.center[2], rogue_reborn::propagation::area(&c.polygon), c.open);
            }
        }
    }
    // Rooms by portal depth from the listener's
    let mut depth: HashMap<u32, i32> = HashMap::from([(listener_room, 0)]);
    let mut queue = VecDeque::from([listener_room]);
    while let Some(r) = queue.pop_front() {
        for p in &ways.graph.portals {
            let other = if p.rooms[0] == r { p.rooms[1] } else if p.rooms[1] == r { p.rooms[0] } else { continue };
            if !depth.contains_key(&other) {
                depth.insert(other, depth[&r] + 1);
                queue.push_back(other);
            }
        }
    }
    // (name, volume, near, far) from soundvol.txt: a terrorist's footstep and a gunshot
    let sounds = [("F_TWINT1.WAV", 15.0f32, 200.0f32, 500.0f32), ("C_SB5K3.WAV", 100.0, 1000.0, 10000.0)];
    let mut rooms: Vec<(u32, i32)> = depth.into_iter().collect();
    rooms.sort_by_key(|&(r, d)| (d, r));
    println!("{:<14} {:>4} {:>5} {:>6} | {:^27} | {:^55}", "sound", "room", "hops", "dist", "before: direct  send", "after: direct   lowpass(hf)  lf      send   kept");
    for &(room, hops) in rooms.iter().filter(|&&(_, d)| d <= 4) {
        let Some(c) = sim.visibility.center(room) else { continue };
        let at = [c[0], c[1], c[2]];
        let d = ((at[0] - me[0]).powi(2) + (at[1] - me[1]).powi(2) + (at[2] - me[2]).powi(2)).sqrt();
        if index(room).is_none() {
            continue;
        }
        for &(name, v, near, far) in &sounds {
            let base = volume_gain(v);
            let direct = base * distance_gain(d, near, far);
            let send = base * send_gain(d, near, far, 0.0);
            let way = soundway::way(&sim, &ways, &surfaces, me, index(listener_room), at, near, far, None);
            let way = if index(room).is_some() { way } else { Render::NEUTRAL };
            let keep = volume_gain(way.volume * 100.0);
            println!("{name:<14} {room:>4} {hops:>5} {d:>6.0} | {direct:>13.5} {send:>8.5} | {:>9.5} {:>10.4} {:>8.4} {:>9.5} {:>6.3}",
                direct * keep * if way.volume > 0.0 { 1.0 } else { 0.0 }, way.hf, way.lf, send * keep * way.send, way.volume);
        }
    }
    Ok(())
}
