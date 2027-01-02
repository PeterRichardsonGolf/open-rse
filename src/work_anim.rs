//! What a man's arms do while he works on an object, a lock or a door: the gun put away, the work
//! and the gun drawn again, over whatever his legs do. Drawing only, told from the sim's state.

use std::collections::HashMap;

use crate::equipment::ItemKind;
use crate::gadget::Target;
use crate::sim::{Sim, SoundBy, doornote::DoorBy};
// Kept with the arms, as the sim times work by them too
pub use crate::sim::arms::{gun_motions, hand_of, Hand, Stance};

/// A man's key: his slot when a player's or an operative's, or this and on his number for a character
pub const NPC_KEY: u32 = 1 << 16;

/// The speed the motions are played at
const FPS: f32 = crate::motion::MOTION_FPS;

/// The frames of the lock-pick motion: past the first of these it goes back to the second while he
/// picks, and once the lock is open it plays from the third to its end
const PICK_TURN: f32 = 67.0;
const PICK_BACK: f32 = 39.0;
const PICK_DONE: f32 = 68.0;

pub const PICK_MOTION: &str = "tau_pl";
pub const WORK_MOTION: &str = "2hand_loop";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Object,
    /// Picking a lock; with the lockpick kit in hand there is no gun to put away
    Pick { kit: bool },
}

/// What his arms play now
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arms {
    pub motion: &'static str,
    pub frame: f32,
    /// The gun is away
    pub no_gun: bool,
}

/// The motion of opening an unlocked door
pub fn door_motion(at: Stance) -> &'static str {
    match at {
        Stance { terrorist: true, .. } => "tau_opn",
        Stance { crouched: true, .. } => "tac_dr",
        _ => "tau_dr",
    }
}

/// The work sounds of the mission's objects, each from the mission's start until its object is
/// done: a key of its own, the sound, the place and whether it plays
pub fn object_loops(g: &crate::gadget::Gadgets, sound_of: &mut dyn FnMut(&str) -> Option<String>) -> Vec<(usize, String, [f32; 3], bool)> {
    // The keys count down from the top, clear of the level's own animated objects'
    g.objects.iter().enumerate().filter_map(|(i, o)| Some((usize::MAX - i, sound_of(&o.model)?, o.pos, !o.done && !o.wear.gone))).collect()
}

/// Each man's arms, by a key of the caller's
#[derive(Default)]
pub struct WorkArms {
    men: HashMap<u32, Man>,
    /// The door each man is picking
    picking: HashMap<u32, usize>,
    /// The sim's time up to which the doors' notes have been read
    doors_read: f32,
}

#[derive(Clone, Copy)]
enum Man {
    Working { task: Task, began: f32, gun: Option<[&'static str; 2]> },
    Ending { ended: f32, opened: bool, draw: Option<&'static str> },
    Door { began: f32, motion: &'static str },
}

impl WorkArms {
    /// What the man `key` is at now (`task`, none when he is not working), with `opened` whether
    /// the lock he was picking has opened
    pub fn work(&mut self, key: u32, task: Option<Task>, hand: Hand, at: Stance, opened: bool, now: f32) {
        match (task, self.men.get(&key).copied()) {
            (Some(task), Some(Man::Working { task: doing, .. })) if task == doing => {}
            (Some(task), _) => {
                let gun = gun_motions(hand, at).filter(|_| task != Task::Pick { kit: true });
                self.men.insert(key, Man::Working { task, began: now, gun });
            }
            (None, Some(Man::Working { task, gun, .. })) => {
                let opened = opened && matches!(task, Task::Pick { .. });
                self.men.insert(key, Man::Ending { ended: now, opened, draw: gun.map(|g| g[1]) });
            }
            (None, _) => {}
        }
    }

    /// He opens an unlocked door
    pub fn door(&mut self, key: u32, at: Stance, now: f32) {
        self.door_by(key, door_motion(at), now);
    }

    /// He is at a door with `motion`, begun at `began`
    fn door_by(&mut self, key: u32, motion: &'static str, began: f32) {
        // A lock just picked opens its door: the pick's own end plays, not this
        if matches!(self.men.get(&key), Some(Man::Working { .. })) {
            return;
        }
        self.men.insert(key, Man::Door { began, motion });
    }

    pub fn forget(&mut self, key: u32) {
        self.men.remove(&key);
        self.picking.remove(&key);
    }

    /// The man `key` is working at what the sim says (`task` with the door of a pick)
    fn at_work(&mut self, sim: &Sim, key: u32, task: Option<(Task, Option<usize>)>, hand: Hand, at: Stance) {
        let opened = task.is_none() && self.picking.get(&key).is_some_and(|d| !sim.gadgets.locked.contains(d));
        match task {
            Some((_, Some(door))) => {
                self.picking.insert(key, door);
            }
            _ => {
                self.picking.remove(&key);
            }
        }
        self.work(key, task.map(|t| t.0), hand, at, opened, sim.time);
    }

    /// Reads every man's work from the sim, players, operatives and terrorists alike, and who has
    /// opened a door from the doors' notes (which the caller has the sim keep)
    pub fn step(&mut self, sim: &Sim) {
        // A mission started over
        if sim.time < self.doors_read {
            *self = WorkArms::default();
        }
        let player_at = |slot: usize| Stance { crouched: sim.players[slot].player.crouched, terrorist: false };
        let npc_at = |i: usize| Stance { crouched: crate::sim::terrorist::kneels(sim.npcs[i].stance), terrorist: true };
        let read = self.doors_read;
        // With `operating_door` the motion comes before the door moves, and is told by the use under way (opening or
        // shutting); a use let go takes its motion with it
        if sim.operating_door {
            let key_of = |by: DoorBy| match by {
                DoorBy::Slot(s) => Some(s as u32),
                DoorBy::Npc(i) => Some(NPC_KEY + i as u32),
                DoorBy::Blast(_) | DoorBy::Plate(..) | DoorBy::MissionPlate(..) => None,
            };
            self.men.retain(|&key, man| !matches!(man, Man::Door { .. }) || sim.door_uses.iter().any(|u| key_of(u.by) == Some(key)));
            for u in &sim.door_uses {
                if let Some(key) = key_of(u.by) {
                    self.door_by(key, u.motion, u.began);
                }
            }
        }
        for note in sim.door_notes.list.iter().filter(|n| !sim.operating_door && n.t > read && n.action == "open" && n.before == "shut") {
            match note.by {
                DoorBy::Slot(s) if s < sim.players.len() => self.door(s as u32, player_at(s), note.t),
                DoorBy::Npc(i) if i < sim.npcs.len() => self.door(NPC_KEY + i as u32, npc_at(i), note.t),
                _ => {}
            }
        }
        self.doors_read = sim.time;
        for (slot, p) in sim.players.iter().enumerate() {
            let key = slot as u32;
            if !p.active || p.respawn_at.is_some() || p.hp <= 0.0 {
                self.forget(key);
                continue;
            }
            let kit = sim.gadgets.loadout_of(slot).and_then(|l| l.kind());
            let task = sim.gadgets.hold_of(slot).and_then(|h| match h.target {
                Target::Object(_) => Some((Task::Object, None)),
                Target::Lock(door) => Some((Task::Pick { kit: kit == Some(ItemKind::LockpickKit) }, Some(door))),
                _ => None,
            });
            self.at_work(sim, key, task, hand_of(sim, slot), player_at(slot));
        }
        for (i, n) in sim.npcs.iter().enumerate() {
            let key = NPC_KEY + i as u32;
            if n.health.is_dead() || !n.in_play() {
                self.forget(key);
                continue;
            }
            let pick = n.mind.as_ref().and_then(|m| m.lock_pick).map(|(door, _)| (Task::Pick { kit: false }, Some(door)));
            self.at_work(sim, key, pick, Hand::Gun, npc_at(i));
        }
    }

    /// What his arms play at `now`, with `frames` the length of a motion; none when the work's
    /// motions are over
    pub fn arms(&self, key: u32, now: f32, frames: impl Fn(&str) -> f32) -> Option<Arms> {
        let once = |motion: &'static str, frame: f32, no_gun: bool| (frame < frames(motion)).then_some(Arms { motion, frame, no_gun });
        match *self.men.get(&key)? {
            Man::Working { task, began, gun } => {
                let mut frame = (now - began) * FPS;
                if let Some([away, _]) = gun {
                    if let Some(arms) = once(away, frame, false) {
                        return Some(arms);
                    }
                    frame -= frames(away);
                }
                let (motion, frame) = match task {
                    Task::Object => (WORK_MOTION, frame % frames(WORK_MOTION)),
                    Task::Pick { .. } if frame > PICK_TURN => (PICK_MOTION, PICK_BACK + (frame - PICK_TURN) % (PICK_TURN - PICK_BACK)),
                    Task::Pick { .. } => (PICK_MOTION, frame),
                };
                Some(Arms { motion, frame, no_gun: true })
            }
            Man::Ending { ended, opened, draw } => {
                let mut frame = (now - ended) * FPS;
                if opened {
                    if let Some(arms) = once(PICK_MOTION, PICK_DONE + frame, true) {
                        return Some(arms);
                    }
                    frame -= (frames(PICK_MOTION) - PICK_DONE).max(0.0);
                }
                once(draw?, frame, false)
            }
            Man::Door { began, motion } => once(motion, (now - began) * FPS, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Stance = Stance { crouched: false, terrorist: false };
    const DOWN: Stance = Stance { crouched: true, terrorist: false };

    fn frames(m: &str) -> f32 {
        match m {
            "tau_pl" => 90.0,
            "2hand_loop" => 20.0,
            _ => 30.0,
        }
    }

    // The time `n` frames of the motions take
    fn t(n: f32) -> f32 {
        n / FPS
    }

    fn at(w: &WorkArms, frame: f32) -> Option<(&'static str, f32, bool)> {
        w.arms(1, t(frame), frames).map(|a| (a.motion, a.frame.round(), a.no_gun))
    }

    #[test]
    fn work_on_an_object_puts_the_gun_away_loops_the_hands_and_draws_the_gun() {
        let mut w = WorkArms::default();
        w.work(1, Some(Task::Object), Hand::Gun, UP, false, 0.0);
        assert_eq!(at(&w, 15.0), Some(("h_w1_up", 15.0, false)));
        // 30 frames away, then the loop, 20 frames round
        assert_eq!(at(&w, 31.0), Some(("2hand_loop", 1.0, true)));
        assert_eq!(at(&w, 60.0), Some(("2hand_loop", 10.0, true)));
        w.work(1, Some(Task::Object), Hand::Gun, UP, false, t(60.0));
        assert_eq!(at(&w, 60.0), Some(("2hand_loop", 10.0, true)), "the same work does not start over");
        w.work(1, None, Hand::Gun, UP, false, t(90.0));
        assert_eq!(at(&w, 105.0), Some(("d_w1_up", 15.0, false)));
        assert_eq!(at(&w, 121.0), None);
    }

    #[test]
    fn the_motions_follow_the_stance_and_what_is_in_hand() {
        assert_eq!(gun_motions(Hand::Gun, UP), Some(["h_w1_up", "d_w1_up"]));
        assert_eq!(gun_motions(Hand::Gun, DOWN), Some(["h_w1_cr", "d_w1_cr"]));
        assert_eq!(gun_motions(Hand::Gun, Stance { crouched: true, terrorist: true }), Some(["rwtc_pr2", "rwtc_pr1"]));
        assert_eq!(gun_motions(Hand::Gun, Stance { crouched: false, terrorist: true }), Some(["h_w1_up", "d_w1_up"]));
        assert_eq!(gun_motions(Hand::Grenade, DOWN), Some(["gr_h_cr", "gr_rd_cr"]));
        assert_eq!(gun_motions(Hand::Item, UP), None);
    }

    #[test]
    fn a_lock_pick_goes_back_past_frame_67_to_39_and_ends_from_68() {
        let mut w = WorkArms::default();
        w.work(1, Some(Task::Pick { kit: true }), Hand::Item, UP, false, 0.0);
        assert_eq!(at(&w, 30.0), Some(("tau_pl", 30.0, true)));
        assert_eq!(at(&w, 66.0), Some(("tau_pl", 66.0, true)));
        // Round between 39 and 67
        assert_eq!(at(&w, 70.0), Some(("tau_pl", 42.0, true)));
        assert_eq!(at(&w, 98.0), Some(("tau_pl", 42.0, true)));
        w.work(1, None, Hand::Item, UP, true, t(150.0));
        assert_eq!(at(&w, 150.0), Some(("tau_pl", 68.0, true)));
        assert_eq!(at(&w, 160.0), Some(("tau_pl", 78.0, true)));
        // Its end is at 90; with the kit in hand there is no gun to draw
        assert_eq!(at(&w, 173.0), None);
    }

    #[test]
    fn a_lock_pick_without_the_kit_in_hand_puts_the_gun_away_and_draws_it_after() {
        let mut w = WorkArms::default();
        w.work(1, Some(Task::Pick { kit: false }), Hand::Gun, UP, false, 0.0);
        assert_eq!(at(&w, 0.0), Some(("h_w1_up", 0.0, false)));
        assert_eq!(at(&w, 31.0), Some(("tau_pl", 1.0, true)));
        w.work(1, None, Hand::Gun, UP, true, t(90.0));
        assert_eq!(at(&w, 115.0), Some(("d_w1_up", 3.0, false)));
        // Let go without the lock open: the gun straight back
        let mut w = WorkArms::default();
        w.work(1, Some(Task::Pick { kit: false }), Hand::Gun, UP, false, 0.0);
        w.work(1, None, Hand::Gun, UP, false, t(60.0));
        assert_eq!(at(&w, 61.0), Some(("d_w1_up", 1.0, false)));
    }

    #[test]
    fn opening_a_door_plays_its_motion_once_with_the_gun_in_hand() {
        assert_eq!(door_motion(UP), "tau_dr");
        assert_eq!(door_motion(DOWN), "tac_dr");
        assert_eq!(door_motion(Stance { crouched: true, terrorist: true }), "tau_opn");
        let mut w = WorkArms::default();
        w.door(1, UP, 0.0);
        assert_eq!(at(&w, 15.0), Some(("tau_dr", 15.0, false)));
        assert_eq!(at(&w, 31.0), None);
    }

    #[test]
    fn an_objects_work_sound_plays_until_it_is_done() {
        let mut g = crate::gadget::Gadgets::default();
        let object = |model: &str, done| crate::gadget::MissionObject { action: "Download Files".into(), name: model.into(), model: model.into(), pos: [1.0, 2.0, 3.0], turn: [0.0, 0.0, 0.0, 1.0], linked: Vec::new(), done, minimum: None, skill: None, active: false, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None };
        g.objects = vec![object("hum.mso", false), object("hum.mso", true), object("quiet.mso", false)];
        let loops = object_loops(&g, &mut |m| (m == "hum.mso").then(|| "L_mbeep.wav".to_string()));
        assert_eq!(loops.len(), 2);
        assert!(loops[0].1 == "L_mbeep.wav" && loops[0].2 == [1.0, 2.0, 3.0] && loops[0].3);
        assert!(!loops[1].3, "done: it stops");
        assert_ne!(loops[0].0, loops[1].0);
    }
}
