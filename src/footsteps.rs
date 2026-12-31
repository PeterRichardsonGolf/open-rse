//! Footsteps for everyone who walks: the other players and the teammates, the terrorists and the
//! hostages. A step is heard every stride of ground covered (so it follows the pace they really
//! keep, and stops when a wall stops them), and its sound is the one the floor under the feet
//! calls for (see `stp`). The player's own steps follow the walking animation instead (`main`),
//! and use `step_sound` for the file. Which floors an operative is heard on in a game played alone
//! is `stp::footstep`'s.

use std::collections::HashMap;

use crate::eventlog::Actor;
use crate::level::Level;
use crate::net::animation::still_below;
use crate::sim::characters::Gait;
use crate::sim::Sim;
use crate::stp::{footstep, Floor, Pace, Surfaces, Walker};

type V3 = [f32; 3];

/// Ground covered since the last step, for one walker
#[derive(Clone, Debug, Default)]
pub struct Stride {
    last: Option<V3>,
    covered: f32,
}

impl Stride {
    /// Note where the walker is, and say whether a step lands now. Feet off the ground take no
    /// step; a jump of more than 400 units is a move from elsewhere, not a walk.
    pub fn advance(&mut self, pos: V3, pace: Pace, on_ground: bool) -> bool {
        let Some(last) = self.last.replace(pos) else { return false };
        let d = ((pos[0] - last[0]).powi(2) + (pos[2] - last[2]).powi(2)).sqrt();
        if d > 400.0 || !on_ground {
            self.covered = 0.0;
            return false;
        }
        self.covered += d;
        if self.covered >= pace.stride() {
            self.covered -= pace.stride();
            return true;
        }
        false
    }
}

/// A step to play
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub name: String,
    pub at: V3,
    /// Next to the sound's own volume: creeping is quieter
    pub gain: f32,
    /// Who took it, for the session log
    pub by: String,
}

/// The sound of a step, and how loud: for the player's own, whose rhythm is the animation's
pub fn step_sound(code: Option<&str>, who: Walker, alone: bool, pace: Pace) -> Option<(String, f32)> {
    footstep(code, who, alone, pace).map(|name| (name, pace.loudness()))
}

pub struct Footsteps {
    surfaces: Surfaces,
    /// The floor of each of the map's materials, once known
    floors: HashMap<usize, Floor>,
    players: HashMap<usize, Stride>,
    npcs: HashMap<usize, Stride>,
}

/// How far above the feet the look for the floor starts, and how far down it goes
const PROBE_UP: f32 = 25.0;
const PROBE_DOWN: f32 = 80.0;

impl Footsteps {
    pub fn new(surfaces: Surfaces) -> Footsteps {
        Footsteps { surfaces, floors: HashMap::new(), players: HashMap::new(), npcs: HashMap::new() }
    }

    /// The map's `.stp`: what each texture is made of
    pub fn surfaces(&self) -> &Surfaces {
        &self.surfaces
    }

    /// The `.stp` code of the floor under `feet`; none without a floor or without the texture in the table
    pub fn code_at(&self, sim: &Sim, level: &dyn Level, who: Actor, feet: V3) -> Option<&str> {
        // The floor he stands on as the sim has it, not a face drawn over it
        if let Some(picture) = sim.man_floor_picture(who, feet) {
            return self.surfaces.code_of(level.picture(picture?)?);
        }
        let origin = [feet[0], feet[1] + PROBE_UP, feet[2]];
        let hit = sim.world.raycast_hit(origin, [0.0, -1.0, 0.0], PROBE_UP + PROBE_DOWN)?;
        self.surfaces.code_of(level.picture(hit.material?)?)
    }

    /// The floor under `feet`: what the face below is made of, by the map's `.stp` (concrete where there is no file
    /// or no face), and where that face is and how it lies: the point on it under `feet` and its unit normal
    pub fn floor_hit(&mut self, sim: &Sim, level: &dyn Level, feet: V3) -> (Floor, Option<(V3, V3)>) {
        let origin = [feet[0], feet[1] + PROBE_UP, feet[2]];
        let Some(hit) = sim.world.raycast_hit(origin, [0.0, -1.0, 0.0], PROBE_UP + PROBE_DOWN) else { return (Floor::Concrete, None) };
        let place = Some(([origin[0], origin[1] - hit.dist, origin[2]], hit.normal));
        let Some(m) = hit.material else { return (Floor::Concrete, place) };
        if let Some(f) = self.floors.get(&m) {
            return (*f, place);
        }
        let floor = level.picture(m).map_or(Floor::Concrete, |picture| self.surfaces.floor_of(picture));
        self.floors.insert(m, floor);
        (floor, place)
    }

    /// The material of the floor under `feet`, by the surface table; none without a floor or without the texture in the table
    pub fn material_at(&self, sim: &Sim, level: &dyn Level, who: Actor, feet: V3) -> Option<u32> {
        self.code_at(sim, level, who, feet).and_then(crate::stp::material)
    }

    /// The steps landing this frame: for every player but `me` (whose steps follow the
    /// animation), and for the characters of the level. `walker_of` says which kind of
    /// operative or bystander a character is.
    pub fn update(&mut self, sim: &Sim, level: &dyn Level, me: usize, alone: bool) -> Vec<Step> {
        let mut out = Vec::new();
        for (slot, p) in sim.players.iter().enumerate() {
            if slot == me || !p.active || p.respawn_at.is_some() {
                self.players.remove(&slot);
                continue;
            }
            // A creep at the stick's light push sounds as the walk it is a share of
            let pace = Pace::of_speed(p.moved_speed / p.walk_share, p.player.crouched);
            let stride = self.players.entry(slot).or_default();
            // The same pace that is drawn standing still (`net::animation`)
            let still = still_below(p.player.crouched, sim.paced_load(Actor::Player(slot)), p.wounds, p.leg_wounds, sim.tired(slot));
            if p.moved_speed < still {
                // Standing: no step, but the place is kept so that starting off is one
                stride.advance(p.player.pos, pace, false);
                continue;
            }
            if stride.advance(p.player.pos, pace, p.player.on_ground) {
                let code = self.code_at(sim, level, Actor::Player(slot), p.player.pos);
                if let Some((name, gain)) = step_sound(code, Walker::Operative, alone, pace) {
                    out.push(Step { name, at: p.player.pos, gain, by: format!("p{slot}") });
                }
            }
        }
        for (i, npc) in sim.npcs.iter().enumerate() {
            if npc.health.is_dead() || !npc.walking {
                self.npcs.remove(&i);
                continue;
            }
            let pace = match npc.gait {
                Gait::Creep => Pace::Creep,
                Gait::Walk => Pace::Walk,
                Gait::Run => Pace::Run,
            };
            let feet = [npc.pos[0], npc.floor, npc.pos[2]];
            let stride = self.npcs.entry(i).or_default();
            if stride.advance(feet, pace, true) {
                let who = if npc.mind.is_some() { Walker::Terrorist } else { Walker::Bystander };
                if let Some((name, gain)) = step_sound(self.code_at(sim, level, Actor::Npc(i), feet), who, alone, pace) {
                    out.push(Step { name, at: feet, gain, by: format!("n{i}") });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_lands_each_stride_of_ground() {
        let mut s = Stride::default();
        let mut steps = 0;
        // 10 units a frame along x: 2000 units, a walk's stride being 125
        for i in 0..=200 {
            if s.advance([i as f32 * 10.0, 0.0, 0.0], Pace::Walk, true) {
                steps += 1;
            }
        }
        assert_eq!(steps, 16, "2000 / 125");
    }

    #[test]
    fn a_run_takes_longer_strides_than_a_creep() {
        let count = |pace| {
            let mut s = Stride::default();
            (0..=100).filter(|i| s.advance([*i as f32 * 10.0, 0.0, 0.0], pace, true)).count()
        };
        assert!(count(Pace::Creep) > count(Pace::Walk) && count(Pace::Walk) > count(Pace::Run));
    }

    #[test]
    fn standing_still_in_the_air_and_being_moved_make_no_step() {
        let mut s = Stride::default();
        assert!(!s.advance([0.0; 3], Pace::Walk, true), "the first sight of a walker is no step");
        for _ in 0..50 {
            assert!(!s.advance([0.0; 3], Pace::Walk, true));
        }
        // In the air: nothing, and the ground covered so far is lost
        assert!(!s.advance([100.0, 0.0, 0.0], Pace::Walk, false));
        // A teleport
        assert!(!s.advance([5000.0, 0.0, 0.0], Pace::Walk, true));
        assert!(!s.advance([5100.0, 0.0, 0.0], Pace::Walk, true), "100 is under a stride");
        assert!(s.advance([5200.0, 0.0, 0.0], Pace::Walk, true));
    }

    #[test]
    fn only_the_ground_plane_counts() {
        let mut s = Stride::default();
        s.advance([0.0; 3], Pace::Walk, true);
        // Up a ladder or a lift: no ground covered
        assert!(!s.advance([0.0, 300.0, 0.0], Pace::Walk, true));
    }

    #[test]
    fn the_players_step_is_louder_walking_than_creeping() {
        let (walk, wg) = step_sound(Some("SNW"), Walker::Operative, true, Pace::Walk).unwrap();
        let (creep, cg) = step_sound(Some("SNW"), Walker::Operative, true, Pace::Creep).unwrap();
        assert_eq!(walk, creep, "a creep takes a walk's steps");
        assert!(cg < wg);
        assert_eq!(step_sound(Some("CON"), Walker::Operative, true, Pace::Walk), None);
    }

    /// A player, a teammate, a terrorist and a hostage all walking for a while: who is heard
    fn heard(alone: bool, code: &str) -> Vec<String> {
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.add_player([100.0, 0.0, -350.0]);
        sim.npcs.push(crate::sim::characters::Npc { terrorist: true, mind: Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), walking: true, ..Default::default() });
        sim.npcs.push(crate::sim::characters::Npc { walking: true, ..Default::default() });
        let mut steps = Footsteps::new(Surfaces::parse(&format!("bunker_slab_01.bmp {code}")));
        let mut by: Vec<String> = Vec::new();
        for i in 0..60 {
            let z = -350.0 + i as f32 * 10.0;
            for (k, p) in sim.players.iter_mut().enumerate() {
                p.player.pos = [k as f32 * 100.0, 0.0, z];
                (p.moved_speed, p.walk_share, p.player.on_ground) = (240.0, 1.0, true);
            }
            for (k, n) in sim.npcs.iter_mut().enumerate() {
                (n.pos, n.floor) = ([300.0 + k as f32 * 100.0, 0.0, z], 0.0);
            }
            // The player in slot 0 is watched: not the man this machine plays, so his steps come from here
            by.extend(steps.update(&sim, level.as_ref(), 5, alone).into_iter().map(|s| s.by));
        }
        by.sort();
        by.dedup();
        by
    }

    #[test]
    fn a_crouched_man_going_his_slowest_is_heard_to_step() {
        use crate::sim::movement::{Movement, loaded_pace};
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        let slow = loaded_pace(Movement::WalkLeft, true, Some(1000), 3, 1, true);
        let mut steps = Footsteps::new(Surfaces::parse("bunker_slab_01.bmp CON"));
        let mut taken = 0;
        for i in 0..600 {
            let p = &mut sim.players[0];
            p.player.pos = [0.0, 0.0, -350.0 + i as f32 * slow / 60.0];
            (p.moved_speed, p.walk_share, p.player.on_ground, p.player.crouched, p.wounds, p.leg_wounds) = (slow, 1.0, true, true, 3, 1);
            taken += steps.update(&sim, level.as_ref(), 5, false).len();
        }
        // ten seconds of it covers more than one stride
        assert!(taken >= 2, "{taken} steps at {slow} units a second");
    }

    // Slot 0 is the player's man (here watched, so heard from this list), slot 1 a teammate
    #[test]
    fn in_a_game_alone_operatives_are_silent_on_concrete_and_heard_on_snow() {
        assert_eq!(heard(true, "CON"), ["n0", "n1"]);
        assert_eq!(heard(true, "SNW"), ["n0", "n1", "p0", "p1"]);
        assert_eq!(heard(false, "CON"), ["n0", "n1", "p0", "p1"]);
        assert_eq!(heard(true, "DRY"), Vec::<String>::new(), "a floor with no step of its own");
    }
}
