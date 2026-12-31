//! What a terrorist's upper body does with his radio

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::mission::{Alertness, Stance};
use crate::sim::aim::MP5K;
use crate::sim::characters::RadioArm;
use crate::sim::terrorist::Mind;

fn room(alertness: Alertness, stance: Stance, phone: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut mind = Mind::new(alertness, 0.4, 0.3, 4000.0, MP5K, 30, 3);
    (mind.radio, mind.more.phone) = (true, phone);
    let npc = characters::Npc { pos: [0.0, 0.0, -100.0], stance: Some(stance), name: "Tango".into(), terrorist: true, mind: Some(mind), ..Default::default() };
    Sim::new(level, world, config, None, vec![npc])
}

/// A tick with the key held or not, and what the arm then does
fn tick(sim: &mut Sim, key: bool) -> Option<(&'static str, bool)> {
    sim.time += TICK;
    sim.npcs[0].mind.as_mut().unwrap().more.keyed = key;
    sim.radio_motions();
    sim.npcs[0].radio_arm.map(|r: RadioArm| (r.motion, r.held))
}

#[test]
fn the_motion_held_goes_by_the_radio_the_posture_and_the_alarm() {
    use Alertness::{Alert, Bored};
    use Stance::{Kneel, Squat, Stand};
    for (alert, stance, phone, motion) in [
        (Bored, Kneel, false, "rwro_ec"), (Alert, Squat, false, "rwro_ec"), (Bored, Stand, false, "rwro_eu"), (Alert, Stand, false, "rwro_eu"),
        (Bored, Kneel, true, "rwro_pc"), (Alert, Stand, true, "rwro_pu"), (Bored, Stand, true, "rwtu_p16"),
    ] {
        assert_eq!(tick(&mut room(alert, stance, phone), true), Some((motion, true)), "{alert:?} {stance:?} {phone}");
    }
}

#[test]
fn it_keeps_its_start_while_held() {
    let mut sim = room(Alertness::Alert, Stance::Stand, false);
    tick(&mut sim, true);
    let since = sim.npcs[0].radio_arm.unwrap().since;
    tick(&mut sim, true);
    assert_eq!(sim.npcs[0].radio_arm.unwrap().since, since);
}

#[test]
fn let_go_a_bored_man_puts_it_away_and_a_roused_one_goes_back() {
    for phone in [false, true] {
        let mut sim = room(Alertness::Bored, Stance::Stand, phone);
        tick(&mut sim, true);
        assert_eq!(tick(&mut sim, false), Some(("rwtu_p16", false)));
        // Without the models to tell the motion's length, it is over at once
        assert_eq!(tick(&mut sim, false), None);
    }
    let mut sim = room(Alertness::Alert, Stance::Stand, true);
    tick(&mut sim, true);
    assert_eq!(tick(&mut sim, false), None);
}

#[test]
fn a_man_down_holds_nothing() {
    let mut sim = room(Alertness::Bored, Stance::Stand, false);
    tick(&mut sim, true);
    sim.npcs[0].health.state = combat::NpcState::Dead { motion: "", start: 0.0 };
    assert_eq!(tick(&mut sim, true), None);
}

#[test]
fn answering_a_call_he_holds_the_key() {
    let mut sim = room(Alertness::Bored, Stance::Stand, false);
    (sim.plan_steps, sim.plan_steps_more) = (true, true);
    sim.npcs[0].mind.as_mut().unwrap().more.answers.push(crate::sim::terrorist::more::Answer { caller: 0, ear_at: None, line_end: None });
    for _ in 0..5 {
        sim.tick(&[], TICK);
    }
    assert_eq!(sim.npcs[0].radio_arm.map(|r| (r.motion, r.held)), Some(("rwro_eu", true)));
}
