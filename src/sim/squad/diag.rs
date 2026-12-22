//! A headless fight harness, for finding out why the team loses fights to the terrorists. It
//! runs a level with the terrorists able to hurt the team, a scripted bot in the player's place
//! (or alone), and prints one line for each engagement, hit and death: `ENG`, `HIT`, `DEATH`,
//! `SHOT` and `RUN` lines, comma separated, for a script to total.
//!
//! `LEVELS` in the environment names the levels (`rm05:1,rm05:2,cl01:1`: a level and the number
//! of its spawn point the player starts at), `SEEDS` how many bot seeds (default 2), `TEAM`
//! the team's size (default 3), `SECS` the length of a run (default 180), `SKILL` the bot's
//! (`easy`, `normal`, `hard`).

use super::*;
use crate::sim::Shooter;
use std::collections::HashMap;
use std::path::Path;

const HUMAN: usize = 0;

const NAN: f32 = f32::NAN;

#[derive(Clone, Debug)]
struct Eng {
    first: f32,
    last: f32,
    dist0: f32,
    vis_npc: f32,
    vis_tm: f32,
    npc_tgt: f32,
    tm_tgt: f32,
    npc_shot: f32,
    tm_shot: f32,
    npc_shots: u32,
    npc_hits: u32,
    tm_shots: u32,
    tm_hits: u32,
    /// How far the shooter's facing was off the bearing to the other when the terrorist first
    /// took aim at the player, and whether that player was moving then
    off_at_npc_tgt: f32,
    moving_at_npc_tgt: bool,
    had_target_at_npc_tgt: bool,
}

impl Eng {
    fn new(now: f32, dist: f32) -> Eng {
        Eng { first: now, last: now, dist0: dist, vis_npc: NAN, vis_tm: NAN, npc_tgt: NAN, tm_tgt: NAN, npc_shot: NAN, tm_shot: NAN, npc_shots: 0, npc_hits: 0, tm_shots: 0, tm_hits: 0, off_at_npc_tgt: NAN, moving_at_npc_tgt: false, had_target_at_npc_tgt: false }
    }
}

fn first(slot: &mut f32, now: f32) {
    if slot.is_nan() {
        *slot = now;
    }
}

fn num_after(line: &str, key: &str) -> Option<f32> {
    let at = line.find(key)? + key.len();
    line[at..].split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).next()?.parse().ok()
}

/// How far `p` is from the line through `a` and `b`
fn line_offset(a: V3, b: V3, p: V3) -> f32 {
    let d = sub(b, a);
    let l = length(d).max(1e-3);
    let u = d.map(|v| v / l);
    let q = sub(p, a);
    let t = q[0] * u[0] + q[1] * u[1] + q[2] * u[2];
    length(sub(q, u.map(|v| v * t)))
}

fn part_at(sim: &Sim, victim: usize, at: V3) -> String {
    let p = &sim.players[victim];
    let parts = sim.hit_parts(p.player.pos, p.player.crouched, [0.0; 3]);
    let y = at[1];
    let best = parts.iter().min_by(|a, b| {
        let d = |h: &crate::sim::HitPart| if y < h.bottom[1] { h.bottom[1] - y } else if y > h.top { y - h.top } else { 0.0 };
        d(a).total_cmp(&d(b))
    });
    best.map_or("?".to_string(), |h| format!("{:?}", h.part))
}

fn build(name: &str) -> Option<(Sim, Vec<V3>, String)> {
    let map = format!("data/map/{name}/{name}.map");
    let model = "data/character/team_hrt/blue_M_a.CRP";
    if !Path::new(&map).exists() || !Path::new(model).exists() {
        return None;
    }
    // A level with no mission file of its own (EP06) is built bare
    let mission = crate::mission::find(Path::new(&map), crate::mission::Difficulty::Medium);
    let setup = crate::net::proto::Setup { map: map.clone(), model: model.to_string(), mission: mission.map(|m| m.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).ok()?;
    sim.god = false;
    let spawns = crate::levels::find_mission_spawns(Path::new(&map));
    // A level with no spawn of its own is started at `START` (feet, x,y,z)
    let start = std::env::var("START").ok().and_then(|v| <[f32; 3]>::try_from(v.split(',').filter_map(|x| x.parse().ok()).collect::<Vec<f32>>()).ok());
    let p = spawns.first().copied().or(start)?;
    let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
    assert_eq!(sim.add_player([p[0], floor, p[2]]), Some(HUMAN));
    Some((sim, spawns, map))
}

fn pct(v: &mut Vec<f32>, q: f32) -> f32 {
    v.retain(|x| !x.is_nan());
    if v.is_empty() {
        return NAN;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f32 * q) as usize]
}

struct Totals {
    shots: HashMap<String, (u32, u32)>,
    /// Width of the spread at the target, and the aim's error, at each shot, by shooter kind
    width: HashMap<&'static str, Vec<f32>>,
    off: HashMap<&'static str, Vec<f32>>,
}

/// One tick as `Squad::tick` does it, with a rule for when a member may pull the trigger, to
/// measure what each would change
fn tick_with(squad: &mut Squad, sim: &mut Sim, human_input: Input, clear: bool, gate: f32) -> Vec<Event> {
    let mut thought = squad.think(sim, HUMAN);
    for (slot, spot) in std::mem::take(&mut thought.moves) {
        sim.players[slot].player = Player::new(spot);
        sim.players[slot].peek = None;
    }
    if let Some(input) = thought.inputs.get_mut(HUMAN) {
        *input = human_input;
    }
    for m in squad.members() {
        let Some(t) = m.target else { continue };
        let eye = sim.eye(m.slot);
        let d = length(sub(t.aim, eye));
        let input = &mut thought.inputs[m.slot];
        // A bullet's own way: it stops at any face of the level, not just those of the rooms
        // the sight test takes
        let way = sub(t.aim, eye).map(|v| v / d.max(1e-3));
        if clear && sim.world.bullet_hit(eye, way, d).is_some_and(|h| h.dist < d - 30.0) {
            input.fire = false;
        }
        if gate > 0.0 && sim.players[m.slot].aim.angle * d > gate {
            input.fire = false;
        }
    }
    let events = sim.tick(&thought.inputs, TICK);
    squad.hear(sim, HUMAN, &events);
    events
}

fn run(level: &str, spawn: usize, seed: u64, team: usize, secs: f32, skill: Skill, tag: &str, abl: (bool, f32, f32, bool), totals: &mut Totals) {
    let Some((mut sim, spawns, map)) = build(level) else { println!("RUN,{tag},{level},skipped"); return };
    let start = spawns.get(spawn.wrapping_sub(1)).copied().unwrap_or(spawns[0]);
    let floor = sim.world.ground_at(start[0], start[2], start[1] + 100.0).unwrap_or(start[1]);
    sim.players[HUMAN].player = Player::new([start[0], floor, start[2]]);
    let nav = Navigation::for_map(&sim, &map, None);
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, &map, None)));
    squad.enlist(&mut sim, HUMAN, &spawns, team);
    if abl.3 {
        // Sharper aim and a quicker reaction than the teammates have
        for m in squad.members.iter_mut() {
            let sk = Skill { reaction: 0.1, aim_error: 0.5, turn_rate: 540.0, sight: SIGHT, field: FIELD, grenade_every: 1e9, recoil_climb: 1.0, recoil_recover: 10.0 };
            m.gunner = Bot::gunner(sk, 99 + m.slot as u64);
        }
    }
    if abl.2 > 0.0 {
        for n in sim.npcs.iter_mut() {
            if let Some(mind) = n.mind.as_mut() {
                mind.gun.moving = mind.gun.moving.map(|v| v * abl.2);
            }
        }
    }
    let mut driver = Bot::new(skill, seed);
    let params = *sim.world.params();
    let n_ter = sim.npcs.iter().filter(|n| n.mind.is_some()).count();

    let mut engs: HashMap<(usize, usize), Eng> = HashMap::new();
    let mut hp_prev: Vec<f32> = sim.players.iter().map(|p| p.hp).collect();
    let mut died: Vec<Option<f32>> = vec![None; sim.players.len()];
    let mut npc_dead: Vec<Option<(f32, usize)>> = vec![None; sim.npcs.len()];
    let mut npc_tgt_prev: Vec<Option<usize>> = vec![None; sim.npcs.len()];
    // For each member: the target it holds, since when, when it was on it, and when it first fired
    let mut held: HashMap<usize, (usize, f32, f32, f32)> = HashMap::new();
    let mut shots_by: HashMap<usize, (u32, u32)> = HashMap::new();
    let mut ticks = 0u64;
    // Terrorist hits on players, and those with a wall in between
    let mut thru = [0u32; 2];
    // Member ticks with a target, and of those with a friend in the line, or a face of the level in it
    let mut busy = [0u64; 4];
    let mut tgt_lines = Vec::new();
    for _ in 0..(secs / TICK) as usize {
        ticks += 1;
        let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
        let events = if abl.0 || abl.1 > 0.0 { tick_with(&mut squad, &mut sim, input, abl.0, abl.1) } else { squad.tick(&mut sim, HUMAN, input) };
        let now = sim.time;
        // Pair the log lines with the shots that follow them
        let mut hurt: Option<(usize, f32)> = None;
        let mut hit_part: Option<(String, bool)> = None;
        for e in &events {
            match e {
                Event::Log(l) if l.contains(" hurt by ") && !l.contains("from player") => {
                    if let (Some(v), Some(a)) = (num_after(l, "player "), num_after(l, "hurt by ")) {
                        hurt = Some((v as usize, a));
                    }
                }
                Event::Log(l) if l.contains("shot hit character ") && !l.contains("'s shot") => {
                    let at = l.find(": ").map_or(0, |a| a + 2);
                    let part = l[at..].split(' ').next().unwrap_or("?").to_string();
                    let killed = l.contains("Killed");
                    let npc = num_after(l, "shot hit character ").map_or(0, |n| n as usize);
                    hit_part = Some((format!("{part}|{killed}|{npc}"), killed));
                }
                Event::CharacterShot { npc, start, end } => {
                    let Some(mind) = sim.npcs[*npc].mind.as_ref() else { continue };
                    let Some(tgt) = mind.target else { continue };
                    let e = engs.entry((*npc, tgt)).or_insert_with(|| Eng::new(now, NAN));
                    e.npc_shots += 1;
                    first(&mut e.npc_shot, now);
                    let s = shots_by.entry(1000 + npc).or_default();
                    s.0 += 1;
                    let dist = dist3(sim.eye(tgt), sim.npcs[*npc].pos);
                    {
                        let tp = &sim.players[tgt];
                        let h = params.body_height(tp.player.crouched);
                        let up = if mind.skill > 0.74 { 0.94 } else { 0.65 };
                        let aim_pt = [tp.player.pos[0], tp.player.pos[1] + up * h, tp.player.pos[2]];
                        let off_u = line_offset(*start, *end, aim_pt);
                        println!("SHOT,npc,{tag},{level},{spawn},{seed},{now:.2},{npc},{dist:.0},{off_u:.1},{},{},{:.1},{},{}", hurt.is_some(), false, mind.aim.angle * dist, tp.moved_speed > 20.0, tp.player.crouched);
                    }
                    totals.width.entry("npc").or_default().push(mind.aim.angle * dist);
                    if let Some((v, amount)) = hurt.take() {
                        if v < sim.players.len() {
                            e.npc_hits += 1;
                            s.1 += 1;
                            let part = part_at(&sim, v, *end);
                            // Through a wall: a face a player's bullet stops at lies between the shooter and the one it hit
                            let neye = [sim.npcs[*npc].pos[0], sim.npcs[*npc].floor + params.eye_height, sim.npcs[*npc].pos[2]];
                            let dd = dist3(neye, *end);
                            let way = sub(*end, neye).map(|c| c / dd.max(1e-3));
                            thru[0] += 1;
                            if let Some(h) = sim.world.bullet_hit(neye, way, dd).filter(|h| h.dist < dd - 5.0) {
                                thru[1] += 1;
                                println!("THRU,{tag},{level},{spawn},{seed},{now:.2},{npc},{v},{dd:.0},{:.0},{:?},{:?}", h.dist, h.material, h.room);
                            }
                            println!("HIT,npc,{tag},{level},{spawn},{seed},{now:.2},{npc},{v},{part},{dist:.0},{amount:.0},{:.2}", mind.skill);
                        }
                    }
                }
                Event::Shot { player, start, end, hit_character } => {
                    let who = *player;
                    let sh = shots_by.entry(who).or_default();
                    sh.0 += 1;
                    let eye = sim.eye(who);
                    // The target: a member's, else for the player the nearest terrorist near its look
                    let tgt = squad.members().iter().find(|m| m.slot == who).and_then(|m| m.target());
                    let (kind, dist, off) = if let Some(m) = squad.members().iter().find(|m| m.slot == who) {
                        let off = m.target.map(|t| {
                            let want = sub(t.aim, eye);
                            let f = m.gunner.facing();
                            angle_between(f.0, yaw_of(want)).abs().max((f.1 - crate::net::bot::pitch_of(want)).abs())
                        }).unwrap_or(NAN);
                        ("tm", m.target.map_or(NAN, |t| length(sub(t.aim, eye))), off)
                    } else {
                        ("human", NAN, NAN)
                    };
                    {
                        let tp = squad.members().iter().find(|m| m.slot == who).and_then(|m| m.target).map(|t| t.aim);
                        let aim_pt = tp.or_else(|| {
                            // The player's: the terrorist nearest where it looks
                            let f = dequantize(sim.players[who].look.0);
                            (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some() && !sim.npcs[i].health.is_dead())
                                .map(|i| { let n = &sim.npcs[i]; [n.pos[0], n.floor + 0.65 * params.body_height(false), n.pos[2]] })
                                .filter(|a| angle_between(f, yaw_of(sub(*a, eye))).abs() < 15.0 && sim.bot_sight_reach(eye, *a) >= length(sub(*a, eye)) - 30.0)
                                .min_by(|a, b| length(sub(*a, eye)).total_cmp(&length(sub(*b, eye))))
                        });
                        if let Some(a) = aim_pt {
                            let d = length(sub(a, eye));
                            let blocked = !*hit_character && length(sub(*end, *start)) < d - 60.0;
                            if blocked {
                                let hit = events.iter().filter_map(|e| match e { Event::BulletHit { point, material, surface, normal, .. } => Some((length(sub(*point, *end)), material.clone(), format!("{surface:?}"), *normal)), _ => None }).min_by(|a, b| a.0.total_cmp(&b.0));
                                let glass = events.iter().any(|e| matches!(e, Event::Glass { .. }));
                                if let Some((gap, material, surface, normal)) = hit {
                                    println!("BLK,{tag},{level},{spawn},{seed},{now:.2},{who},{d:.0},{:.0},{material},{surface},{gap:.0},{glass},{:.2},{:.2},{:.2},{:.0}", length(sub(*end, *start)), normal[0], normal[1], normal[2], line_offset(*start, *end, a));
                                } else {
                                    println!("BLK,{tag},{level},{spawn},{seed},{now:.2},{who},{d:.0},{:.0},none,none,0,{glass},0,0,0,{:.0}", length(sub(*end, *start)), line_offset(*start, *end, a));
                                }
                            }
                            let pp = &sim.players[who];
                            println!("SHOT,{kind},{tag},{level},{spawn},{seed},{now:.2},{who},{d:.0},{:.1},{hit_character},{blocked},{:.1},{},{}", line_offset(*start, *end, a), pp.aim.angle * d, pp.moved_speed > 20.0, pp.player.crouched);
                        }
                    }
                    totals.off.entry(kind).or_default().push(off);
                    let p = &sim.players[who];
                    if !dist.is_nan() {
                        totals.width.entry(kind).or_default().push(p.aim.angle * dist);
                    }
                    if let Some(n) = tgt {
                        let e = engs.entry((n, who)).or_insert_with(|| Eng::new(now, dist));
                        e.tm_shots += 1;
                        first(&mut e.tm_shot, now);
                        if *hit_character { e.tm_hits += 1; }
                    }
                    if *hit_character {
                        sh.1 += 1;
                        if let Some((info, killed)) = hit_part.take() {
                            let mut f = info.split('|');
                            let part = f.next().unwrap_or("?");
                            let npc: usize = f.nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
                            println!("HIT,{kind},{tag},{level},{spawn},{seed},{now:.2},{who},{npc},{part},{dist:.0},{killed},{:.2}", if kind == "tm" { off } else { NAN });
                            if killed {
                                if npc < npc_dead.len() && npc_dead[npc].is_none() {
                                    npc_dead[npc] = Some((now, who));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        for m in squad.members() {
            if let (Some(t), true) = (m.target, alive(&sim, m.slot)) {
                let eye = sim.eye(m.slot);
                let d = length(sub(t.aim, eye));
                let way = sub(t.aim, eye).map(|v| v / d.max(1e-3));
                busy[0] += 1;
                busy[1] += u64::from(friend_blocking(&sim, m.slot, eye, t.aim).is_some());
                busy[2] += u64::from(sim.world.bullet_hit(eye, way, d).is_some_and(|h| h.dist < d - 30.0));
                busy[3] += u64::from(sim.players[m.slot].aim.angle * d > 12.0);
            }
        }
        // Targets and sight, every other tick
        if ticks % 2 == 0 {
            for (slot, p) in sim.players.iter().enumerate() {
                if !p.active || p.respawn_at.is_some() || p.hp <= 0.0 {
                    continue;
                }
                let eye = sim.eye(slot);
                let m = squad.members().iter().find(|m| m.slot == slot);
                let body_h = params.body_height(p.player.crouched);
                let body = [p.player.pos[0], p.player.pos[1] + 0.65 * body_h, p.player.pos[2]];
                for (i, n) in sim.npcs.iter().enumerate() {
                    let Some(mind) = n.mind.as_ref() else { continue };
                    if n.health.is_dead() {
                        if npc_dead[i].is_none() {
                            npc_dead[i] = Some((now, usize::MAX));
                        }
                        continue;
                    }
                    let neye = [n.pos[0], n.floor + if kneels(n.stance) { params.crouch_eye_height } else { params.eye_height }, n.pos[2]];
                    let d = dist3(neye, body);
                    let los = d < 4500.0 && sim.bot_sight_reach(neye, body) >= d - 30.0;
                    let key = (i, slot);
                    if los {
                        let e = engs.entry(key).or_insert_with(|| Eng::new(now, d));
                        if now - e.last > 4.0 && e.npc_shots + e.tm_shots == 0 && e.npc_tgt.is_nan() {
                            *e = Eng::new(now, d);
                        }
                        e.last = now;
                        let visible = if p.player.crouched { 0.7 } else { 1.0 } * if p.aim.pace == crate::sim::aim::Pace::Stopped { 1.0 } else { 1.2 };
                        if mind.could_see(neye, n.yaw, body, visible) {
                            first(&mut e.vis_npc, now);
                        }
                        let to_me = sub(n.pos, eye);
                        let face = m.map_or(dequantize(p.look.0), |m| m.gunner.facing().0);
                        let ang = angle_between(face, yaw_of(to_me)).abs();
                        let sees_tm = if m.is_some() { ang <= FIELD && d <= SIGHT } else { ang <= 70.0 };
                        if sees_tm {
                            first(&mut e.vis_tm, now);
                        }
                        if mind.target == Some(slot) && npc_tgt_prev[i] != Some(slot) {
                            e.off_at_npc_tgt = ang;
                            e.moving_at_npc_tgt = p.moved_speed > 20.0;
                            e.had_target_at_npc_tgt = m.is_some_and(|m| m.target().is_some());
                        }
                    }
                    if mind.target == Some(slot) {
                        if let Some(e) = engs.get_mut(&key) {
                            first(&mut e.npc_tgt, now);
                        }
                    }
                    if m.is_some_and(|m| m.target() == Some(i)) {
                        let e = engs.entry(key).or_insert_with(|| Eng::new(now, d));
                        first(&mut e.tm_tgt, now);
                    }
                }
            }
            for (i, n) in sim.npcs.iter().enumerate() {
                npc_tgt_prev[i] = n.mind.as_ref().and_then(|m| m.target);
            }
            // The member's own turn onto its target
            for m in squad.members() {
                let Some(t) = m.target else { held.remove(&m.slot); continue };
                let eye = sim.eye(m.slot);
                let want = sub(t.aim, eye);
                let f = m.gunner.facing();
                let off = angle_between(f.0, yaw_of(want)).abs().max((f.1 - crate::net::bot::pitch_of(want)).abs());
                let h = held.entry(m.slot).or_insert((t.npc, now, NAN, NAN));
                if h.0 != t.npc {
                    *h = (t.npc, now, NAN, NAN);
                }
                if off < 5.0 {
                    first(&mut h.2, now);
                }
                // Time from target to aligned and to first shot, written once the shot comes
                if h.3.is_nan() && shots_by.get(&m.slot).is_some_and(|s| s.0 > 0) && events.iter().any(|e| matches!(e, Event::Shot { player, .. } if *player == m.slot)) {
                    h.3 = now;
                    tgt_lines.push(format!("TURN,{tag},{level},{spawn},{seed},{},{},{:.2},{:.2},{:.2},{:.0}", m.slot, t.npc, h.2 - h.1, h.3 - h.1, off, length(want)));
                }
            }
        }
        // Deaths
        for (slot, p) in sim.players.iter().enumerate() {
            if slot < hp_prev.len() && hp_prev[slot] > 0.0 && p.hp <= 0.0 && died[slot].is_none() {
                died[slot] = Some(now);
                let who = if slot == HUMAN { "human".to_string() } else { "tm".to_string() };
                let attackers: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.as_ref().is_some_and(|m| m.target == Some(slot)) && !sim.npcs[i].health.is_dead()).collect();
                // The killer: the terrorist that fired last at them
                let killer = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.as_ref().is_some_and(|m| m.target == Some(slot))).max_by(|&a, &b| sim.npcs[a].last_shot.total_cmp(&sim.npcs[b].last_shot));
                let eye = sim.eye(slot);
                let m = squad.members().iter().find(|m| m.slot == slot);
                let face = m.map_or(dequantize(p.look.0), |m| m.gunner.facing().0);
                let (off, d, skill_, sc, wpn, since) = match killer {
                    Some(k) => {
                        let n = &sim.npcs[k];
                        let mind = n.mind.as_ref().unwrap();
                        let w = n.weapon.and_then(|w| sim.characters.as_ref()?.weapons.get(w)).map_or("?".to_string(), |w| w.0.clone());
                        let e = engs.get(&(k, slot));
                        (angle_between(face, yaw_of(sub(n.pos, eye))).abs(), dist3(eye, n.pos), mind.skill, mind.self_control, w, e.map_or(NAN, |e| now - e.first))
                    }
                    None => (NAN, NAN, NAN, NAN, "?".to_string(), NAN),
                };
                let blocked = killer.is_some_and(|k| friend_blocking(&sim, slot, eye, [sim.npcs[k].pos[0], sim.npcs[k].floor + 100.0, sim.npcs[k].pos[2]]).is_some());
                println!("DEATH,{who},{tag},{level},{spawn},{seed},{now:.1},{slot},{:?},{off:.0},{d:.0},{},{},{blocked},{},{skill_:.2},{sc:.2},{wpn},{since:.1},{:?},{}",
                    killer, p.moved_speed > 20.0, p.player.crouched, attackers.len(), m.map_or(Doing::Waiting, |m| m.doing), m.is_some_and(|m| m.target().is_some()));
            }
            if slot < hp_prev.len() {
                hp_prev[slot] = p.hp;
            }
        }
        if sim.players[HUMAN].hp <= 0.0 && team == 0 {
            break;
        }
    }
    for l in tgt_lines {
        println!("{l}");
    }
    for ((i, slot), e) in &engs {
        let n = &sim.npcs[*i];
        let Some(mind) = n.mind.as_ref() else { continue };
        if e.npc_shots + e.tm_shots == 0 && e.npc_tgt.is_nan() && e.vis_npc.is_nan() {
            continue;
        }
        let kind = if *slot == HUMAN { "human" } else { "tm" };
        let nd = npc_dead[*i].map_or(NAN, |d| d.0);
        let nk = npc_dead[*i].map_or(-1, |d| d.1 as i64);
        println!("ENG,{kind},{tag},{level},{spawn},{seed},{i},{slot},{:.0},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{},{:.2},{},{},{nd:.2},{nk},{:.2},{:.2},{:.2}",
            e.dist0, e.first, e.vis_npc, e.vis_tm, e.npc_tgt, e.tm_tgt, e.npc_shot, e.tm_shot, e.npc_shots, e.npc_hits, e.tm_shots, e.tm_hits,
            e.off_at_npc_tgt, e.moving_at_npc_tgt, e.had_target_at_npc_tgt, died[*slot].unwrap_or(NAN), mind.skill, mind.self_control);
    }
    let killed = npc_dead.iter().flatten().count();
    let tm_alive = squad.members().iter().filter(|m| alive(&sim, m.slot)).count();
    let kills: Vec<u32> = sim.players.iter().map(|p| p.kills).collect();
    println!("THROUGH,{tag},{level},{spawn},{seed},{},{}", thru[0], thru[1]);
    println!("BUSY,{tag},{level},{spawn},{seed},{},{},{},{}", busy[0], busy[1], busy[2], busy[3]);
    println!("RUN,{tag},{level},{spawn},{seed},{secs},terrorists {n_ter},killed {killed},team {team},team_alive {tm_alive},human_dead {:?},kills {kills:?},shots {shots_by:?}", died[HUMAN]);
    for (k, v) in &shots_by {
        let e = totals.shots.entry(format!("{tag}:{}", if *k >= 1000 { "npc".to_string() } else if *k == HUMAN { "human".to_string() } else { "tm".to_string() })).or_default();
        e.0 += v.0;
        e.1 += v.1;
    }
}

#[test]
#[ignore = "manual: fight diagnosis, prints ENG/HIT/DEATH/TURN/RUN lines"]
fn diagnose_fights() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let levels = env("LEVELS", "rm05:1");
    let seeds: u64 = env("SEEDS", "2").parse().unwrap();
    let team: usize = env("TEAM", "3").parse().unwrap();
    let secs: f32 = env("SECS", "180").parse().unwrap();
    let skill = Skill::named(&env("SKILL", "normal")).unwrap();
    let mut totals = Totals { shots: HashMap::new(), width: HashMap::new(), off: HashMap::new() };
    // CLEAR: fire only along a clear line; GATE: only with the spread this wide at the target at most;
    // TGUN: the terrorists' spread this many times as wide; SHARP: sharper aim and reaction
    let abl = (env("CLEAR", "0") == "1", env("GATE", "0").parse::<f32>().unwrap(), env("TGUN", "0").parse::<f32>().unwrap(), env("SHARP", "0") == "1");
    let tag = env("TAG", if team == 0 { "solo" } else { "team" });
    for spec in levels.split(',') {
        let (level, spawn) = spec.split_once(':').map_or((spec, 1), |(l, s)| (l, s.parse().unwrap_or(1)));
        for s in 0..seeds {
            run(level, spawn, 5 + s, team, secs, skill, &tag, abl, &mut totals);
        }
    }
    for (k, (shots, hits)) in &totals.shots {
        println!("TOTAL,{k},shots {shots},hits {hits},rate {:.3}", *hits as f32 / (*shots).max(1) as f32);
    }
    for (k, v) in totals.width.iter_mut() {
        println!("WIDTH,{k},n {},p25 {:.1},p50 {:.1},p75 {:.1},p90 {:.1}", v.len(), pct(v, 0.25), pct(v, 0.5), pct(v, 0.75), pct(v, 0.9));
    }
    for (k, v) in totals.off.iter_mut() {
        println!("AIMOFF,{k},n {},p25 {:.1},p50 {:.1},p75 {:.1},p90 {:.1}", v.len(), pct(v, 0.25), pct(v, 0.5), pct(v, 0.75), pct(v, 0.9));
    }
}

/// Whether terrorists' bullets hit a player through walls a player's bullet would stop at: each
/// terrorist fires at a player put at every spawn and on a lattice round it, and a hit with a
/// face of the level between (`world.shot_hit`) is counted. `LEVELS` names the levels, `STEP`
/// the lattice's spacing (default 150), `REACH` how far from a terrorist it goes (default 1200).
#[test]
#[ignore = "manual: terrorists' hits through walls, prints THRU lines and a total"]
fn terrorist_hits_through_walls() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let step: f32 = env("STEP", "150").parse().unwrap();
    let reach: f32 = env("REACH", "1200").parse().unwrap();
    for spec in env("LEVELS", "rm05").split(',') {
        let level = spec.split_once(':').map_or(spec, |(l, _)| l);
        let Some((mut sim, spawns, _)) = build(level) else { println!("THRUALL,{level},skipped"); continue };
        let params = *sim.world.params();
        let mut spots: Vec<V3> = spawns.clone();
        let eyes: Vec<(usize, V3)> = sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.is_some())
            .map(|(i, n)| (i, [n.pos[0], n.floor + params.eye_height, n.pos[2]])).collect();
        for (_, e) in &eyes {
            let mut x = -reach;
            while x <= reach {
                let mut z = -reach;
                while z <= reach {
                    spots.push([e[0] + x, e[1], e[2] + z]);
                    z += step;
                }
                x += step;
            }
        }
        let (mut shots, mut hits, mut through) = (0u32, 0u32, 0u32);
        let mut by_material: HashMap<String, u32> = HashMap::new();
        let mut printed = 0;
        for p in spots {
            let Some(floor) = sim.world.ground_at(p[0], p[2], p[1] + 100.0).filter(|f| (f - p[1]).abs() < 400.0) else { continue };
            let feet = [p[0], floor, p[2]];
            sim.players[HUMAN].player = Player::new(feet);
            sim.players[HUMAN].current_room = sim.level.rooms.locate([feet[0], feet[1] + 50.0, feet[2]], None);
            for &(i, eye) in &eyes {
                if sim.npcs[i].health.is_dead() || dist3(eye, feet) > reach {
                    continue;
                }
                for up in [0.3f32, 0.65] {
                    let aim = [feet[0], feet[1] + up * params.body_height(false), feet[2]];
                    let d = dist3(eye, aim);
                    let dir = sub(aim, eye).map(|c| c / d);
                    sim.players[HUMAN].hp = 100.0;
                    sim.players[HUMAN].respawn_at = None;
                    let mut ev = Vec::new();
                    sim.bullet(eye, dir, Shooter::Character(i), &mut ev);
                    shots += 1;
                    if sim.players[HUMAN].hp < 100.0 {
                        hits += 1;
                        if let Some(w) = sim.world.shot_hit(eye, dir, d).filter(|h| h.dist < d - 60.0) {
                            through += 1;
                            *by_material.entry(format!("{:?}/room {:?}", w.material, w.room)).or_default() += 1;
                            if printed < 12 {
                                printed += 1;
                                println!("THRU,{level},npc {i},eye {:.0},{:.0},{:.0},player {:.0},{:.0},{:.0},dist {d:.0},wall at {:.0},{:?},room {:?}", eye[0], eye[1], eye[2], feet[0], feet[1], feet[2], w.dist, w.material, w.room);
                            }
                        }
                    }
                }
            }
        }
        let mut mats: Vec<_> = by_material.into_iter().collect();
        mats.sort_by(|a, b| b.1.cmp(&a.1));
        println!("THRUALL,{level},shots {shots},hits {hits},through_wall {through},{:?}", &mats[..mats.len().min(6)]);
    }
}

/// Where on a level the room-limited sight test lets a line through that a bullet would not get
/// along: eye spots on a lattice round `AT` (feet, x,y,z) toward the point `TO`, `REACH` out and
/// `STEP` apart. `SIGHT=0` leaves the bullet rule of sight (`Sim::bullet_sight`) off.
#[test]
#[ignore = "manual: where the room-limited sight test and a bullet disagree"]
fn sight_against_bullet() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let level = env("LEVEL", "cl01");
    let pt = |v: String| -> V3 {
        let n: Vec<f32> = v.split(',').map(|x| x.parse().unwrap()).collect();
        [n[0], n[1], n[2]]
    };
    let at = pt(env("AT", "23960.7,32667.7,34245.4"));
    let to = pt(env("TO", "25646,33742,33314"));
    let reach: f32 = env("REACH", "2500").parse().unwrap();
    let step: f32 = env("STEP", "80").parse().unwrap();
    let Some((mut sim, _, _)) = build(&level) else { println!("skipped"); return };
    // `SIGHT=0` plays the sight without the bullet rule, as it was
    sim.bullet_sight = env("SIGHT", "1") == "1";
    let (mut n, mut leaks) = (0, 0);
    let mut x = -reach;
    while x <= reach {
        let mut z = -reach;
        while z <= reach {
            let p = [at[0] + x, at[1], at[2] + z];
            if let Some(f) = sim.world.ground_at(p[0], p[2], p[1] + 100.0).filter(|f| (f - at[1]).abs() < 150.0) {
                let eye = [p[0], f + 165.0, p[2]];
                let d = dist3(eye, to);
                if d < 3500.0 && d > 100.0 {
                    n += 1;
                    let (legacy, bullet) = (sim.bot_sight_reach(eye, to), sim.shot_reach(eye, to));
                    if legacy >= d - 30.0 && bullet < d - 30.0 {
                        leaks += 1;
                        if leaks <= 8 {
                            let dir = sub(to, eye).map(|c| c / d);
                            let stop = sim.world.shot_hit(eye, dir, d).map(|h| (h.material, h.room));
                            println!("LEAK eye {:.0},{:.0},{:.0} dist {d:.0} bullet stops at {bullet:.0} on {stop:?}", eye[0], eye[1], eye[2]);
                        }
                    }
                }
            }
            z += step;
        }
        x += step;
    }
    println!("SIGHTVS {level} rule {} spots {n} leaks {leaks}", sim.bullet_sight);
}

/// A mission played in watch mode for `SECS` seconds (default 30) with the sight rule as `SIGHT` says (`1`, the default, or
/// `0`), and what the squad's bullets did: how many were fired, how many stopped within `NEAR` units (default 600) of the
/// eye at a face, and how many struck a terrorist. `MISSION` names the file (default MP_BT05_THT.THT), `SEED` the seed.
#[test]
#[ignore = "manual: the squad's shots into props in a watch run"]
fn watch_shots_into_props() {
    use crate::eventlog::Actor;
    use crate::sim::fightlog::FightEvent;
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let (file, secs, near): (String, f32, f32) = (env("MISSION", "MP_BT05_THT.THT"), env("SECS", "30").parse().unwrap(), env("NEAR", "600").parse().unwrap());
    let (seed, sight): (u64, bool) = (env("SEED", "1").parse().unwrap(), env("SIGHT", "1") == "1");
    let m = crate::score::Mission { label: file.clone(), file: file.into() };
    let Ok(mut game) = crate::score::mission_game_with(&m, seed, crate::score::Ai::Elite, crate::score::elite_switches("", false).unwrap_or_default()) else { println!("skipped"); return };
    game.sim.bullet_sight = sight;
    // `PLACE` names a file of lines `p3 x y z` and `n10 x y z` (a roster's places), to put those men and terrorists there
    if let Ok(text) = std::fs::read_to_string(env("PLACE", "")) {
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let (Some(kind), Ok(k)) = (w.first().and_then(|w| w.chars().next()), w.first().map_or("", |w| &w[1..]).parse::<usize>()) else { continue };
            let nums: Vec<f32> = w.iter().skip(1).filter_map(|v| v.parse().ok()).collect();
            let &[x, y, z] = &nums[..] else { continue };
            let at = [x, y, z];
            match kind {
                'p' if k < game.sim.players.len() && game.sim.players[k].active => game.sim.players[k].player = Player::new(at),
                'n' if k < game.sim.npcs.len() => (game.sim.npcs[k].pos, game.sim.npcs[k].floor) = (at, at[1]),
                _ => {}
            }
        }
    }
    let me = game.slot;
    assert!(game.squad.observe(&mut game.sim, me).is_some(), "watch mode starts");
    let played = crate::score::play_watched(game, secs, true, &mut |_, _| {});
    let (mut shots, mut short, mut hits, mut kills) = (0, 0, 0, 0);
    for e in &played.log.events {
        match e {
            FightEvent::Shot { shooter: Actor::Player(_), eye, line, .. } => {
                shots += 1;
                if line.as_ref().and_then(|l| l.end).is_some_and(|end| dist3(*eye, end) < near) {
                    short += 1;
                }
            }
            FightEvent::Hit { shooter: Actor::Player(_), victim: Actor::Npc(_), result, .. } => {
                hits += 1;
                kills += (result == "Killed") as u32;
            }
            _ => {}
        }
    }
    println!("WATCH sight {sight} seed {seed} {secs}s: outcome {}, squad shots {shots}, stopped within {near} of the eye {short}, hits on terrorists {hits}, kills {kills}, operatives dead {}", played.outcome, played.deaths.len());
}
