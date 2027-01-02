//! The mission file's own plates (its "Touchplate Data"): a man stepping on one sets off what it names (objects, then people),
//! and brings up its text.

use super::*;
use crate::mission::MissionPlate;

/// A plate in play
#[derive(Clone, Debug)]
pub struct Plate {
    pub def: MissionPlate,
    /// The room it lies in, looked for on the first tick
    room: Option<Option<u32>>,
    armed: bool,
    occupied: bool,
}

impl Sim {
    /// What the maps mark of the mission's file
    pub fn set_map_marks(&mut self, layout: &crate::mission::Layout) {
        self.map_marks = crate::map_view::MissionMarks::of(layout);
    }

    /// The mission's plates, as its file lists them
    pub fn set_mission_plates(&mut self, plates: Vec<MissionPlate>) {
        self.plates = plates.into_iter().map(|def| Plate { def, room: None, armed: true, occupied: false }).collect();
    }

    /// Every plate with a man newly on it fires: a pressure plate at each entry, a plain one once
    pub(super) fn step_mission_plates(&mut self, ev: &mut Vec<Event>) {
        if !self.mission_plates {
            return;
        }
        for i in 0..self.plates.len() {
            let room = match self.plates[i].room {
                Some(room) => room,
                None => {
                    let at = self.plates[i].def.at;
                    let room = self.plate_room_at(at);
                    self.plates[i].room = Some(room);
                    if room.is_none() && !self.level.every_room() {
                        self.plates[i].armed = false;
                        ev.push(Event::Log(format!("t={:.2} plate {}: in no room, left out", self.time, self.plates[i].def.name)));
                    }
                    room
                }
            };
            if !self.plates[i].armed {
                continue;
            }
            let who = self.someone_on(&self.plates[i].def, room);
            let entered = who.is_some() && !self.plates[i].occupied;
            self.plates[i].occupied = who.is_some();
            if entered {
                self.plates[i].armed = self.plates[i].def.pressure;
                self.fire_plate(i, who, ev);
            }
        }
    }

    /// The room a plate or a man is in, found the same way for both, at the plate's place and the man's feet: of the floor
    /// there, else the volume round the point
    fn plate_room_at(&self, p: V3) -> Option<u32> {
        self.sht_floor_room(p).or_else(|| self.flash_room(p, None))
    }

    /// The first man the plate counts that stands or lies on it: whoever plays him, or none does
    fn someone_on(&self, def: &MissionPlate, room: Option<u32>) -> Option<SoundBy> {
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let zone = crate::door::Touchplate { name: String::new(), origin: def.at, axes: id, min: def.half.map(|v| -v), max: def.half, filter: crate::door::TouchFilter::All, doors: Vec::new() };
        let on = |feet: V3, head: V3| zone.contains_actor(feet, head) && (self.level.every_room() || self.plate_room_at(feet) == room);
        let team = (0..self.players.len()).filter(|_| !def.not_team).find(|&slot| {
            let p = &self.players[slot];
            let feet = p.player.pos;
            p.active && on(feet, if p.respawn_at.is_none() && p.hp > 0.0 { self.eye(slot) } else { feet })
        });
        team.map(SoundBy::Player).or_else(|| (0..self.npcs.len()).find(|&i| {
            let n = &self.npcs[i];
            let excluded = if self.is_hostage(i) { def.not_hostages } else { def.not_terrorists };
            if excluded || n.removed || !n.in_play() {
                return false;
            }
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let up = if n.health.is_dead() { 0.0 } else { self.world.params().eye(terrorist::kneels(n.stance)) };
            on(feet, [feet[0], feet[1] + up, feet[2]])
        }).map(SoundBy::Npc))
    }

    /// What a plate does when it fires: what it names is set off and its text comes up, whoever stepped on it
    fn fire_plate(&mut self, i: usize, by: Option<SoundBy>, ev: &mut Vec<Event>) {
        ev.push(Event::Log(format!("t={:.2} plate {} stood on", self.time, self.plates[i].def.name)));
        if self.plate_sets_off {
            let def = self.plates[i].def.clone();
            for name in &def.objects {
                self.set_off_named(i, name, by, ev);
            }
            for name in &def.people {
                self.bring_into_play(name);
            }
        }
        let def = &self.plates[i].def;
        if !def.text.is_empty() && !def.text.eq_ignore_ascii_case("None") {
            ev.push(Event::PlateText(def.text.clone()));
        }
    }

    /// Plate `i` sets off the thing of this whole name: a door of the level is unlocked and toggled, an objective object that
    /// can be worked is done, another plate is switched off or on, a
    /// placed sound is stopped or started. A name of nothing does nothing
    fn set_off_named(&mut self, i: usize, name: &str, by: Option<SoundBy>, ev: &mut Vec<Event>) {
        if let Some(di) = (0..self.doors.len().min(self.door_states.len())).find(|&d| self.doors[d].name == name) {
            if self.plate_unlocks_door(di) {
                self.plate_presses_door(di, doornote::DoorBy::MissionPlate(i, by), by, ev);
            }
        } else if let Some(oi) = self.gadgets.objects.iter().position(|o| o.name == name && !o.wear.gone) {
            let o = &self.gadgets.objects[oi];
            if o.workable() {
                self.finish_object_work(None, oi, ev);
            }
        } else if let Some(p) = self.plates.iter_mut().find(|p| p.def.name == name) {
            p.armed = !p.armed;
        } else if let Some(k) = self.emitters.iter().position(|e| e.def.name == name) {
            self.toggle_sound(k, by, ev);
        }
    }

    /// The man of this Character Name, if he is not yet in the world, is brought into it: he alone, so no trigger plan of his
    /// team ever goes off for him. One down stays down, and one already in play is left as he is
    fn bring_into_play(&mut self, name: &str) {
        let Some(i) = self.npcs.iter().position(|n| n.name == name) else { return };
        let n = &self.npcs[i];
        if !n.inactive || n.removed || n.health.is_dead() {
            return;
        }
        self.wake_man(i);
        if let Some(mind) = self.npcs[i].mind.as_mut() {
            mind.trigger.fill(terrorist::Armed::Deleted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::characters::Npc;
    use super::*;
    use crate::collision::Params;

    const ON: V3 = [0.0, 0.0, 0.0];
    const OFF: V3 = [0.0, 0.0, -300.0];

    fn plate(pressure: bool) -> MissionPlate {
        MissionPlate { name: "p".into(), pressure, text: "Hello.txt".into(), at: ON, half: [50.0, 40.0, 50.0], ..Default::default() }
    }

    fn man(at: V3, terrorist: bool) -> Npc {
        Npc { pos: at, floor: at[1], name: "him".into(), terrorist, ..Default::default() }
    }

    fn floor_with(plates: Vec<MissionPlate>, npcs: Vec<Npc>) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, npcs);
        sim.add_player(OFF);
        sim.mission_plates = true;
        sim.set_mission_plates(plates);
        sim
    }

    /// The texts a tick brings up
    fn texts(sim: &mut Sim) -> Vec<String> {
        sim.tick(&[Input::default()], TICK).into_iter().filter_map(|e| match e { Event::PlateText(t) => Some(t), _ => None }).collect()
    }

    fn stand(sim: &mut Sim, at: V3) -> Vec<String> {
        sim.players[0].player.pos = at;
        texts(sim)
    }

    #[test]
    fn a_pressure_plate_says_its_text_once_at_each_entry() {
        let mut sim = floor_with(vec![plate(true)], Vec::new());
        assert!(stand(&mut sim, OFF).is_empty());
        assert_eq!(stand(&mut sim, ON), ["Hello.txt"]);
        assert!(stand(&mut sim, ON).is_empty(), "standing still");
        assert!(stand(&mut sim, OFF).is_empty(), "leaving");
        assert_eq!(stand(&mut sim, ON), ["Hello.txt"]);
    }

    #[test]
    fn a_plain_plate_says_its_text_once_for_the_mission() {
        let mut sim = floor_with(vec![plate(false)], Vec::new());
        assert_eq!(stand(&mut sim, ON), ["Hello.txt"]);
        assert!(stand(&mut sim, OFF).is_empty());
        assert!(stand(&mut sim, ON).is_empty());
    }

    #[test]
    fn a_man_the_player_does_not_play_sets_it_off_too_and_a_second_man_adds_nothing() {
        let mut sim = floor_with(vec![plate(true)], vec![man(ON, true)]);
        assert_eq!(texts(&mut sim), ["Hello.txt"]);
        assert!(stand(&mut sim, ON).is_empty(), "the second man");
        sim.npcs[0].pos = OFF;
        assert!(stand(&mut sim, ON).is_empty(), "still occupied");
        stand(&mut sim, OFF);
        // Another operative, one no one plays
        sim.add_player(ON).expect("room for him");
        sim.players[1].player.pos = ON;
        let both = [Input::default(); 2];
        assert!(sim.tick(&both, TICK).iter().any(|e| matches!(e, Event::PlateText(_))));
    }

    #[test]
    fn a_dead_body_on_the_plate_counts() {
        let mut body = man(ON, true);
        body.health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        let mut sim = floor_with(vec![plate(true)], vec![body]);
        assert_eq!(texts(&mut sim), ["Hello.txt"]);
    }

    #[test]
    fn the_plates_marks_keep_its_sides_off() {
        let mut team = plate(true);
        team.not_team = true;
        let mut sim = floor_with(vec![team], Vec::new());
        assert!(stand(&mut sim, ON).is_empty(), "not by team members");
        let mut others = plate(true);
        others.not_terrorists = true;
        let mut sim = floor_with(vec![others], vec![man(ON, true)]);
        assert!(texts(&mut sim).is_empty(), "not by terrorists");
        assert_eq!(stand(&mut sim, ON), ["Hello.txt"]);
    }

    #[test]
    fn a_man_brought_nowhere_yet_or_taken_away_does_not_count() {
        let mut away = man(ON, true);
        away.inactive = true;
        let mut gone = man(ON, true);
        gone.removed = true;
        let mut sim = floor_with(vec![plate(true)], vec![away, gone]);
        assert!(texts(&mut sim).is_empty());
    }

    #[test]
    fn no_text_file_says_nothing_and_the_rule_off_leaves_the_plates_alone() {
        let mut none = plate(true);
        none.text = "None".into();
        let mut empty = plate(true);
        empty.text = String::new();
        let mut sim = floor_with(vec![none, empty], Vec::new());
        assert!(stand(&mut sim, ON).is_empty());
        let mut sim = floor_with(vec![plate(true)], Vec::new());
        sim.mission_plates = false;
        assert!(stand(&mut sim, ON).is_empty());
    }

    #[test]
    fn the_obstacle_courses_start_plate_speaks_at_once_and_only_once() {
        let (map, mission) = ("data/map/m00/obstacle_course.map", "data/mission/m00_fm_obstacle_course.mis");
        if ![map, mission].iter().all(|p| std::path::Path::new(p).exists()) {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and the course is missing");
            return;
        }
        let plates = crate::mission::layout(std::path::Path::new(mission)).plates;
        let start = plates.iter().find(|p| p.name == "obstacle_start").expect("the start plate").clone();
        assert_eq!(plates.len(), 10);
        let level = Rc::new(crate::map::read(std::path::Path::new(map)).expect("the level loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([start.at[0], start.at[1], start.at[2]]);
        sim.load_surfaces(std::path::Path::new(map));
        sim.mission_plates = true;
        sim.set_mission_plates(plates);
        let said: Vec<String> = (0..60).flat_map(|_| texts(&mut sim)).collect();
        assert_eq!(said, ["ObstacleStart.txt"]);
        let file = crate::mission::text_of_plate("ObstacleStart.txt").expect("the course's text");
        assert!(file.starts_with("Welcome to the obstacle course."), "{file}");
    }

    /// A plain plate that names these
    fn naming(people: &[&str], objects: &[&str]) -> MissionPlate {
        let of = |n: &[&str]| n.iter().map(|s| s.to_string()).collect();
        MissionPlate { text: "None".into(), people: of(people), objects: of(objects), ..plate(false) }
    }

    fn with_door(sim: &mut Sim) {
        let mut door = super::super::tests::demo_door([0.0, 0.0, 200.0]);
        door.name = "01_door".into();
        sim.doors.push(door);
        sim.door_states.push(DoorState::default());
        sim.gadgets.locked.push(0);
    }

    #[test]
    fn a_plate_unlocks_and_toggles_the_door_it_names_at_each_entry_only() {
        let mut sim = floor_with(vec![MissionPlate { pressure: true, ..naming(&[], &["01_door"]) }], Vec::new());
        sim.plate_sets_off = true;
        with_door(&mut sim);
        stand(&mut sim, ON);
        assert!(sim.door_states[0].opening && sim.gadgets.locked.is_empty());
        stand(&mut sim, ON);
        for _ in 0..60 {
            stand(&mut sim, OFF);
        }
        assert!(sim.door_states[0].opening, "leaving does nothing");
        stand(&mut sim, ON);
        assert!(!sim.door_states[0].opening, "the next entry shuts it");
    }

    #[test]
    fn a_plate_does_the_objective_object_it_names_with_no_man_working() {
        let switch = |name: &str, active| crate::gadget::MissionObject {
            action: "Switch".into(), name: name.into(), model: "s.mso".into(), pos: [0.0, 100.0, 500.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec!["mine".into()], done: false, minimum: None, skill: None, active, done_sound: Some("done.wav".into()), destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None,
        };
        let mine = crate::gadget::MissionObject { active: false, linked: Vec::new(), ..switch("mine", false) };
        let mut sim = floor_with(vec![naming(&[], &["end_switch", "asleep_switch"])], Vec::new());
        sim.plate_sets_off = true;
        sim.gadgets.objects = vec![switch("end_switch", true), mine, switch("asleep_switch", false)];
        sim.players[0].player.pos = ON;
        let events = sim.tick(&[Input::default()], TICK);
        let done: Vec<bool> = sim.gadgets.objects.iter().map(|o| o.done).collect();
        assert_eq!(done, [true, false, false], "one that cannot be worked stays");
        assert!(sim.gadgets.objects[1].active, "the linked one");
        assert!(events.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "done.wav")));
    }

    /// A man of a team that starts inactive, with a trigger plan of the team's
    fn sleeper(name: &str) -> Npc {
        use crate::mission::{Condition, Plan, Reaction};
        let reaction = Reaction { name: "r".into(), priority: 1, only: false, when: Vec::<Condition>::new(), plan: Plan::default() };
        let orders = super::super::terrorist::Orders { reactions: vec![reaction], ..Default::default() };
        let mind = super::super::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3).with_orders(0, Rc::new(orders));
        Npc { team_off: Some("support".into()), name: name.into(), mind: Some(mind), ..man([0.0, 0.0, 300.0], true) }
    }

    #[test]
    fn a_plate_wakes_the_man_it_names_but_not_his_team() {
        use super::super::terrorist::Armed;
        let mut sim = floor_with(vec![naming(&["support_1", "nobody", "down", "Tower 01"], &[])], vec![sleeper("support_1"), sleeper("support_2"), sleeper("down"), sleeper("Tower 01-01")]);
        sim.npcs[2].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        sim.plate_sets_off = true;
        sim.set_vehicle_rule(true);
        stand(&mut sim, ON);
        let asleep: Vec<bool> = sim.npcs.iter().map(|n| n.inactive).collect();
        assert_eq!(asleep, [false, true, true, true]);
        let man = &sim.npcs[0];
        assert!(man.woken && man.stance == Some(crate::mission::Stance::Stand));
        assert_eq!(man.mind.as_ref().unwrap().trigger, [Armed::Deleted], "no trigger plan of his team fires");
    }

    #[test]
    fn a_man_already_in_play_is_left_alone() {
        let mut hurt = man([0.0, 0.0, 300.0], true);
        hurt.name = "him".into();
        hurt.health.hp -= 1.0;
        let hp = hurt.health.hp;
        let mut sim = floor_with(vec![naming(&["him"], &[])], vec![hurt]);
        sim.plate_sets_off = true;
        sim.set_vehicle_rule(true);
        stand(&mut sim, ON);
        assert_eq!(sim.npcs[0].health.hp, hp);
        assert!(!sim.npcs[0].woken);
    }

    #[test]
    fn a_plate_named_by_another_is_switched_off_and_on() {
        let other = MissionPlate { name: "other".into(), pressure: true, at: [0.0, 0.0, 300.0], ..plate(true) };
        let mut sim = floor_with(vec![MissionPlate { pressure: true, ..naming(&[], &["other"]) }, other], Vec::new());
        sim.plate_sets_off = true;
        stand(&mut sim, ON);
        assert!(stand(&mut sim, [0.0, 0.0, 300.0]).is_empty(), "switched off");
        stand(&mut sim, OFF);
        stand(&mut sim, ON);
        stand(&mut sim, OFF);
        assert_eq!(stand(&mut sim, [0.0, 0.0, 300.0]), ["Hello.txt"], "and on again");
    }

    #[test]
    fn with_the_rule_off_a_plate_sets_nothing_off() {
        let mut sim = floor_with(vec![naming(&["support_1"], &["01_door"])], vec![sleeper("support_1")]);
        with_door(&mut sim);
        sim.set_vehicle_rule(true);
        stand(&mut sim, ON);
        assert!(sim.npcs[0].inactive && !sim.door_states[0].opening);
    }

    /// A shipped mission as the server builds it, the player well away; none without the game's files
    fn shipped(map: &str, mission: &str) -> Option<Sim> {
        if ![map, mission].iter().all(|p| std::path::Path::new(p).exists()) {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} or {mission} is missing");
            return None;
        }
        let model = "data/character/team_hrt/blue_M_a.CRP".to_string();
        let setup = crate::net::proto::Setup { map: map.to_string(), model, mission: Some(mission.to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
        sim.god = true;
        Some(sim)
    }

    fn at_plate(sim: &Sim, name: &str) -> V3 {
        sim.plates.iter().find(|p| p.def.name == name).expect(name).def.at
    }

    fn put_npc(sim: &mut Sim, i: usize, at: V3) {
        (sim.npcs[i].pos[0], sim.npcs[i].floor, sim.npcs[i].pos[2]) = (at[0], at[1], at[2]);
    }

    #[test]
    fn a_team_man_on_cl14s_plate_brings_out_the_hidden_men_and_a_terrorist_does_not() {
        let Some(mut sim) = shipped("data/map/cl14/cl14.map", "data/mission/CL14_HRCHARD.mdf") else { return };
        let support: Vec<usize> = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].name.starts_with("support_")).collect();
        assert_eq!(support.len(), 3);
        assert!(support.iter().all(|&i| sim.npcs[i].inactive));
        let at = at_plate(&sim, "trigger2");
        let other = (0..sim.npcs.len()).find(|&i| !sim.npcs[i].inactive).unwrap();
        put_npc(&mut sim, other, at);
        sim.add_player([at[0] + 2000.0, at[1], at[2]]);
        texts(&mut sim);
        assert!(support.iter().all(|&i| sim.npcs[i].inactive), "a terrorist sets it off for no one");
        sim.players[0].player.pos = at;
        texts(&mut sim);
        assert!(support.iter().all(|&i| !sim.npcs[i].inactive));
    }

    #[test]
    fn a_terrorist_on_bt04s_window_plate_opens_the_window_doors() {
        let Some(mut sim) = shipped("data/map/bt04/bt04.map", "data/mission/BT04_ASLHard.mdf") else { return };
        let doors: Vec<usize> = ["38_door02", "38_door03"].iter().map(|n| sim.doors.iter().position(|d| d.name == *n).expect(n)).collect();
        let at = at_plate(&sim, "Windowwww");
        let was: Vec<bool> = doors.iter().map(|&d| sim.door_states[d].opening).collect();
        put_npc(&mut sim, 0, at);
        sim.add_player([at[0] + 2000.0, at[1], at[2]]);
        texts(&mut sim);
        for (&d, was) in doors.iter().zip(was) {
            assert_eq!(sim.door_states[d].opening, !was, "{}", sim.doors[d].name);
        }
    }

    #[test]
    fn cl16s_final_switch_plate_does_the_end_switch() {
        let mission = "data/mission/CL16_ASLHARD.mdf";
        let Some(mut sim) = shipped("data/map/cl16/cl16.map", mission) else { return };
        sim.gadgets.objects = crate::gadget::read_objects(std::path::Path::new(mission));
        let at = at_plate(&sim, "finalswitch");
        sim.add_player(at);
        texts(&mut sim);
        assert!(sim.gadgets.objects.iter().any(|o| o.name == "endswitch" && o.done));
    }
}
