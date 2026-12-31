//! The way a plan takes a door. The step is made into the squad's own step for it once the team is
//! there, so the door is taken as a plan file's door step takes one

use super::*;

impl Squad {
    /// The door a plan means by the place `at`: the nearest within `DOOR_NEAR`
    fn door_by(sim: &Sim, at: V3) -> Option<usize> {
        let near = sim.doors.iter().enumerate().map(|(i, d)| (i, d.center(0.0))).filter(|(_, c)| flat(*c, at) <= DOOR_NEAR && (c[1] - at[1]).abs() < 400.0);
        near.min_by(|a, b| flat(a.1, at).total_cmp(&flat(b.1, at))).map(|(i, _)| i)
    }

    /// `Extra::Way` and `Extra::Clear`: the step under way becomes the squad's own
    pub(super) fn take_door(&mut self, sim: &Sim, up: &[usize], r: &mut Running, order: Extra) -> Flow {
        let (way, at) = match order {
            Extra::Way { way, door } => (Some(way), door),
            Extra::Clear { door } => (None, door),
            Extra::Throw { .. } | Extra::Search { .. } => return Flow::Running,
        };
        let Some(door) = Self::door_by(sim, at) else { return Flow::Done("skipped", "no door near the point".to_string()) };
        let Some(way) = way else {
            let Some((_, inside)) = self.room_behind(sim, up, door) else { return Flow::Done("skipped", "no doorway to enter by".to_string()) };
            r.becomes(Step::ClearRoom { at: inside });
            return Flow::Running;
        };
        let gear = self.door_gear(sim, up);
        let c = sim.doors[door].center(0.0);
        let without = match way {
            Way::Flash if !gear.flash => Some("no one carries a flashbang: the door is opened instead"),
            Way::Breach if !gear.charge => Some("no breaching charge on the team: the door is opened instead"),
            _ => None,
        };
        if let Some(why) = without {
            self.say(sim, "info", &r.item.step.clone(), why);
        }
        let step = match way {
            Way::Flash if without.is_none() => Step::GrenadeRoom { grenade: Grenade::Flashbang, at: c, n: -1 },
            Way::Breach if without.is_none() => Step::BreachDoor { at: c, n: -1 },
            _ => {
                // The team stacks at the doorway and opens this door, whatever its name is or shares
                r.way_door = Some(door);
                Step::ManipulateObject { name: sim.doors[door].name.clone() }
            }
        };
        r.becomes(step);
        Flow::Running
    }
}
