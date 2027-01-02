//! A grenade thrown at a spot, an order of the launcher's plan (`Step::ThrowAt`): at its point the man of the team who
//! carries one and throws best walks up, takes it out and throws it as `lob` found it flies, a shut door near the
//! point opened for it. A frag that would hurt a man of Rainbow, or a hostage the team sees or leads, is held while
//! that is so. Whatever keeps it from being thrown is waited on for a while, and then the team goes on

use super::*;
use crate::collision::CollisionWorld;
use crate::sim::lob::{self, Lob};

/// A throw at a spot is in reach when it goes off within this of it: 1.5 m
pub const IN_REACH: f32 = 150.0;

/// A throw from `eye`, flown as the game throws by hand, that goes off within `IN_REACH` of `spot`, with the doors
/// `near` (door, how far it stands open) each tried open when it cannot be made as they stand, and the door it needs
/// open. The world's doors are as before on return
pub fn solve_spot(world: &mut CollisionWorld, near: &[(usize, f32)], eye: V3, spot: V3, fuse: f32, crouched: bool) -> Option<(Lob, Option<usize>)> {
    let made = |world: &CollisionWorld| lob::solve_original(world, eye, spot, fuse, crouched).filter(|l| l.miss <= IN_REACH);
    if let Some(lob) = made(world) {
        return Some((lob, None));
    }
    for &(door, open) in near {
        world.set_door_open(door, 1.0);
        let lob = made(world);
        world.set_door_open(door, open);
        if let Some(lob) = lob {
            return Some((lob, Some(door)));
        }
    }
    None
}

/// How long between two looks at what keeps a throw from being made
const RETRY: f32 = 1.0;
/// How long of that, in all, before the team goes on without it
const GIVE_UP: f32 = 10.0;
/// The longest the step takes, whatever happens in it
const LONGEST: f32 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Walk,
    Open(usize),
    Equip,
    Charge,
    Swing,
    Stow,
    /// The gun is back: the grenade is waited for
    After,
}

/// The throw as it goes
#[derive(Clone, Debug, Default)]
pub(super) struct Throwing {
    phase: Phase,
    /// When the phase began
    since: f32,
    thrower: Option<usize>,
    lob: Option<Lob>,
    looked: f32,
    /// How long it has been waited on what keeps it from being thrown
    waited: f32,
}

impl Throwing {
    fn turn(&mut self, phase: Phase, now: f32) {
        (self.phase, self.since) = (phase, now);
    }
}

fn fuse_of(kind: Grenade) -> f32 {
    match kind {
        Grenade::Flashbang => grenade::ORIGINAL_FLASH_FUSE,
        Grenade::FragGrenade => grenade::ORIGINAL_FRAG_FUSE,
    }
}

/// Whether the step from `a` to `b` passes within `reach` of the man standing `height` high at `feet`
fn strikes(a: V3, b: V3, feet: V3, height: f32, reach: f32) -> bool {
    let (step, to) = ([b[0] - a[0], b[2] - a[2]], [feet[0] - a[0], feet[2] - a[2]]);
    let long = step[0] * step[0] + step[1] * step[1];
    let t = if long > 0.0 { ((to[0] * step[0] + to[1] * step[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    let y = a[1] + (b[1] - a[1]) * t;
    (to[0] - step[0] * t).hypot(to[1] - step[1] * t) < reach && y >= feet[1] && y <= feet[1] + height
}

/// The man of Rainbow ahead of `thrower` that the grenade thrown as `lob` would strike on its way
fn in_the_way(sim: &Sim, kind: Grenade, thrower: usize, lob: &Lob) -> Option<usize> {
    let mut path = Vec::new();
    lob::flight_original_traced(&sim.world, lob.from, lob.dir, lob.charge, fuse_of(kind), sim.players[thrower].player.crouched, &mut |p| path.push(p));
    let reach = crate::sim::sweep::RADIUS + grenade::RADIUS;
    (0..sim.players.len()).find(|&i| {
        let man = &sim.players[i].player;
        let ahead = (man.pos[0] - lob.from[0]) * lob.dir[0] + (man.pos[2] - lob.from[2]) * lob.dir[2] > 0.0;
        i != thrower && sim.players[i].active && alive(sim, i) && ahead && path.windows(2).any(|w| strikes(w[0], w[1], man.pos, sim.world.params().body_height(man.crouched), reach))
    })
}

/// Why a grenade must not leave `thrower`'s hand as `lob` throws it: a man of Rainbow stands in its way; or, a frag,
/// where it may burst, thrown true or as far off as his spread goes to each side, it would hurt a man of Rainbow, or a
/// hostage the team sees or leads
pub(super) fn barred(sim: &Sim, kind: Grenade, thrower: usize, up: &[usize], lob: &Lob) -> Option<String> {
    let blast = (kind == Grenade::FragGrenade).then(|| harmed(sim, kind, thrower, up, lob)).flatten();
    blast.or_else(|| in_the_way(sim, kind, thrower, lob).map(|i| format!("slot {i} is in the way of it")))
}

/// Whom a frag thrown so would hurt where it bursts
fn harmed(sim: &Sim, kind: Grenade, thrower: usize, up: &[usize], lob: &Lob) -> Option<String> {
    let p = &sim.players[thrower];
    let wide = p.aim.throw([0.0; 3]).0.atan();
    let quarter = std::f32::consts::FRAC_PI_2;
    let ways = std::iter::once(lob.dir).chain((0..4).map(|k| crate::sim::deflect(lob.dir, wide, k as f32 * quarter)));
    let bursts: Vec<V3> = ways.map(|d| lob::flight_original(&sim.world, lob.from, d, lob.charge, fuse_of(kind), p.player.crouched).0).collect();
    let frag = crate::equipment::GrenadeDef::frag();
    let man = bursts.iter().find_map(|&b| (0..sim.players.len()).find(|&i| sim.players[i].active && alive(sim, i) && sim.frag_endangers(frag.class_name(), b, thrower, i, sim.players[i].player.pos)));
    if let Some(i) = man {
        return Some(format!("it would hurt slot {i} where it bursts"));
    }
    let chest = sim.world.params().body_height(false) * 0.5;
    let hostage = sim.rules.as_ref()?.hostages.iter().any(|h| {
        let Some(n) = sim.npcs.get(h.npc).filter(|n| !n.health.is_dead()) else { return false };
        let body = [n.pos[0], n.floor + chest, n.pos[2]];
        let known = match h.care {
            crate::sim::rules::Care::Out => return false,
            // Whoever of Rainbow leads it, the player too
            crate::sim::rules::Care::Following(_) => true,
            _ => up.iter().any(|&m| {
                let eye = sim.eye(m);
                sim.man_in_sight(m, eye, body, None, grenade::RADIUS)
            }),
        };
        known && bursts.iter().any(|&b| sim.frag_would_reach(b, crate::sim::Actor::Npc(h.npc), body))
    });
    hostage.then(|| "a hostage is in or near the blast".to_string())
}

/// The doors by `point` a throw may have to open first
pub fn doors_to_open(sim: &Sim, point: V3) -> Vec<(usize, f32)> {
    sim.doors.iter().zip(&sim.door_states).enumerate()
        .filter(|(i, (d, s))| !s.gone && s.open < 0.9 && !sim.gadgets.locked.contains(i) && step_reaches(d.center(0.0), point).is_some())
        .map(|(i, (_, s))| (i, s.open))
        .collect()
}

/// The throw from where `thrower` stands, and the shut door near `point` it needs open
fn find(sim: &mut Sim, thrower: usize, point: V3, spot: V3, kind: Grenade) -> Option<(Lob, Option<usize>)> {
    let near = doors_to_open(sim, point);
    let (eye, crouched) = (sim.eye(thrower), sim.players[thrower].player.crouched);
    solve_spot(&mut sim.world, &near, eye, spot, fuse_of(kind), crouched)
}

impl Squad {
    pub(super) fn throw_spot(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, kind: Grenade, at: V3, spot: V3) -> Flow {
        let now = sim.time;
        let label = if kind == Grenade::Flashbang { "flashbang" } else { "frag grenade" };
        let step = Extra::Throw { grenade: kind, at, spot }.step();
        let done = || Flow::Done("done", format!("a {label} went off"));
        let given_up = |why: &str| Flow::Done("skipped", format!("the {label} was not thrown: {why}"));
        self.hold_here(sim, up, Some(spot));
        let mut t = std::mem::take(&mut r.throwing);
        // The grenade is out of the hand: the step is over once it has gone off
        if let (Some(released), Some(thrower)) = (r.released, t.thrower) {
            let live = sim.thrown.iter().any(|g| g.owner == thrower);
            if (!live && (t.phase == Phase::After || !alive(sim, thrower))) || now > released + BANG_LIMIT {
                return done();
            }
        } else if now - r.began > LONGEST {
            return given_up("it took too long");
        } else if let Some(gone) = t.thrower.filter(|&s| !alive(sim, s) || !up.contains(&s)) {
            // Fallen, taken over or moved to another team: another man who carries one does it
            sim.disarm_entry(&[gone], &[]);
            t = Throwing { waited: t.waited, ..Throwing::default() };
            (r.swung, r.winding) = (false, None);
        }
        // Why it cannot be thrown now
        let mut stuck: Option<String> = None;
        if t.thrower.is_none() {
            t.thrower = ablest(sim, Need::Grenade(kind).carriers(sim, up), |p| p.grenades_skill);
            t.since = now;
            if t.thrower.is_none() && now - t.looked >= RETRY {
                t.looked = now;
                stuck = Some(format!("no one carries a {label}"));
            }
        }
        if let Some(thrower) = t.thrower {
            let p = &sim.players[thrower];
            let feet = p.player.pos;
            let stand = floor_of(sim, at).unwrap_or(at);
            let (yaw, pitch) = t.lob.map_or_else(|| (yaw_of(sub(spot, sim.eye(thrower))), 0.0), |l| (yaw_of(l.dir), crate::net::bot::pitch_of(l.dir)));
            let mut script = Script { slot: thrower, yaw, pitch, grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false };
            let press = now - r.pressed_at >= 0.3 && p.throw.is_none() && p.reload_until.is_none();
            match t.phase {
                Phase::Walk => {
                    self.spots.push(Spot { slot: thrower, at: stand, face: spot, pitch: false });
                    // A grenade still in hand is put away until there is a throw for it
                    if p.equipped_grenade && press {
                        r.pressed_at = now;
                        script.gun = true;
                        self.scripts.push(script);
                    }
                    let there = flat(feet, stand) <= SPOT_ARRIVE + 8.0 || now - t.since > STACK_LIMIT;
                    if there && now - t.looked >= RETRY {
                        t.looked = now;
                        t.lob = None;
                        match find(sim, thrower, at, spot, kind) {
                            None => stuck = Some("no throw from here comes near the spot".to_string()),
                            Some((_, Some(door))) => {
                                self.say(sim, "info", &step, format!("door {} is opened for the {label}", sim.doors[door].name));
                                t.turn(Phase::Open(door), now);
                            }
                            Some((lob, None)) => match barred(sim, kind, thrower, up, &lob) {
                                Some(why) => stuck = Some(why),
                                None => {
                                    t.lob = Some(lob);
                                    t.turn(Phase::Equip, now);
                                }
                            },
                        }
                    }
                }
                Phase::Open(door) => {
                    if sim.door_states[door].open >= 0.9 {
                        t.turn(Phase::Walk, now);
                    } else if now - t.since > 2.0 * OPEN_LIMIT {
                        return given_up("the door stayed shut");
                    } else if now - t.since > OPEN_LIMIT {
                        sim.team_open(door, thrower);
                    } else if !sim.door_states[door].opening && walks_to_door(sim, thrower, door) {
                        self.press_door(sim, thrower, door);
                    } else if !sim.door_states[door].opening {
                        let c = sim.doors[door].center(0.0);
                        self.spots.push(Spot { slot: thrower, at: [c[0], stand[1], c[2]], face: c, pitch: false });
                    } else if sim.double_doors {
                        self.back_off_leaf(sim, thrower, door);
                    }
                }
                Phase::After => {}
                Phase::Equip | Phase::Charge | Phase::Swing | Phase::Stow => {
                    self.spots.push(Spot { slot: thrower, at: feet, face: spot, pitch: false });
                    sim.players[thrower].throw_from_eye = true;
                    let p = &sim.players[thrower];
                    let in_hand = p.equipped_grenade && holding_kind(p, kind);
                    let why = t.lob.filter(|_| r.released.is_none() && p.throw.is_none() && in_hand).and_then(|l| barred(sim, kind, thrower, up, &l));
                    if let Some(why) = why {
                        sim.disarm_entry(&[thrower], &[]);
                        stuck = Some(why);
                        t.turn(Phase::Walk, now);
                    } else {
                        match t.phase {
                            Phase::Equip => {
                                if in_hand && p.throw.is_none() {
                                    t.turn(Phase::Charge, now);
                                    script.fire = true;
                                } else if now - t.since > EQUIP_LIMIT {
                                    return given_up("it could not be taken out");
                                } else if press {
                                    script.grenade = true;
                                    r.pressed_at = now;
                                }
                            }
                            Phase::Charge => {
                                let held = p.charge_from.map_or(0.0, |from| now - from);
                                if p.throw.is_some() {
                                    r.swung = true;
                                    t.turn(Phase::Swing, now);
                                } else if p.charge_from.is_none() || held + crate::sim::squad::TICK < t.lob.map_or(0.0, |l| l.charge) * grenade::CHARGE_SECONDS {
                                    script.fire = true;
                                    if now - t.since > EQUIP_LIMIT {
                                        return given_up("it was not wound up");
                                    }
                                }
                            }
                            Phase::Swing => {
                                r.swung |= p.throw.is_some();
                                if r.swung && p.throw.is_none() {
                                    if r.released.is_some() {
                                        t.turn(Phase::Stow, now);
                                    } else {
                                        // Cut off before it left the hand: thrown again
                                        sim.disarm_entry(&[thrower], &[]);
                                        r.swung = false;
                                        stuck = Some("the swing was cut off".to_string());
                                        t.turn(Phase::Walk, now);
                                    }
                                } else if now - t.since > SWING_LIMIT {
                                    return given_up("the swing did not come");
                                }
                            }
                            _ => {
                                if !p.equipped_grenade || now - t.since > SWING_LIMIT {
                                    t.turn(Phase::After, now);
                                } else if press {
                                    script.gun = true;
                                    r.pressed_at = now;
                                }
                            }
                        }
                        if r.released.is_none() && sim.players[thrower].throw.is_some_and(|x| x.thrown) {
                            r.released = Some(now);
                            let (off, charge) = t.lob.map_or((0.0, 0.0), |l| (dist3(l.lands, spot), l.charge));
                            self.say(sim, "info", &step, format!("slot {thrower} threw a {label} at the spot: {:.0}% power, to go off {off:.0} from it", charge * 100.0));
                        }
                        self.scripts.push(script);
                    }
                }
            }
        }
        if let Some(why) = stuck {
            t.waited += RETRY;
            if t.waited >= GIVE_UP {
                if let Some(slot) = t.thrower {
                    sim.disarm_entry(&[slot], &[]);
                }
                return given_up(&why);
            }
        }
        let armed = matches!(t.phase, Phase::Equip | Phase::Charge | Phase::Swing);
        r.winding = t.thrower.filter(|&s| r.released.is_none() && (armed || sim.players[s].equipped_grenade));
        r.throwing = t;
        Flow::Running
    }
}
