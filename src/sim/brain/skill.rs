//! An elite operative's skill, from the roster's stats in his actor file: how soon he fires,
//! how far his aim wanders, how fast he turns and how steady he is under fire.

use crate::actor::Actor;
use crate::net::bot::Skill;
use crate::sim::squad::{NO_GRENADES, RECOIL_CLIMB, RECOIL_RECOVER};

/// An operative's stats as his actor file gives them, out of 100
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub assault: f32,
    pub self_control: f32,
    pub aggression: f32,
    pub leadership: f32,
    pub sniper: f32,
    pub grenades: f32,
    pub stealth: f32,
    pub stamina: f32,
}

impl Default for Stats {
    /// 50 each, as the actor reader takes a stat its file lacks
    fn default() -> Stats {
        Stats { assault: 50.0, self_control: 50.0, aggression: 50.0, leadership: 50.0, sniper: 50.0, grenades: 50.0, stealth: 50.0, stamina: 50.0 }
    }
}

impl Stats {
    /// The stats of an actor, as read from his file
    pub fn of(a: &Actor) -> Stats {
        Stats {
            assault: a.assault,
            self_control: a.self_control,
            aggression: a.aggression,
            leadership: a.leadership,
            sniper: a.sniper,
            grenades: a.grenades,
            stealth: a.stealth,
            stamina: a.stamina,
        }
    }
}

/// How an elite operative fights
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EliteSkill {
    /// Seconds from seeing a terrorist to firing at him
    pub reaction: f32,
    /// How far his aim wanders once settled on a target, degrees
    pub aim_error: f32,
    /// How fast he turns, degrees a second
    pub turn_rate: f32,
    /// How steady he stays under fire, 0 to 1
    pub nerve: f32,
}

/// Ours: the least share of 100 an elite operative's Assault and Self-control count as. An
/// elite team is good by the setting's own promise, so a weak roster stat lifts to this, and
/// the stats only make the best better.
pub const ELITE_FLOOR: f32 = 0.75;

/// Ours: the reaction of a man of no self-control, and how much full self-control takes off it,
/// seconds. With the floor, reaction runs from 0.15 s to 0.10 s, about the quickest a trained
/// shooter answers a target that appears.
pub const REACTION_SLOWEST: f32 = 0.30;
pub const REACTION_SPAN: f32 = 0.20;

/// Ours: the aim error of a man of no Assault skill, and how much full skill takes off it,
/// degrees. With the floor, it runs from 1.2 degrees to 0.6, tighter than the original bot's 1.5.
pub const AIM_WORST: f32 = 3.0;
pub const AIM_SPAN: f32 = 2.4;

/// Ours: the turn rate of a man of no Assault skill, and how much full skill adds, degrees a
/// second. With the floor, it runs from 630 to 720, quicker than the original bot's 540.
pub const TURN_SLOWEST: f32 = 360.0;
pub const TURN_SPAN: f32 = 360.0;

/// An elite operative's skill from his stats. With `a` his Assault and `c` his Self-control as
/// shares of 100, each lifted to at least `ELITE_FLOOR`:
///
/// - reaction is 0.30 - 0.20 c seconds: 0.15 at the floor, 0.10 at 100;
/// - aim error is 3.0 - 2.4 a degrees: 1.2 at the floor, 0.6 at 100;
/// - turn rate is 360 + 360 a degrees a second: 630 at the floor, 720 at 100;
/// - nerve is c: 0.75 at the floor, 1 at 100.
pub fn skill_of(s: &Stats) -> EliteSkill {
    let a = (s.assault / 100.0).max(ELITE_FLOOR);
    let c = (s.self_control / 100.0).max(ELITE_FLOOR);
    EliteSkill {
        reaction: REACTION_SLOWEST - REACTION_SPAN * c,
        aim_error: AIM_WORST - AIM_SPAN * a,
        turn_rate: TURN_SLOWEST + TURN_SPAN * a,
        nerve: c,
    }
}

/// The reused gunner's skill (the part that turns the gun, waits out the reaction and presses
/// fire) for an elite operative who sees `sight` far and `field` degrees to either side. Its
/// recoil, and its never throwing a grenade, are the squad's teammates' own.
pub fn gunner_skill(e: &EliteSkill, sight: f32, field: f32) -> Skill {
    Skill {
        reaction: e.reaction,
        aim_error: e.aim_error,
        turn_rate: e.turn_rate,
        sight,
        field,
        grenade_every: NO_GRENADES,
        recoil_climb: RECOIL_CLIMB,
        recoil_recover: RECOIL_RECOVER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn default_stats_give_the_floor() {
        let s = skill_of(&Stats::default());
        assert!(near(s.reaction, 0.15) && near(s.aim_error, 1.2) && near(s.turn_rate, 630.0) && near(s.nerve, 0.75), "{s:?}");
    }

    #[test]
    fn the_stats_shape_the_skill_above_the_floor() {
        let s = skill_of(&Stats { assault: 100.0, self_control: 94.0, ..Stats::default() });
        assert!(near(s.reaction, 0.112) && near(s.aim_error, 0.6) && near(s.turn_rate, 720.0) && near(s.nerve, 0.94), "{s:?}");
    }

    #[test]
    fn an_actor_file_gives_every_stat() {
        let text = "\"Santiago Arnavisca\"\t\t// Actor Name\r\n\"arnavisf.bmp\"\t// Graphic\r\n\"arnavism.bmp\"\t// Graphic\r\n\"arnavisl.bmp\"\t// Graphic\r\n\
                    100\t// Health\r\n100\t// Fatigue\r\n72\t// Agression\r\n81\t// Leadership\r\n94\t// Self-control\r\n83\t// Stamina\r\n\
                    49\t// Sniper\r\n24\t// Demolitions\r\n34\t// Electronics\r\n100\t// Assault\r\n65\t// Grenades\r\n82\t// Stealth\r\n";
        let s = Stats::of(&crate::actor::parse("arnavisc", text));
        assert_eq!(s, Stats { assault: 100.0, self_control: 94.0, aggression: 72.0, leadership: 81.0, sniper: 49.0, grenades: 65.0, stealth: 82.0, stamina: 83.0 });
        // A file without them has the reader's 50s
        assert_eq!(Stats::of(&crate::actor::parse("t", "\"Terrorist\"\t// Actor Name\n")), Stats::default());
    }

    #[test]
    fn the_gunner_takes_the_skill() {
        let e = skill_of(&Stats::default());
        let g = gunner_skill(&e, 2500.0, 52.0);
        assert_eq!((g.reaction, g.aim_error, g.turn_rate, g.sight, g.field), (e.reaction, e.aim_error, e.turn_rate, 2500.0, 52.0));
        assert_eq!((g.grenade_every, g.recoil_climb, g.recoil_recover), (NO_GRENADES, RECOIL_CLIMB, RECOIL_RECOVER));
    }
}
