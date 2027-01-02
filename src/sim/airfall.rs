//! A fall from high, for every man alike: the player's, the AI's operatives, terrorists and hostages. Over a drop of
//! more than `FALL_AIRBORNE` he is in the air: nothing steers him, and as he comes within `FALL_LAND` of the floor the
//! speed he lands at hurts him (`Rules::falls_hurt`). A shorter drop is the mover's own and never hurts.

use super::*;
use crate::collision::{Player, FALL_PROBE, FALL_REFUSE, HAIR};
use crate::gfcm::Effect;
use crate::motion::rate;

/// What a body in the air gains a second of speed downward
const AIR_GRAVITY: f32 = 980.0;
/// The share of the speed of the tick he becomes airborne that he keeps
const START_SHARE: f32 = 0.5;
/// What is left of his speed upward in a tick that does not move him
const STUCK_SPEED: f32 = 0.1;
/// How far short of his way across a tick must end for a wall to have been met: a float's slack
const SHORT: f32 = 0.001;
/// Over this speed that counts he is dead
const DEADLY: f32 = 1600.0;
/// Under these speeds that count the stun of a fall is of level 0, 1 and 2; from the last it is 3
const STUN_UNDER: [f32; 3] = [200.0, 500.0, 1000.0];
/// Over this speed that counts he has a wound
const WOUND_OVER: f32 = 1000.0;
/// The drop a fall of which lands at `WOUND_OVER`: from any more a man is wounded
pub(super) const WOUNDING_DROP: f32 = WOUND_OVER * WOUND_OVER / (2.0 * AIR_GRAVITY);
/// And one more for each whole `WOUND_EACH` over this
const MORE_FROM: f32 = 1100.0;
const WOUND_EACH: f32 = 100.0;
/// Stamina over which the speed counts less, and by how much in all
const STAMINA_OVER: [(i32, f32); 2] = [(90, 0.95), (95, 0.90)];
/// A tired man's speed counts more
const TIRED_SPEED: f32 = 1.05;
/// Each wound he has adds this share
const PER_WOUND: f32 = 0.1;
/// The load's share: the loads it is reckoned from, and how much it is at its most
const LOAD_TURN: u32 = 136;
const LOAD_LIGHT: (f32, f32) = (40.0, 95.0);
const LOAD_HEAVY: (f32, f32) = (240.0, 105.0);
const LOAD_SHARE: f32 = 0.25;
/// The least and most of the roll the speed is multiplied by
const ROLL: (f32, f32) = (0.9, 1.1);
/// The floor's materials that soften a landing: water takes speed off, the others take a share
pub(super) const WATER: u32 = 9;
const SOFT: [u32; 3] = [5, 6, 7];
const WATER_OFF: f32 = 500.0;
const SOFT_SHARE: f32 = 0.9;
/// The motion of a man in the air, and the one he lands with
pub const FALL_MOTIONS: [&str; 2] = ["tmf_cyc", "fall_sft"];
/// The frames a motion blends in over
const BLEND_FRAMES: f32 = 5.0;

/// Who falls, for the speed that counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faller {
    Operative,
    Terrorist,
    Hostage,
}

impl Faller {
    fn share(self) -> f32 {
        match self {
            Faller::Operative => 1.0,
            Faller::Terrorist => 1.25,
            Faller::Hostage => 1.4,
        }
    }
}

/// What the speed that counts is made of, besides the speed down
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub who: Faller,
    pub stamina: i32,
    pub fatigued: bool,
    pub wounds: u8,
    pub load: u32,
    /// From 0 to 1, which picks the roll
    pub roll: f32,
    /// The material of the floor under him
    pub ground: Option<u32>,
}

/// The speed that counts for a man who lands going down at `down`
pub fn speed_that_counts(down: f32, m: &Landing) -> f32 {
    let stamina = STAMINA_OVER.iter().rev().find(|(over, _)| m.stamina > *over).map_or(1.0, |s| s.1);
    let tired = if m.fatigued { TIRED_SPEED } else { 1.0 };
    let load = m.load as f32;
    let load = if m.load < LOAD_TURN {
        1.0 - LOAD_SHARE * (1.0 - (load - LOAD_LIGHT.0) / LOAD_LIGHT.1)
    } else {
        1.0 + LOAD_SHARE * (1.0 - (LOAD_HEAVY.0 - load) / LOAD_HEAVY.1)
    };
    let roll = ROLL.0 + (ROLL.1 - ROLL.0) * m.roll;
    let v = down.abs() * stamina * tired * m.who.share() * (1.0 + PER_WOUND * f32::from(m.wounds)) * load * roll;
    match m.ground {
        Some(WATER) => v - WATER_OFF,
        Some(g) if SOFT.contains(&g) => v * SOFT_SHARE,
        _ => v,
    }
}

/// What a landing does
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Harm {
    Dead,
    /// The level of the stun, and how many wounds to the legs
    Hurt { stun: u8, wounds: u32 },
}

pub fn harm_of(v: f32) -> Harm {
    if v > DEADLY {
        return Harm::Dead;
    }
    let stun = STUN_UNDER.iter().position(|&under| v < under).unwrap_or(STUN_UNDER.len()) as u8;
    // Whole hundreds, counted toward none
    let wounds = ((v as i32 - MORE_FROM as i32) / WOUND_EACH as i32 + i32::from(v > WOUND_OVER)).max(0) as u32;
    Harm::Hurt { stun, wounds }
}

/// Where a man in a fall, or about to start one, looks for his floor
pub struct FallProbe<'a> {
    pub world: &'a crate::collision::CollisionWorld,
    pub sht: Option<&'a crate::sht::Sht>,
    /// The area of the level's graph he is followed in
    pub area: Option<(usize, usize)>,
    pub link_floor: bool,
}

impl FallProbe<'_> {
    /// The floor a man who was at `from` has at `(x, z)`, and the area he is in there; None where the move is refused.
    /// With the level's graph, his own area's floor, else one of his room's (`Sht::mover_floor`); an object raises a floor
    /// of his own area and stands in for none. Without it, `CollisionWorld::fall_floor`.
    pub fn floor(&self, from: V3, x: f32, z: f32) -> Option<(f32, Option<(usize, usize)>)> {
        let (Some(sht), Some(area)) = (self.sht, self.area) else {
            return self.world.fall_floor(x, z, from[1]).map(|y| (y, self.area));
        };
        let (area, floor, own) = sht.mover_floor_own(area, from, [x, from[1], z], self.link_floor)?;
        let over = self.world.carried_floor(x, z, from[1] + FALL_PROBE).filter(|_| own);
        let floor = over.map_or(floor, |over| over.max(floor));
        (floor < from[1] + FALL_REFUSE).then_some((floor, Some(area)))
    }

    /// The highest floor within reach (no more than `FALL_AIRBORNE` under `from`) that the graph has a seam's width to a
    /// side of `(x, z)`. Stairs' floor lists have gaps a unit or two wide, over another floor of the same room: a
    /// defect of the data, mended where a fall would start. None without the graph.
    pub fn floor_beside(&self, from: V3, x: f32, z: f32) -> Option<f32> {
        self.sht.and(self.area)?;
        [[HAIR, 0.0], [-HAIR, 0.0], [0.0, HAIR], [0.0, -HAIR]].iter()
            .filter_map(|side| self.floor(from, x + side[0], z + side[1]))
            .map(|(floor, _)| floor)
            .filter(|floor| from[1] - floor <= FALL_AIRBORNE)
            .reduce(f32::max)
    }
}

/// What a tick in the air came to
pub enum AirStep {
    Flying,
    /// At this speed downward
    Landed(f32),
    /// No floor where he would go, and none far enough under him where he is: the fall is over, and hurts nobody
    Refused,
}

/// One tick of a body in the air: `vel` gains the fall's speed and moves him, walls stop his way across. He lands once
/// within `FALL_LAND` of the floor. A move to where he has no floor (`FallProbe::floor`) is not made: he goes on
/// straight down, or the fall is over where he has little under him and no way down yet.
pub fn air_step(probe: &mut FallProbe, body: &mut Player, vel: &mut V3, radius: f32, dt: f32) -> AirStep {
    vel[1] -= AIR_GRAVITY * dt;
    let before = body.pos;
    let across = [vel[0] * dt, vel[2] * dt];
    let mut refused = false;
    probe.world.move_air(body, across, radius);
    let (floor, area) = if let Some(found) = probe.floor(before, body.pos[0], body.pos[2]) {
        // A wall met stops him across. A push off it shows as ending short of where he was going
        let short = [before[0] + across[0] - body.pos[0], before[2] + across[1] - body.pos[2]];
        if short[0].hypot(short[1]) > SHORT {
            (vel[0], vel[2]) = (0.0, 0.0);
        }
        found
    } else {
        // The move across is not made. With far to go, or already on his way down, he goes on straight down where he was
        body.pos = before;
        refused = true;
        (vel[0], vel[2]) = (0.0, 0.0);
        let falling = vel[1] < -AIR_GRAVITY * dt;
        match probe.floor(before, before[0], before[2]) {
            Some(found) if falling || before[1] - found.0 > FALL_AIRBORNE => found,
            _ => {
                *vel = [0.0; 3];
                return AirStep::Refused;
            }
        }
    };
    probe.area = area;
    body.pos[1] += vel[1] * dt;
    // Where the move was refused he lands only on the floor itself: a walk from over it would be pushed where it may not
    // go and refused the same, tick after tick, and he would hang there
    let within = if refused { 0.0 } else { FALL_LAND };
    if body.pos[1] - floor >= within {
        if body.pos == before {
            *vel = [0.0, STUCK_SPEED, 0.0];
        }
        return AirStep::Flying;
    }
    body.pos[1] = body.pos[1].max(floor);
    AirStep::Landed(-vel[1])
}

/// The fall a man is in
#[derive(Clone, Copy, Debug)]
pub struct Air {
    pub vel: V3,
    /// When he left the ground
    pub since: f32,
    /// Where his feet were then, for the log
    pub from: V3,
}

/// What a man's falls leave him with
#[derive(Clone, Copy, Debug, Default)]
pub struct Plunge {
    pub air: Option<Air>,
    /// When he last landed from one, and till when its motion holds him
    pub landed: Option<(f32, f32)>,
    /// A character's way down to the floor after it landed: its speed (a player's man has his mover's)
    pub settle: Option<f32>,
    /// He has stood on a floor since he was put into the level: only then does a drop under him start a fall
    pub stood: bool,
    /// A player's man on a level with its graph: the area he is followed in, and where his feet were then. A character
    /// keeps its own (`WalkRooms`).
    pub followed: Option<((usize, usize), V3)>,
}

impl Plunge {
    /// Whether he is in the air or still landing: he does nothing else
    pub fn holds(&self, now: f32) -> bool {
        self.air.is_some() || self.landed.is_some_and(|(_, until)| now < until)
    }

    /// The motion his fall plays at `now`, and its frame, which the looping one of the air runs on past its end
    pub fn motion(&self, now: f32, clock: bool) -> Option<(&'static str, f32)> {
        if let Some(air) = self.air {
            return Some((FALL_MOTIONS[0], (now - air.since) * rate(clock)));
        }
        let (at, until) = self.landed?;
        (now < until).then(|| (FALL_MOTIONS[1], (now - at) * rate(clock)))
    }
}

/// How long the landing of a motion of `frames` frames holds a man: to its end less two blends
pub fn landing_seconds(frames: f32, clock: bool) -> f32 {
    (frames - 2.0 * BLEND_FRAMES).max(0.0) / rate(clock)
}

impl Sim {
    /// Whether character `i` is in a fall or landing from one
    pub(crate) fn npc_falling(&self, i: usize) -> bool {
        self.npcs.get(i).is_some_and(|n| n.plunge.holds(self.time))
    }

    /// The falls under way go on by a tick, for every man, before anyone moves
    pub(crate) fn plunges_tick(&mut self, dt: f32, ev: &mut Vec<Event>) {
        if !self.falls_hurt {
            return;
        }
        for slot in 0..self.players.len() {
            if !self.players[slot].active || self.players[slot].plunge.air.is_none() {
                continue;
            }
            self.use_rooms_of(slot);
            let p = &mut self.players[slot];
            let Some(mut air) = p.plunge.air else { continue };
            let before = p.player.pos;
            let radius = self.world.params().radius;
            let mut probe = FallProbe { world: &self.world, sht: self.sht.as_ref(), area: p.plunge.followed.map(|f| f.0), link_floor: self.link_floor };
            let landed = air_step(&mut probe, &mut p.player, &mut air.vel, radius, dt);
            p.plunge.followed = probe.area.map(|area| (area, p.player.pos));
            p.plunge.air = matches!(landed, AirStep::Flying).then_some(air);
            p.player.on_ground = false;
            // What is left to the floor is the mover's own settling, from rest
            p.player.vel_y = 0.0;
            if let AirStep::Landed(down) = landed {
                self.land(Actor::Player(slot), down, air.from, before, ev);
            }
        }
        for i in 0..self.npcs.len() {
            let Some(mut air) = self.npcs[i].plunge.air else { continue };
            let n = &mut self.npcs[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let mut body = Player { on_ground: false, ..Player::new(feet) };
            let radius = n.radius();
            let own = Self::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, feet, &mut n.walk_rooms);
            let before = Self::swap_rooms(&mut self.world, &mut self.applied_rooms, own);
            let mut probe = FallProbe { world: &self.world, sht: self.sht.as_ref(), area: n.walk_rooms.area(), link_floor: self.link_floor };
            let landed = air_step(&mut probe, &mut body, &mut air.vel, radius, dt);
            let area = probe.area;
            Self::swap_rooms(&mut self.world, &mut self.applied_rooms, before);
            let n = &mut self.npcs[i];
            n.pos = [body.pos[0], n.pos[1] + body.pos[1] - n.floor, body.pos[2]];
            n.floor = body.pos[1];
            n.walking = false;
            n.plunge.air = matches!(landed, AirStep::Flying).then_some(air);
            // What is left to the floor is the settling of a body not in the air, from rest
            if !matches!(landed, AirStep::Flying) {
                n.plunge.settle = Some(0.0);
            }
            Self::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut n.walk_rooms, feet, body.pos);
            // The area his floor was found in is the one he is in
            n.walk_rooms.followed = area.map(|area| (area, body.pos)).or(n.walk_rooms.followed);
            if let AirStep::Landed(down) = landed {
                self.land(Actor::Npc(i), down, air.from, feet, ev);
            }
        }
        for i in 0..self.npcs.len() {
            self.settle_npc(i, dt);
        }
    }

    /// A character that landed from a fall goes the rest of the way down to the floor, dead or alive
    fn settle_npc(&mut self, i: usize, dt: f32) {
        let n = &mut self.npcs[i];
        let Some(vel_y) = n.plunge.settle else { return };
        let mut body = Player { vel_y, on_ground: false, ..Player::new([n.pos[0], n.floor, n.pos[2]]) };
        let radius = n.radius();
        let own = Self::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, body.pos, &mut n.walk_rooms);
        let before = Self::swap_rooms(&mut self.world, &mut self.applied_rooms, own);
        self.world.step_body(&mut body, [0.0; 2], dt, radius);
        Self::swap_rooms(&mut self.world, &mut self.applied_rooms, before);
        let n = &mut self.npcs[i];
        n.pos[1] += body.pos[1] - n.floor;
        n.floor = body.pos[1];
        n.plunge.settle = (!body.on_ground).then_some(body.vel_y);
    }

    /// Starts the falls: a man who stood, and after this tick's moves has more than `FALL_AIRBORNE` under him. `players`
    /// and `npcs` are where their feet were as the tick began. A character's mover takes him to a lower floor at once, so
    /// he is put back up.
    pub(crate) fn plunges_start(&mut self, players: &[V3], npcs: &[V3], dt: f32) {
        if !self.falls_hurt || dt <= 0.0 {
            return;
        }
        let now = self.time;
        let share = |to: f32, from: f32| START_SHARE * (to - from) / dt;
        for slot in 0..self.players.len().min(players.len()) {
            let p = &self.players[slot];
            if !p.active || p.plunge.air.is_some() {
                continue;
            }
            let at = p.player.pos;
            let from = players[slot];
            // Where he is followed: by the floor he stands on, and in the air by the probe
            if p.ladder.is_some() || p.climbing.is_some() || p.player.on_ground {
                let followed = self.sht.as_ref().map_or(p.plunge.followed, |sht| {
                    // On a climb or a ladder only a link he crosses moves him to another area, as in the original: the floor
                    // under him on the way is not looked at
                    if (p.climbing.is_some() || p.ladder.is_some()) && let Some((area, last)) = p.plunge.followed {
                        return Some((sht.step_area(area, last, at), at));
                    }
                    // Hanging over a gap or past a link's line, the only floor under him is one far below: he stays where
                    // he was followed
                    let far = |area| p.ladder.is_none() && sht.top_floor(area, at[0], at[2]).is_some_and(|y| at[1] - y > FALL_AIRBORNE);
                    sht.follow_area(p.plunge.followed, at).filter(|f| !far(f.0)).or(p.plunge.followed)
                });
                let p = &mut self.players[slot].plunge;
                (p.stood, p.followed) = (true, followed);
                continue;
            }
            if !p.plunge.stood {
                continue;
            }
            // The floors of his own rooms, as his walking has them
            self.use_rooms_of(slot);
            let followed = self.players[slot].plunge.followed;
            let area = followed.map(|f| f.0).or_else(|| self.sht.as_ref().and_then(|sht| sht.area_of(from)));
            let probe = FallProbe { world: &self.world, sht: self.sht.as_ref(), area, link_floor: self.link_floor };
            // The probe goes from where he was last followed in that area: held past a link's line, this tick's start lies
            // beyond it, and a probe from there would cross back into the area he is not in
            let last = followed.map_or(from, |f| [f.1[0], from[1], f.1[2]]);
            let found = probe.floor(last, at[0], at[2]);
            // (from the height his feet were at as the tick began, as for a character: his mover has him a little down already)
            let drops = found.is_some_and(|(floor, _)| from[1] - floor > FALL_AIRBORNE);
            // Over a gap in his floor he stays the man of his area, followed on from where he still had it, and stands on
            // the floor beside it
            let beside = if drops { probe.floor_beside(last, at[0], at[2]) } else { None };
            if let Some(floor) = beside {
                let p = &mut self.players[slot];
                (p.player.pos, p.player.on_ground, p.player.vel_y) = ([at[0], floor, at[2]], true, 0.0);
                p.plunge.followed = area.map(|area| (area, last));
                continue;
            }
            // A move refused leaves him in the area he was in
            self.players[slot].plunge.followed = match found {
                Some((_, found)) => found.map(|area| (area, at)),
                None => area.map(|area| (area, last)),
            };
            if !drops {
                // A drop of just that much sounds as it lands, though it is no fall that hurts
                if self.small_sounds && found.is_some_and(|(floor, _)| from[1] - floor >= FALL_AIRBORNE) {
                    let fall = self.players[slot].drop_fall.get_or_insert(Fall { top: from[1], airborne: false, sounded: false });
                    fall.airborne = true;
                }
                continue;
            }
            let vel = [share(at[0], from[0]), share(at[1], from[1]), share(at[2], from[2])];
            self.players[slot].plunge.air = Some(Air { vel, since: now, from: at });
        }
        for i in 0..self.npcs.len().min(npcs.len()) {
            let n = &self.npcs[i];
            let from = npcs[i];
            if n.plunge.air.is_some() || n.drop.is_some() || n.ladder.is_some() || n.seated || n.health.is_dead() || !n.in_play() {
                continue;
            }
            if from[1] - n.floor <= FALL_AIRBORNE {
                // A drop of just that much sounds, though it is no fall that hurts
                if self.small_sounds && from[1] - n.floor >= FALL_AIRBORNE {
                    self.short_landings.push(i);
                }
                let n = &self.npcs[i];
                let followed = n.walk_rooms.area().map(|area| (area, [n.pos[0], n.floor, n.pos[2]]));
                self.npcs[i].plunge.followed = followed;
                continue;
            }
            // His walk has taken him into the area he ends in, so no link is crossed again
            let here = [n.pos[0], from[1], n.pos[2]];
            let probe = FallProbe { world: &self.world, sht: self.sht.as_ref(), area: n.walk_rooms.area(), link_floor: self.link_floor };
            if !probe.floor(here, n.pos[0], n.pos[2]).is_some_and(|(floor, _)| from[1] - floor > FALL_AIRBORNE) {
                continue;
            }
            // Over a gap in the floor he walked he is put back on it, the man of the area he walked in
            let area = n.plunge.followed.map(|f| f.0).or_else(|| n.walk_rooms.area());
            let beside = FallProbe { area, ..probe }.floor_beside(from, n.pos[0], n.pos[2]);
            if let Some(floor) = beside {
                let n = &mut self.npcs[i];
                n.pos[1] += floor - n.floor;
                n.floor = floor;
                n.walk_rooms.followed = area.map(|area| (area, [n.pos[0], floor, n.pos[2]]));
                continue;
            }
            let vel = [share(n.pos[0], from[0]), 0.0, share(n.pos[2], from[2])];
            let n = &mut self.npcs[i];
            n.pos[1] += from[1] - n.floor;
            n.floor = from[1];
            n.walking = false;
            n.plunge.air = Some(Air { vel, since: now, from: [n.pos[0], n.floor, n.pos[2]] });
        }
    }

    /// `who` lands going down at `down`: what it does to him, and the motion that holds him after. `before` is where his
    /// feet were a tick before, whose floor softens it.
    pub(super) fn land(&mut self, who: Actor, down: f32, from: V3, before: V3, ev: &mut Vec<Event>) {
        let now = self.time;
        let lock = self.characters.as_ref().and_then(|c| c.frames_of(FALL_MOTIONS[1])).map_or(0.0, |f| landing_seconds(f, self.motion_clock));
        let held = Some((now, now + lock));
        match who {
            Actor::Player(i) => self.players[i].plunge.landed = held,
            Actor::Npc(i) => self.npcs[i].plunge.landed = held,
        }
        self.draw_on_landing(who, now + lock);
        let spared = match who {
            Actor::Player(i) => self.god || self.cheats.is_god(i) || self.players[i].respawn_at.is_some(),
            Actor::Npc(i) => self.spared_by_hostage_god(i) || self.npcs[i].health.is_dead(),
        };
        let feet = match who {
            Actor::Player(i) => self.players[i].player.pos,
            Actor::Npc(i) => [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]],
        };
        // A character's landing is heard (the player's man's is `landing_sound`'s)
        if let Actor::Npc(i) = who {
            if self.small_sounds {
                self.character_landing_sound(i, ev);
            }
        }
        let kind = match who {
            Actor::Player(_) => Faller::Operative,
            Actor::Npc(i) if self.is_hostage(i) => Faller::Hostage,
            Actor::Npc(i) if self.npcs[i].terrorist => Faller::Terrorist,
            Actor::Npc(_) => Faller::Operative,
        };
        // The line a dev run reads each fall from (`campaign_run`)
        let told = format!("t={now:.2} {who:?} ({kind:?}) lands from a fall from {:.0},{:.0},{:.0} to {:.0},{:.0},{:.0} going down at {down:.0}", from[0], from[1], from[2], feet[0], feet[1], feet[2]);
        if spared {
            ev.push(Event::Log(format!("{told}: spared")));
            return;
        }
        let floor = self.world.ground_at(before[0], before[2], before[1]).unwrap_or(feet[1]);
        let ground = self.man_floor_surface(who, [before[0], floor, before[2]]);
        next_rng(&mut self.rng);
        let roll = (self.rng >> 40) as f32 / (1u64 << 24) as f32;
        let load = self.load_of(who);
        let man = match who {
            Actor::Player(i) => Landing { who: Faller::Operative, stamina: self.players[i].stamina, fatigued: self.tired(i), wounds: self.players[i].wounds, load, roll, ground },
            Actor::Npc(i) => {
                let n = &self.npcs[i];
                Landing { who: kind, stamina: n.stamina.unwrap_or(0), fatigued: false, wounds: n.health.wounds, load, roll, ground }
            }
        };
        let v = speed_that_counts(down, &man);
        ev.push(Event::Log(format!("{told}: {:?}, counting as {v:.0}", harm_of(v))));
        match harm_of(v) {
            Harm::Dead => self.fall_wound(who, Effect::Dead, combat::BodyPart::Torso, ev),
            Harm::Hurt { stun, wounds } => {
                // A stun of this level counts, and every second one is a wound
                if stun == 3 {
                    let count = match who {
                        Actor::Player(i) => &mut self.players[i].stun_wounds,
                        Actor::Npc(i) => &mut self.npcs[i].health.stun_wounds,
                    };
                    *count = count.saturating_add(1);
                    if *count > 1 {
                        *count = 0;
                        self.fall_wound(who, Effect::Wounded, combat::BodyPart::Torso, ev);
                    }
                }
                for _ in 0..wounds {
                    next_rng(&mut self.rng);
                    let leg = if self.rng >> 63 == 0 { combat::BodyPart::LeftLeg } else { combat::BodyPart::RightLeg };
                    self.fall_wound(who, Effect::Wounded, leg, ev);
                }
            }
        }
    }

    /// One harm of a fall, by the rules of any hit: nobody is credited. A man already down takes no more.
    pub(super) fn fall_wound(&mut self, who: Actor, effect: Effect, part: combat::BodyPart, ev: &mut Vec<Event>) {
        let from = combat::Facing::Front;
        match who {
            Actor::Player(i) => {
                if self.players[i].respawn_at.is_some() {
                    return;
                }
                let amount = if effect == Effect::Dead { self.players[i].hp } else { self.player_bullet_damage(i, Some(effect), part) };
                let at = self.players[i].player.pos;
                self.tally_wound(i, Some(effect), part);
                self.fall_harm = true;
                self.hurt_player_by(i, None, amount, at, Wound::Shot(part, from), None, Cause::Shot, Some(effect), ev);
                self.fall_harm = false;
            }
            Actor::Npc(i) => {
                if self.npcs[i].health.is_dead() {
                    return;
                }
                next_rng(&mut self.rng);
                let roll = (self.rng >> 33) as u32;
                let how = self.dying_posture(i);
                let n = &self.npcs[i];
                let hit = combat::Hit { distance: 0.0, part, facing: from, point: n.pos, zone: combat::zone_of_part(part) };
                let result = self.npcs[i].health.apply_hit(&hit, Some(effect), self.time, roll, how);
                let killed = result == HitResult::Killed;
                self.hurt_cry(i, Some(effect), result, killed, Some(SoundBy::Npc(i)), ev);
                if killed {
                    // Nobody's kill is the enemy's
                    self.npcs[i].felled_by_enemy |= self.mission_verdicts;
                    self.fell(i, from);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};

    fn man() -> Landing {
        Landing { who: Faller::Operative, stamina: 85, fatigued: false, wounds: 0, load: 90, roll: 0.5, ground: None }
    }

    /// The speed a fall from rest lands at
    fn from_drop(drop: f32) -> f32 {
        (2.0 * AIR_GRAVITY * (drop - FALL_LAND)).sqrt()
    }

    #[test]
    fn the_first_wound_and_death_come_from_the_drops_the_rule_works_out() {
        let first = |m: &Landing, drop| matches!(harm_of(speed_that_counts(from_drop(drop), m)), Harm::Hurt { wounds: 1.., .. } | Harm::Dead);
        let dead = |m: &Landing, drop| harm_of(speed_that_counts(from_drop(drop), m)) == Harm::Dead;
        let heavy = Landing { load: 230, ..man() };
        let terrorist = Landing { who: Faller::Terrorist, ..man() };
        for (m, wound_at, dead_at) in [(man(), 741.0, 1764.0), (heavy, 424.0, 954.0), (terrorist, 505.0, 1160.0)] {
            assert!(!first(&m, wound_at - 5.0) && first(&m, wound_at + 5.0), "{m:?}");
            assert!(!dead(&m, dead_at - 5.0) && dead(&m, dead_at + 5.0), "{m:?}");
        }
    }

    #[test]
    fn wounds_count_by_the_whole_hundreds_and_the_stun_by_the_speed() {
        let wounds = |v| match harm_of(v) {
            Harm::Hurt { wounds, .. } => wounds,
            Harm::Dead => u32::MAX,
        };
        assert_eq!([999.0, 1000.0, 1001.0, 1199.0, 1200.0, 1300.0, 1500.0, 1601.0].map(wounds), [0, 0, 1, 1, 2, 3, 5, u32::MAX]);
        let stun = |v| match harm_of(v) {
            Harm::Hurt { stun, .. } => stun,
            Harm::Dead => 9,
        };
        assert_eq!([199.0, 200.0, 499.0, 500.0, 999.0, 1000.0].map(stun), [0, 1, 1, 2, 2, 3]);
    }

    #[test]
    fn stamina_fatigue_wounds_class_and_ground_change_the_speed_that_counts() {
        let v = |m: Landing| speed_that_counts(1000.0, &m);
        let base = v(man());
        assert!((v(Landing { stamina: 91, ..man() }) / base - 0.95).abs() < 1e-4);
        assert!((v(Landing { stamina: 96, ..man() }) / base - 0.90).abs() < 1e-4);
        assert!((v(Landing { fatigued: true, ..man() }) / base - 1.05).abs() < 1e-4);
        assert!((v(Landing { wounds: 2, ..man() }) / base - 1.2).abs() < 1e-4);
        assert!((v(Landing { who: Faller::Hostage, ..man() }) / base - 1.4).abs() < 1e-4);
        assert!((v(Landing { ground: Some(9), ..man() }) - (base - 500.0)).abs() < 1e-2);
        for soft in [5, 6, 7] {
            assert!((v(Landing { ground: Some(soft), ..man() }) / base - 0.9).abs() < 1e-4);
        }
        assert!((v(Landing { roll: 0.0, ..man() }) / base - 0.9).abs() < 1e-4);
    }

    /// The demo room with a ledge `high` over its floor, on which the player stands, and a second operative beside him
    fn ledge(high: f32) -> Sim {
        let level = std::rc::Rc::new(crate::demo::map());
        let mut world = CollisionWorld::from_map(&level, Params::default());
        world.add_room_floor(0, high, -500.0, -100.0);
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, high, -300.0]);
        sim.add_player([200.0, high, -300.0]);
        sim.falls_hurt = true;
        sim
    }

    /// The drop from which an unhurt operative's landing counts as about `v`
    fn drop_for(sim: &Sim, v: f32) -> f32 {
        let factor = speed_that_counts(1.0, &Landing { load: sim.load_of(Actor::Player(0)), ..man() });
        (v / factor).powi(2) / (2.0 * AIR_GRAVITY) + FALL_LAND
    }

    fn walk_off(sim: &mut Sim) -> bool {
        // The floor goes on past the demo room, over whose walls a long fall carries him
        sim.world.add_room_floor(0, 0.0, 500.0, 3000.0);
        let ahead = Input { forward: true, run: true, ..Input::default() };
        let mut aired = false;
        for _ in 0..(6.0 / TICK) as usize {
            sim.tick(&[ahead, ahead], TICK);
            aired |= sim.players[0].plunge.air.is_some();
        }
        aired
    }

    /// The player's man and one the AI plays (both player slots) are hurt alike
    #[test]
    fn walking_off_a_high_ledge_wounds_the_legs_or_kills() {
        let probe = ledge(0.0);
        for (v, dies) in [(1180.0, false), (2000.0, true)] {
            let mut sim = ledge(drop_for(&probe, v));
            assert!(walk_off(&mut sim), "he was in the air");
            for p in &sim.players[..2] {
                assert_eq!(p.respawn_at.is_some(), dies, "{v}");
                assert!(dies || (p.leg_wounds >= 1 && p.wounds == p.leg_wounds), "{v}: {} {}", p.wounds, p.leg_wounds);
            }
        }
    }

    #[test]
    fn a_drop_of_175_or_less_god_mode_and_the_old_rule_hurt_nobody() {
        let high = drop_for(&ledge(0.0), 2000.0);
        let unhurt = |sim: &Sim| sim.players[..2].iter().all(|p| p.wounds == 0 && p.respawn_at.is_none());
        let mut sim = ledge(175.0);
        assert!(!walk_off(&mut sim) && unhurt(&sim));
        let mut sim = ledge(high);
        sim.god = true;
        assert!(walk_off(&mut sim) && unhurt(&sim));
        let mut sim = ledge(high);
        sim.falls_hurt = false;
        assert!(!walk_off(&mut sim) && unhurt(&sim));
    }

    /// Whether a player's man who stood at `from` and is at `at`, off the ground, starts a fall
    fn starts(sim: &mut Sim, from: V3, at: V3) -> bool {
        sim.players[0].player.pos = at;
        sim.players[0].player.on_ground = false;
        sim.players[0].plunge = Plunge { stood: true, air: None, ..sim.players[0].plunge };
        sim.plunges_start(&[from], &[], TICK);
        sim.players[0].plunge.air.is_some()
    }

    /// Past the ledge's edge, over the room's floor far below, with another floor `over` the height he stood at
    fn past_the_edge(over: Option<f32>) -> bool {
        let mut sim = ledge(1000.0);
        if let Some(over) = over {
            sim.world.add_room_floor(0, 1000.0 + over, -100.0, 0.0);
        }
        starts(&mut sim, [0.0, 1000.0, -101.0], [0.0, 1000.0, -98.0])
    }

    #[test]
    fn a_floor_under_sixty_one_over_the_feet_is_floor_under_him() {
        assert!(!past_the_edge(Some(3.0)) && !past_the_edge(Some(60.0)));
    }

    #[test]
    fn a_floor_sixty_one_or_more_over_the_feet_refuses_the_move_and_starts_no_fall() {
        assert!(!past_the_edge(Some(61.0)) && !past_the_edge(Some(100.0)));
        // A character the same
        let mut sim = ledge(0.0);
        sim.world.add_room_floor(0, 1100.0, 250.0, 350.0);
        sim.npcs.push(characters::Npc { pos: [300.0, 0.0, 300.0], floor: 0.0, name: "Tango".into(), ..characters::Npc::default() });
        sim.plunges_start(&[], &[[300.0, 1000.0, 300.0]], TICK);
        assert!(sim.npcs[0].plunge.air.is_none());
    }

    #[test]
    fn just_past_an_edge_with_a_floor_far_below_is_a_fall() {
        assert!(past_the_edge(None));
    }

    #[test]
    fn a_floor_more_than_175_under_starts_a_fall_and_one_nearer_does_not() {
        for (high, falls) in [(180.0, true), (170.0, false)] {
            let mut sim = ledge(high);
            assert_eq!(starts(&mut sim, [0.0, high, -101.0], [0.0, high, -98.0]), falls, "{high}");
        }
    }

    #[test]
    fn a_refused_tick_in_the_air_stops_him_across_and_leaves_him_over_where_he_was() {
        // He stays in the air over a drop of more than 175, and not over a lesser one
        for (at, over, still) in [(500.0, 600.0, true), (100.0, 200.0, false)] {
            let mut sim = ledge(0.0);
            sim.world.add_room_floor(0, over, 0.0, 100.0);
            let mut body = Player::new([0.0, at, -20.0]);
            let mut vel = [0.0, 0.0, 2400.0];
            let mut probe = FallProbe { world: &sim.world, sht: None, area: None, link_floor: true };
            let step = air_step(&mut probe, &mut body, &mut vel, sim.world.params().radius, TICK);
            // Over the far floor he is on his way straight down; over the near one the fall is over, from rest
            let down = if still { -AIR_GRAVITY * TICK } else { 0.0 };
            assert_eq!((body.pos, vel), ([0.0, at + down * TICK, -20.0], [0.0, down, 0.0]));
            assert!(if still { matches!(step, AirStep::Flying) } else { matches!(step, AirStep::Refused) }, "{at}");
        }
    }

    /// Pushed by a wall to where the move is refused, tick after tick, he still falls to the floor under him
    #[test]
    fn a_body_a_wall_pushes_where_it_may_not_go_still_falls_to_the_floor_under_it() {
        let mut sim = ledge(0.0);
        sim.world.add_room_floor(0, 600.0, -200.0, -55.0);
        sim.world.add_wall(-30.0, 900.0, 490.0);
        let mut body = Player::new([0.0, 500.0, -40.0]);
        let mut vel = [0.0; 3];
        let radius = sim.world.params().radius;
        let mut probe = FallProbe { world: &sim.world, sht: None, area: None, link_floor: true };
        let down = (0..600).find_map(|_| match air_step(&mut probe, &mut body, &mut vel, radius, TICK) {
            AirStep::Landed(down) => Some(down),
            AirStep::Refused => panic!("the fall was dropped at {:?}", body.pos),
            AirStep::Flying => None,
        });
        assert!(down.is_some_and(|d| d > 700.0), "{down:?} at {:?}", body.pos);
    }

    /// Coming down beside a wall that pushes him off the only floor, he ends standing on it, not hung over it
    #[test]
    fn a_man_who_lands_where_a_wall_pushes_him_off_his_floor_ends_standing_on_it() {
        let mut sim = ledge(0.0);
        sim.world = CollisionWorld::flat_floor(600.0, 20.0);
        sim.world.add_wall(0.0, 2000.0, 490.0);
        let at = [0.0, 900.0, -5.0];
        sim.players[0].player.pos = at;
        sim.players[0].player.on_ground = false;
        sim.players[0].plunge = Plunge { stood: true, air: Some(Air { vel: [0.0; 3], since: 0.0, from: at }), ..Plunge::default() };
        for _ in 0..(4.0 / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
        }
        let p = &sim.players[0];
        assert!(p.plunge.air.is_none() && (p.player.pos[1] - 600.0).abs() < 1.0, "{:?}", p.player.pos);
    }

    /// A trigger held over an edge starts no throw when the fall takes his hands off it
    #[test]
    fn a_held_trigger_throws_nothing_because_a_fall_takes_it() {
        let mut sim = ledge(600.0);
        sim.world.add_room_floor(0, 0.0, 500.0, 3000.0);
        sim.players[0].equipped_grenade = true;
        sim.god = true;
        let carried = sim.players[0].grenades_left;
        let held = Input { forward: true, run: true, fire: true, ..Input::default() };
        let mut aired = false;
        for _ in 0..(6.0 / TICK) as usize {
            sim.tick(&[held, held], TICK);
            if sim.players[0].plunge.holds(sim.time) {
                aired = true;
                assert!(sim.players[0].throw.is_none());
            }
        }
        assert!(aired && sim.players[0].grenades_left == carried);
    }

    /// The drop is judged from the height of his feet as the tick began, a player's man and a character alike
    #[test]
    fn a_drop_just_over_175_is_a_fall_for_the_players_man_too() {
        assert!(walk_off(&mut ledge(175.25)));
    }

    /// The demo room's level with a graph of its own: `rooms` of areas, each area its floors as (height, z0, z1) over
    /// x -500 to 500; `links` as (the z of the line, one end, the other). The world has the same floors as faces.
    fn graphed(rooms: &[&[&[(f32, f32, f32)]]], links: &[(f32, (usize, usize), (usize, usize))]) -> Sim {
        use crate::sht::{Area, Link, Room, Sht};
        let level = std::rc::Rc::new(crate::demo::map());
        let mut world = CollisionWorld::from_map(&level, Params::default());
        let mut graph = Sht { rooms: Vec::new(), links: Vec::new() };
        for areas in rooms {
            let mut room = Room { bounds: [-500.0, -100.0, -500.0, 500.0, 3000.0, 500.0], ..Default::default() };
            for floors in *areas {
                let mut area = Area::default();
                for &(y, z0, z1) in *floors {
                    world.add_room_floor(0, y, z0, z1);
                    let at = room.floor_tris.len() as u16;
                    room.floor_tris.extend(crate::sht::tests::square(-500.0, z0, 500.0, z1, y));
                    area.floor_tris.extend([at, at + 1]);
                }
                room.areas.push(area);
            }
            graph.rooms.push(room);
        }
        for &(z, a, b) in links {
            let link = Link { ends: [a, b], line: [[-500.0, z], [500.0, z]], ..Default::default() };
            for (r, k) in [a, b] {
                graph.rooms[r].areas[k].links.push(graph.links.len());
            }
            graph.links.push(link);
        }
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.sht = Some(graph);
        sim.add_player([0.0, 1000.0, -300.0]);
        sim.falls_hurt = true;
        sim
    }

    /// A floor 1000 up with a sliver from -100 to -98
    const SLIVERED: &[(f32, f32, f32)] = &[(1000.0, -500.0, -100.0), (1000.0, -98.0, 0.0)];
    /// A floor a storey below
    const BELOW: &[(f32, f32, f32)] = &[(0.0, -500.0, 500.0)];

    /// Whether a man who stood on the floor short of the sliver, off the ground over it, starts a fall
    fn over_the_sliver(sim: &mut Sim) -> bool {
        let from = [0.0, 1000.0, -101.0];
        // A tick on the floor first, by which he is followed in his area
        sim.players[0].player.pos = from;
        sim.players[0].player.on_ground = true;
        sim.plunges_start(&[from], &[], TICK);
        starts(sim, from, [0.0, 1000.0, -99.0])
    }

    #[test]
    fn a_sliver_of_his_own_floor_over_another_rooms_floor_is_no_fall() {
        assert!(!over_the_sliver(&mut graphed(&[&[SLIVERED], &[BELOW]], &[])));
    }

    /// A floor 1000 up with a gap from -100 to -92, wider than the seam distance to both sides of -96
    const GAPPED: &[(f32, f32, f32)] = &[(1000.0, -500.0, -100.0), (1000.0, -92.0, 0.0)];

    /// Whether a man who stood short of -100, off the ground at -96, starts a fall
    fn over_the_gap(sim: &mut Sim) -> bool {
        starts(sim, [0.0, 1000.0, -101.0], [0.0, 1000.0, -96.0])
    }

    #[test]
    fn a_gap_of_two_in_a_floor_over_the_rooms_floor_below_is_no_fall_and_keeps_his_area() {
        let mut sim = graphed(&[&[SLIVERED, BELOW]], &[]);
        assert!(!over_the_sliver(&mut sim));
        assert_eq!(sim.players[0].plunge.followed.map(|f| f.0), Some((0, 0)));
    }

    #[test]
    fn a_gap_wider_than_the_seam_distance_to_both_sides_is_a_fall() {
        assert!(over_the_gap(&mut graphed(&[&[GAPPED, BELOW]], &[])));
    }

    #[test]
    fn past_a_real_edge_he_falls_once_over_the_seam_distance_from_it() {
        let edge: &[(f32, f32, f32)] = &[(1000.0, -500.0, -100.0)];
        for (z, falls) in [(-98.0, false), (-96.0, true)] {
            let mut sim = graphed(&[&[edge, BELOW]], &[]);
            assert_eq!(starts(&mut sim, [0.0, 1000.0, -101.0], [0.0, 1000.0, z]), falls, "{z}");
        }
    }

    #[test]
    fn a_character_his_walk_took_down_through_a_gap_is_put_back_on_his_floor() {
        let mut sim = graphed(&[&[SLIVERED, BELOW]], &[]);
        let at = [300.0, 1000.0, -101.0];
        sim.npcs.push(characters::Npc { pos: at, floor: 1000.0, name: "Tango".into(), terrorist: true, ..characters::Npc::default() });
        // A tick on the floor, by which his area is noted
        sim.npcs[0].walk_rooms.followed = Some(((0, 0), at));
        sim.plunges_start(&[], &[at], TICK);
        // His walk finds the floor below in the gap and takes him and his area there
        (sim.npcs[0].pos, sim.npcs[0].floor) = ([300.0, 0.0, -99.0], 0.0);
        sim.npcs[0].walk_rooms.followed = Some(((0, 1), [300.0, 0.0, -99.0]));
        sim.plunges_start(&[], &[at], TICK);
        let n = &sim.npcs[0];
        assert!(n.plunge.air.is_none());
        assert_eq!((n.floor, n.pos[1], n.walk_rooms.area()), (1000.0, 1000.0, Some((0, 0))));
    }

    #[test]
    fn an_object_under_a_gap_neither_holds_a_fall_off_nor_starts_one() {
        let mut same = graphed(&[&[GAPPED, BELOW]], &[]);
        same.world.add_carried_floor(900.0, -100.0, -92.0);
        assert!(over_the_gap(&mut same), "no floor of his own to raise");
        let mut other = graphed(&[&[GAPPED], &[BELOW]], &[]);
        other.world.add_carried_floor(0.0, -100.0, -92.0);
        assert!(!over_the_gap(&mut other), "an object stands in for no floor");
    }

    #[test]
    fn an_object_over_his_own_floor_raises_it_and_a_face_that_carries_no_man_does_not() {
        let past = |sim: &mut Sim| starts(sim, [0.0, 1000.0, -101.0], [0.0, 1000.0, -96.0]);
        let own: &[(f32, f32, f32)] = &[(1000.0, -500.0, -100.0), (0.0, -100.0, 500.0)];
        let mut sim = graphed(&[&[own]], &[]);
        sim.world.add_carried_floor(900.0, -100.0, 0.0);
        assert!(!past(&mut sim));
        let mut sim = graphed(&[&[own]], &[]);
        sim.world.add_room_floor(0, 900.0, -100.0, 0.0);
        assert!(past(&mut sim));
    }

    #[test]
    fn the_players_man_is_followed_over_a_link() {
        // Past the link at -200 he is in the other room, which has no floor under its ledge: the floor below it is the
        // room's he came from
        let start: &[(f32, f32, f32)] = &[(1000.0, -500.0, -200.0)];
        let ledge: &[(f32, f32, f32)] = &[(1000.0, -200.0, -100.0)];
        let mut sim = graphed(&[&[start, BELOW], &[ledge]], &[(-200.0, (0, 0), (1, 0))]);
        for z in [-201.0, -190.0, -101.0] {
            let at = [0.0, 1000.0, z];
            let from = sim.players[0].player.pos;
            sim.players[0].player.pos = at;
            sim.players[0].player.on_ground = true;
            sim.plunges_start(&[from], &[], TICK);
        }
        sim.players[0].player.on_ground = false;
        sim.players[0].player.pos = [0.0, 1000.0, -98.0];
        sim.plunges_start(&[[0.0, 1000.0, -101.0]], &[], TICK);
        assert!(sim.players[0].plunge.air.is_none());
    }

    /// Off the ground for a tick over a hairline gap between two floors is not a fall
    #[test]
    fn a_seam_between_two_floors_is_no_fall() {
        // Past the room's floor, so that nothing at all lies under the gap
        let mut sim = ledge(0.0);
        sim.world.add_room_floor(0, 1000.0, 510.0, 600.0);
        sim.world.add_room_floor(0, 1000.0, 602.0, 700.0);
        assert!(!starts(&mut sim, [0.0, 1000.0, 599.0], [0.0, 1000.0, 601.0]));
    }

    /// Nor at a stair's riser, where the only floor by him is the next step, a little above his feet
    #[test]
    fn a_step_just_above_the_feet_is_floor_under_him() {
        let mut sim = ledge(1000.0);
        sim.world.add_room_floor(0, 1020.0, -98.0, 0.0);
        let at = [0.0, 1000.0, -94.0];
        sim.players[0].player.pos = at;
        sim.players[0].player.on_ground = false;
        sim.players[0].plunge.stood = true;
        sim.plunges_start(&[at], &[], TICK);
        assert!(sim.players[0].plunge.air.is_none());
    }

    /// A floor well above his feet, past the last floor under them, is none to fall to: he is not let out over it
    #[test]
    fn a_body_in_the_air_is_not_let_out_where_the_only_floor_is_above_him() {
        let mut sim = ledge(1000.0);
        sim.world.add_room_floor(0, 1000.0, 505.0, 600.0);
        let mut body = Player::new([0.0, 900.0, 490.0]);
        let mut probe = FallProbe { world: &sim.world, sht: None, area: None, link_floor: true };
        air_step(&mut probe, &mut body, &mut [0.0, 0.0, 2400.0], sim.world.params().radius, TICK);
        assert_eq!([body.pos[0], body.pos[2]], [0.0, 490.0]);
    }

    /// Over a gap in his floor a man stands: he is on the ground, and no speed downward gathers there
    #[test]
    fn a_man_held_over_a_gap_stands_on_the_floor_beside_it() {
        let mut sim = graphed(&[&[SLIVERED, BELOW]], &[]);
        sim.players[0].player.vel_y = -2000.0;
        assert!(!over_the_sliver(&mut sim));
        let p = &sim.players[0].player;
        assert!(p.on_ground && p.vel_y == 0.0 && p.pos[1] == 1000.0, "{} {} {:?}", p.on_ground, p.vel_y, p.pos);
    }

    /// Held past the line of a link whose other area lies a storey down, he stays the man of the area he came from for
    /// as long as he hangs there, on the ground or not: the probe goes from the place he was last followed at
    #[test]
    fn a_man_held_past_a_links_line_is_probed_from_where_he_was_followed() {
        let edge: &[(f32, f32, f32)] = &[(1000.0, -500.0, -100.0)];
        let mut sim = graphed(&[&[edge, BELOW]], &[(-100.0, (0, 0), (0, 1))]);
        let (from, past) = ([0.0, 1000.0, -101.0], [0.0, 1000.0, -98.0]);
        // A tick on the floor first, by which he is followed in his area
        sim.players[0].player.pos = from;
        sim.players[0].player.on_ground = true;
        sim.plunges_start(&[from], &[], TICK);
        assert!(!starts(&mut sim, from, past));
        assert!(!starts(&mut sim, past, past), "the next tick off the ground");
        sim.players[0].player.on_ground = true;
        sim.plunges_start(&[past], &[], TICK);
        assert_eq!(sim.players[0].plunge.followed.map(|f| f.0), Some((0, 0)), "a tick on the ground");
        assert!(!starts(&mut sim, past, past));
        // And walked on past the seam distance, he falls
        assert!(starts(&mut sim, past, [0.0, 1000.0, -96.0]));
    }

    /// The top of a climb: the floor he starts from, up to -100, a landing to -60 where neither end has a floor, and the
    /// floor 90 up from there on, with a third area's floor far below all of it. Only the link joins the two ends.
    fn climbed() -> Sim {
        let (low, far, top): (&[_], &[_], &[_]) = (&[(1000.0, -500.0, -100.0)], &[(0.0, -500.0, 500.0)], &[(1090.0, -60.0, 500.0)]);
        graphed(&[&[low, far, top]], &[(-60.0, (0, 0), (0, 2))])
    }

    /// A climb moves a man between the areas of the graph by its links alone, though the floor under him on the way
    /// is another area's, far below
    #[test]
    fn a_player_climbing_keeps_his_area_till_he_crosses_its_link() {
        for ladder in [false, true] {
            climbs_over_the_link(ladder);
        }
    }

    fn climbs_over_the_link(ladder: bool) {
        let mut sim = climbed();
        sim.players[0].player.pos = [0.0, 1000.0, -120.0];
        sim.players[0].player.on_ground = true;
        sim.plunges_start(&[[0.0, 1000.0, -120.0]], &[], TICK);
        if ladder {
            let phase = crate::ladder::Phase::On { y: 1000.0 };
            sim.players[0].ladder = Some(crate::ladder::OnLadder { index: 0, phase, lateral: 0.0, going_up: true });
        } else {
            sim.players[0].climbing = Some(crate::sim::Climb { from: [0.0; 3], to: [0.0; 3], start: 0.0, ledge: None });
        }
        for (y, z, area) in [(1040.0, -90.0, (0, 0)), (1070.0, -70.0, (0, 0)), (1075.0, -40.0, (0, 2))] {
            sim.players[0].player.pos = [0.0, y, z];
            sim.plunges_start(&[[0.0, y, z]], &[], TICK);
            assert_eq!(sim.players[0].plunge.followed.map(|f| f.0), Some(area), "ladder {ladder} {z}");
        }
    }

    /// A hostage on a ladder is moved between areas as on any climb, and keeps its area when it steps off
    #[test]
    fn a_hostage_on_a_ladder_keeps_its_area_till_it_crosses_its_link() {
        let mut sim = climbed();
        sim.area_floors = true;
        let at = [0.0, 1000.0, -120.0];
        sim.npcs.push(characters::Npc { pos: at, floor: 1000.0, name: "Hostage".into(), ..characters::Npc::default() });
        sim.npcs[0].walk_rooms.followed = Some(((0, 0), at));
        let mut was = at;
        for (to, area) in [([0.0, 1040.0, -90.0], (0, 0)), ([0.0, 1070.0, -70.0], (0, 0)), ([0.0, 1075.0, -40.0], (0, 2))] {
            sim.climb_moves(0, was, to);
            assert_eq!(sim.npcs[0].walk_rooms.area(), Some(area), "{to:?}");
            was = to;
        }
        sim.ladder_left(0);
        assert_eq!(sim.npcs[0].walk_rooms.area(), Some((0, 2)));
    }

    #[test]
    fn a_hostage_that_climbs_ends_on_the_floor_it_climbed_to() {
        use crate::ledge::{Band, Ledge, Travel};
        let mut sim = climbed();
        (sim.area_floors, sim.link_floor) = (true, true);
        let at = [0.0, 1000.0, -120.0];
        sim.npcs.push(characters::Npc { pos: at, floor: 1000.0, name: "Hostage".into(), ..characters::Npc::default() });
        sim.npcs[0].walk_rooms.followed = Some(((0, 0), at));
        let mut ledge = Some(Ledge::new(Band::SuKnee, Travel { frames: 35.0, forward: 4.0, up: 2.0 }, [0.0, 1.0], 70.0));
        while let Some(climb) = ledge {
            ledge = sim.hostage_climbs_on(0, climb, TICK);
        }
        let n = &sim.npcs[0];
        assert_eq!((n.floor, n.walk_rooms.area()), (1090.0, Some((0, 2))), "{:?}", n.pos);
    }

    /// In the air neither his keys nor his trigger do anything
    #[test]
    fn nothing_steers_or_fires_in_the_air() {
        let mut sim = ledge(3000.0);
        let ahead = Input { forward: true, run: true, ..Input::default() };
        for _ in 0..(3.0 / TICK) as usize {
            sim.tick(&[ahead], TICK);
            if sim.players[0].plunge.air.is_some() {
                break;
            }
        }
        let air = sim.players[0].plunge.air.expect("in the air").vel;
        let at = sim.players[0].player.pos;
        let back = Input { back: true, fire: true, run: true, ..Input::default() };
        let events = sim.tick(&[back], TICK);
        let now = sim.players[0].player.pos;
        assert!((now[2] - at[2] - air[2] * TICK).abs() < 0.01, "{at:?} {now:?} {air:?}");
        assert!(events.iter().all(|e| !matches!(e, Event::Sound { by: Some(SoundBy::Player(0)), .. })));
    }

    /// A terrorist or a hostage whose mover took him to a floor far below falls there instead, and is hurt as he lands
    #[test]
    fn a_character_taken_down_a_high_drop_falls_and_dies_of_it() {
        let mut sim = ledge(0.0);
        sim.npcs.push(characters::Npc { pos: [300.0, 0.0, 300.0], floor: 0.0, name: "Tango".into(), terrorist: true, ..characters::Npc::default() });
        let from = [[300.0, 3000.0, 300.0]];
        sim.plunges_start(&[], &from, TICK);
        assert!(sim.npcs[0].plunge.air.is_some() && sim.npcs[0].floor == 3000.0);
        for _ in 0..(5.0 / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
        }
        assert!(sim.npcs[0].health.is_dead() && sim.npcs[0].floor.abs() < 1.0, "{}", sim.npcs[0].floor);
        // A step down the mover's own way is left alone
        sim.npcs[0] = characters::Npc { pos: [300.0, 0.0, 300.0], floor: 0.0, name: "Tango".into(), ..characters::Npc::default() };
        sim.plunges_start(&[], &[[300.0, 175.0, 300.0]], TICK);
        assert!(sim.npcs[0].plunge.air.is_none() && sim.npcs[0].floor == 0.0);
    }

    /// How many ways of the grids an AI walks by drop by more than a fall starts from, level by level (ladders aside,
    /// which are climbed)
    #[test]
    #[ignore = "manual survey of every installed level"]
    fn survey_high_drops_on_the_walk_grids_of_all_levels() {
        let mut all = 0;
        // RR_SURVEY_MAPS: the map files to look at in their place, one to a line
        let listed: Vec<std::path::PathBuf> = match std::env::var_os("RR_SURVEY_MAPS") {
            Some(file) => std::fs::read_to_string(file).expect("the list of maps").lines().map(Into::into).collect(),
            None => crate::levels::list_levels().into_iter().map(|(_, _, path)| path).collect(),
        };
        for path in listed {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let path = path.to_string_lossy().into_owned();
            let setup = crate::net::proto::Setup { map: path.clone(), ..crate::net::lab::demo_setup() };
            let sim = match crate::net::setup::build_sim(&setup) {
                Ok(sim) => sim,
                Err(error) => {
                    println!("{name}: UNREADABLE {error:#}");
                    continue;
                }
            };
            let nav = crate::net::tactics::Navigation::for_squad_kept(&sim, &path, &[], None);
            let drops: Vec<(V3, V3)> = nav.grid.transitions()
                .filter(|(from, to, door)| door.is_none_or(|d| crate::sim::nav::ladder_of(d).is_none()) && from[1] - to[1] > FALL_AIRBORNE)
                .map(|(from, to, _)| (from, to))
                .collect();
            println!("SURVEY {name} ({path}): places={} drops={}", nav.grid.len(), drops.len());
            for (from, to) in &drops {
                println!("SURVEY {name}: drop {:.0} from {from:?} to {to:?}", from[1] - to[1]);
            }
            all += drops.len();
        }
        println!("all levels: {all}");
    }

    /// A player's man lands by his own Stamina, and keeps it into a new round
    #[test]
    fn the_speed_that_counts_goes_by_the_players_mans_own_stamina() {
        let counted = |stamina: i32| {
            let probe = ledge(0.0);
            let mut sim = ledge(drop_for(&probe, 1180.0));
            sim.players[0].stamina = stamina;
            let ahead = Input { forward: true, run: true, ..Input::default() };
            let lines: Vec<Event> = (0..(6.0 / TICK) as usize).flat_map(|_| sim.tick(&[ahead], TICK)).collect();
            lines.iter().find_map(|e| match e {
                Event::Log(line) if line.contains("Player(0)") => line.rsplit(' ').next()?.parse::<f32>().ok(),
                _ => None,
            }).expect("a landing's line")
        };
        assert!((counted(96) / counted(PLAYER_STAMINA) - 0.9).abs() < 0.002);
        let mut sim = ledge(0.0);
        assert_eq!(sim.players[0].stamina, PLAYER_STAMINA);
        sim.players[0].stamina = 96;
        sim.put_fresh(0, [0.0; 3]);
        assert_eq!(sim.players[0].stamina, 96);
    }

    #[test]
    fn the_landing_holds_a_man_for_its_motion_less_two_blends() {
        assert!((landing_seconds(40.0, true) - 30.0 / rate(true)).abs() < 1e-6);
        assert_eq!(landing_seconds(8.0, true), 0.0);
        let p = Plunge { landed: Some((2.0, 3.0)), ..Plunge::default() };
        assert!(p.holds(2.5) && !p.holds(3.0));
        assert_eq!(p.motion(2.5, true), Some(("fall_sft", 0.5 * rate(true))));
        // At the clock of older recordings the same landing holds longer and its motion runs slower
        assert!(landing_seconds(40.0, false) > landing_seconds(40.0, true));
        assert_eq!(p.motion(2.5, false), Some(("fall_sft", 0.5 * rate(false))));
    }
}
