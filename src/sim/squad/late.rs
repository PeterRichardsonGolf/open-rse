//! The end of a mission that is only watched, once every team has carried out its plan and the mission still goes on (the `watch_late_finish` setting).
//! A plan is written for a player who does the rest himself. With no one playing, the teams do it: they search the level for
//! the terrorists left, fetch the hostages no one has come for, and take those who follow them to the extraction zone.

use super::*;
use crate::objectives::{Kind, State, Test};
use crate::plan::{RoeMode, Step};
use crate::sim::rules::Care;
use super::search_run::hostages_with;

/// Seconds the last plan has been over before the teams go on by themselves
const LATE_AFTER: f32 = 10.0;
/// Seconds between two looks at what each team does next
const LATE_EVERY: f32 = 5.0;
/// Seconds a team has for one errand before it is given up, and seconds until a given up one is tried again
const ERRAND_FOR: f32 = 180.0;
const LATE_AGAIN: f32 = 120.0;
/// Seconds without the leader getting `LATE_MOVED` further before the point he goes to is left for the next
const LATE_STANDS: f32 = 10.0;
const LATE_MOVED: f32 = 100.0;
/// How far from a hostage the points round him are
const ROUND_HIM: f32 = 150.0;

/// Something the mission's goals still ask for, that one team goes and does
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Errand {
    /// An object to work, by its name
    Object(String),
    /// A hostage to take along, by his place in the rules' list
    Hostage(usize),
    /// The team itself to the extraction zone (one for each team)
    Out(usize),
}

impl Squad {
    /// Turns the late finish on or off (the `watch_late_finish` setting)
    pub fn set_late_finish(&mut self, on: bool) {
        self.late_finish = on;
    }

    /// What the teams do once all their plans are over, looked at now and then while the game is only watched. In a game several
    /// play, a team a player leads is his: it is neither sent nor waited for
    pub(super) fn finish_late(&mut self, sim: &mut Sim) {
        // Where a player is to order the search, nobody goes before he has
        if !self.late_finish || !self.observing || (self.search_on_order && !self.search_ordered) {
            self.late_next = None;
            self.late_on = false;
            return;
        }
        let now = sim.time;
        if !self.late_on && !self.others.iter().all(|t| t.led.is_some() || t.up(sim).is_empty() || t.team.plan_over()) {
            self.late_next = None;
            return;
        }
        if now < *self.late_next.get_or_insert(now + LATE_AFTER) {
            return;
        }
        self.late_on = true;
        self.late_next = Some(now + LATE_EVERY);
        self.late_given_up.retain(|g| now < g.1);
        let wants = self.late_wants(sim);
        for t in &mut self.others {
            if t.led.is_some() {
                t.late_errand = None;
            }
            if let Some((what, until)) = t.late_errand.clone() {
                // An errand that is done, or that has come to nothing, is let go: the next one is looked for
                if now >= until {
                    self.late_given_up.push((what.clone(), now + LATE_AGAIN));
                }
                if now >= until || !wants.contains(&what) || t.up(sim).is_empty() {
                    t.late_errand = None;
                }
            }
        }
        // While terrorists are up one team at least looks for them, unless there is only one
        let up = self.others.iter().filter(|t| t.led.is_none() && !t.up(sim).is_empty()).count();
        let most = if Squad::terrorists_up(sim) > 0 { up.saturating_sub(1).max(1) } else { up };
        let mut begun = false;
        for k in 0..self.others.len() {
            if self.others[k].led.is_some() || self.others[k].up(sim).is_empty() {
                continue;
            }
            let on_errands = self.others.iter().filter(|t| t.late_errand.is_some()).count();
            if self.others[k].late_errand.is_none() && on_errands < most {
                let next = wants.iter().find(|w| !self.late_given_up.iter().any(|g| g.0 == **w) && !self.others.iter().any(|t| t.late_errand.as_ref().is_some_and(|e| e.0 == **w)));
                self.others[k].late_errand = next.map(|w| (w.clone(), now + ERRAND_FOR));
            }
            begun |= self.others[k].finish_team(sim, &wants);
        }
        if begun {
            self.keep_sweep(sim);
        }
    }

    /// What the mission's own goals still ask for that a team can go and do, in the goals' order
    fn late_wants(&self, sim: &Sim) -> Vec<Errand> {
        let Some(rules) = sim.rules.as_ref() else { return Vec::new() };
        let mut wants = Vec::new();
        for (_, goal, state) in rules.tracker.real_goals() {
            if state != State::Pending {
                continue;
            }
            match (&goal.test, goal.kind()) {
                (Test::Object { name, .. }, _) => wants.push(Errand::Object(name.clone())),
                (test, Kind::RescueHostages | Kind::ActorExtracted) => {
                    for (k, h) in rules.hostages.iter().enumerate() {
                        let Some(n) = sim.npcs.get(h.npc).filter(|n| !n.health.is_dead()) else { continue };
                        let asked = match test {
                            Test::Actor { name, .. } => n.name.eq_ignore_ascii_case(name),
                            _ => true,
                        };
                        if asked && h.care == Care::Waiting {
                            wants.push(Errand::Hostage(k));
                        }
                    }
                }
                _ => {}
            }
        }
        // The team's own way out comes last, when nothing else is asked
        let left = |kind: Kind| rules.tracker.real_goals().iter().any(|(_, g, s)| *s == State::Pending && g.kind() == kind);
        if left(Kind::TeamExtraction) && rules.tracker.real_goals().iter().all(|(_, g, s)| *s != State::Pending || g.kind() == Kind::TeamExtraction) {
            wants.extend((0..self.others.len()).map(Errand::Out));
        }
        wants
    }

    /// Has the team do its errand, take those with it to the extraction zone, or search. True when it began to search
    fn finish_team(&mut self, sim: &mut Sim, wants: &[Errand]) -> bool {
        let slots: Vec<usize> = self.members.iter().map(|m| m.slot).collect();
        let zone = sim.rules.as_ref().and_then(|r| r.extraction);
        let following = !hostages_with(sim, &slots).is_empty();
        let errand = self.late_errand.as_ref().map(|e| e.0.clone()).filter(|e| wants.contains(e));
        let (spots, escort) = match (&errand, zone) {
            // They walk about in the zone until those behind are in it too
            (_, Some(z)) if following => (zone_spots(&z).to_vec(), true),
            (Some(Errand::Out(_)), Some(z)) => (zone_spots(&z).to_vec(), false),
            (Some(Errand::Hostage(k)), _) => {
                let Some(n) = sim.rules.as_ref().and_then(|r| r.hostages.get(*k)).and_then(|h| sim.npcs.get(h.npc)) else { return false };
                (round_spots(sim, n), true)
            }
            (Some(Errand::Object(name)), _) => {
                if !matches!(self.team.current(), Some(Step::ManipulateObject { name: n }) if n == name) {
                    self.let_go(sim);
                    self.push_front(Step::ManipulateObject { name: name.clone() });
                    self.note_team(sim, "LateFinish", "object", name.clone());
                }
                return false;
            }
            _ => return self.search_late(sim),
        };
        // To the first of them, then on to the next each time one is reached
        let at = spots.iter().position(|&p| matches!(self.order, Order::Go { point, .. } if point == p));
        let Some(feet) = self.up(sim).first().map(|&s| sim.players[s].player.pos) else { return false };
        let stands = match self.late_from {
            Some((from, since)) if at.is_some() && dist3(from, feet) < LATE_MOVED => sim.time - since >= LATE_STANDS,
            _ => {
                self.late_from = Some((feet, sim.time));
                false
            }
        };
        let point = match (at, self.order) {
            (Some(k), Order::Go { reached, .. }) if reached || stands => spots[(k + 1) % spots.len()],
            (Some(_), _) => return false,
            (None, _) => spots[0],
        };
        self.late_from = Some((feet, sim.time));
        self.let_go(sim);
        // A hostage comes only with a team on the Escort rule
        if escort {
            self.team.mode = RoeMode::Escort;
        }
        self.order = Order::Go { point, reached: false };
        self.note_team(sim, "LateFinish", "go", format!("errand={errand:?} following={following}"));
        false
    }

    /// What the team was at is dropped: its search, and the steps left of its plan
    fn let_go(&mut self, sim: &mut Sim) {
        if self.team.search.is_some() {
            self.finish_search_by_order(sim);
        }
        self.end_plan();
    }

    fn search_late(&mut self, sim: &mut Sim) -> bool {
        if self.team.search.is_some() {
            return false;
        }
        self.end_plan();
        let text = self.begin_search(sim, false);
        self.note_team(sim, "LateFinish", "search", text);
        self.team.search.is_some()
    }

    /// The post a plan ends with is left
    fn end_plan(&mut self) {
        self.cancel_orders();
        self.pause_plan();
        self.team.queue.clear();
    }
}

/// The middle of a zone, and the points halfway from it to each corner
fn zone_spots(z: &crate::mission::Zone) -> [V3; 5] {
    let c = z.center();
    let at = |x: f32, y: f32| [(c[0] + x) / 2.0, c[1], (c[2] + y) / 2.0];
    [c, at(z.min[0], z.min[2]), at(z.max[0], z.max[2]), at(z.min[0], z.max[2]), at(z.max[0], z.min[2])]
}

/// Points round a hostage that can be walked to from him, in front of him first: he goes along only with a man he sees
fn round_spots(sim: &Sim, n: &crate::sim::Npc) -> Vec<V3> {
    let at = [n.pos[0], n.floor, n.pos[2]];
    let (sin, cos) = n.yaw.to_radians().sin_cos();
    let (f, r) = ([sin * ROUND_HIM, cos * ROUND_HIM], [cos * ROUND_HIM, -sin * ROUND_HIM]);
    let by = |x: f32, z: f32| [at[0] + x, at[1], at[2] + z];
    let round = [by(f[0], f[1]), at, by(r[0], r[1]), by(-r[0], -r[1]), by(-f[0], -f[1])];
    round.into_iter().filter(|&p| p == at || direct_clear(sim, at, p)).collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{HUMAN, room, stand};
    use super::*;
    use crate::mission::Zone;
    use crate::sim::TICK;
    use crate::sim::rules::{MissionRules, Role};

    const RESCUE: &str = "HUMAN_CLASS_CONDITION HOSTAGES\nDESCRIPTION VC_GEN_RESCUE_ALL_HOSTAGES\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n";

    fn spend(sim: &mut Sim, squad: &mut Squad, seconds: f32) {
        for _ in 0..(seconds / TICK).round() as usize {
            let input = stand(sim);
            squad.tick(sim, HUMAN, input);
        }
    }

    /// The box room, two mates beside the player, with `plan`
    fn ready(plan: &[Step]) -> (Sim, Squad) {
        let (mut sim, mut squad) = room(2);
        sim.team_search = true;
        sim.rooms_fully_seen = true;
        squad.set_plan(0, plan, false);
        squad.set_late_finish(true);
        (sim, squad)
    }

    fn searched(squad: &Squad) -> bool {
        squad.events.iter().any(|e| matches!(e, AiEvent::Team { step, what: "start", .. } if step == "Search"))
    }

    #[test]
    fn watched_teams_whose_plans_are_over_search() {
        let (mut sim, mut squad) = ready(&[]);
        squad.observe(&mut sim, HUMAN).unwrap();
        spend(&mut sim, &mut squad, LATE_AFTER - 1.0);
        assert!(!searched(&squad), "not at once");
        spend(&mut sim, &mut squad, 2.0);
        assert!(searched(&squad));
    }

    #[test]
    fn nobody_searches_with_a_plan_under_way_a_player_or_the_setting_off() {
        let (mut sim, mut squad) = ready(&[Step::WaitFor { code: 0 }]);
        squad.observe(&mut sim, HUMAN).unwrap();
        spend(&mut sim, &mut squad, LATE_AFTER + 5.0);
        assert!(!searched(&squad), "a team waits for its go code");
        let (mut sim, mut squad) = ready(&[]);
        spend(&mut sim, &mut squad, LATE_AFTER + 5.0);
        assert!(!searched(&squad), "the player leads");
        let (mut sim, mut squad) = ready(&[]);
        squad.set_late_finish(false);
        squad.observe(&mut sim, HUMAN).unwrap();
        spend(&mut sim, &mut squad, LATE_AFTER + 5.0);
        assert!(!searched(&squad), "the setting is off");
    }

    #[test]
    fn with_no_terrorist_up_a_team_brings_the_hostage_out() {
        let (mut sim, mut squad) = ready(&[]);
        let me = sim.players[HUMAN].player.pos;
        sim.npcs = vec![crate::sim::Npc { pos: [0.0, 0.0, -250.0], stance: Some(crate::mission::Stance::Kneel), name: "Hostage1".into(), ..Default::default() }];
        let zone = Zone::new([-100.0, 0.0, 300.0], [100.0, 0.0, 450.0]);
        sim.start_rules(MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(RESCUE), vec![Role::Hostage], Some(zone)));
        assert!(!zone.contains(me));
        squad.observe(&mut sim, HUMAN).unwrap();
        spend(&mut sim, &mut squad, LATE_AFTER + 60.0);
        let team = squad.teams().find(|t| !t.members.is_empty()).unwrap();
        assert_eq!(team.team.mode, RoeMode::Escort);
        assert_eq!(sim.rules.as_ref().unwrap().hostages[0].care, Care::Out, "hostage at {:?}, men at {:?}", sim.npcs[0].pos, sim.players.iter().map(|p| p.player.pos).collect::<Vec<_>>());
    }

    #[test]
    fn a_watched_search_knows_where_the_last_terrorists_are() {
        let (mut sim, mut squad) = ready(&[]);
        squad.search_known = true;
        squad.search_blind = true;
        sim.npcs = vec![super::super::tests::terrorist_at([300.0, 0.0, 300.0])];
        squad.observe(&mut sim, HUMAN).unwrap();
        spend(&mut sim, &mut squad, LATE_AFTER + 2.0);
        assert!(searched(&squad));
        assert!(squad.events.iter().any(|e| matches!(e, AiEvent::Team { step, what: "known" | "hot", .. } if step == "Search")));
    }

    const OBJECT: &str = "OBJECT_CONDITION\nDESCRIPTION VC_SWITCH\nGOAL_TYPE PRIMARY_GOAL\nOBJECT Keyboard\nRESULT SUCCESS\n";
    const TEAM_OUT: &str = "HUMAN_CLASS_CONDITION TEAM_MEMBERS\nDESCRIPTION VC_OUT\nGOAL_TYPE PRIMARY_GOAL\nHAS_REACHED_EXTRACTION_ZONE 1\nNUMBER ALL\nRESULT PARTIAL_SUCCESS\n";

    /// Watched, with a hostage who kneels in the room, a terrorist where `terrorist` says and the goals of `text`
    fn with_goals(text: &str, terrorist: Option<V3>) -> (Sim, Squad) {
        let (mut sim, mut squad) = ready(&[]);
        sim.npcs = vec![crate::sim::Npc { pos: [0.0, 0.0, -250.0], stance: Some(crate::mission::Stance::Kneel), name: "Hostage1".into(), ..Default::default() }];
        let mut roles = vec![Role::Hostage];
        if let Some(at) = terrorist {
            sim.npcs.push(super::super::tests::terrorist_at(at));
            roles.push(Role::Terrorist);
        }
        let zone = Zone::new([-100.0, 0.0, 300.0], [100.0, 0.0, 450.0]);
        sim.start_rules(MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(text), roles, Some(zone)));
        squad.observe(&mut sim, HUMAN).unwrap();
        (sim, squad)
    }

    fn outcome(sim: &Sim) -> crate::objectives::Outcome {
        sim.mission_status().unwrap().outcome
    }

    #[test]
    fn an_object_that_is_a_goal_is_worked_and_a_hostage_who_is_none_is_left() {
        let (mut sim, mut squad) = with_goals(OBJECT, None);
        sim.mission_objects = true;
        for p in &mut sim.players {
            p.electronics = 100.0;
        }
        sim.gadgets.objects.push(crate::gadget::MissionObject {
            action: "Download Files".into(), name: "Keyboard".into(), model: "keyboard.mso".into(), pos: [0.0, 100.0, 0.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec![],
            done: false, minimum: Some(1.0), skill: Some(crate::mission::MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None });
        spend(&mut sim, &mut squad, LATE_AFTER + 30.0);
        assert_eq!(outcome(&sim), crate::objectives::Outcome::Complete);
        assert_eq!(sim.rules.as_ref().unwrap().hostages[0].care, Care::Waiting);
    }

    /// Two objects to work, the second marked failed once the first is worked, as the painting marks the console
    const MARKED: &str = "OBJECT_CONDITION\nDESCRIPTION PAINTING\nGOAL_TYPE PRIMARY_GOAL\nOBJECT Painting\nRESULT PARTIAL_SUCCESS\n\
        OBJECT_CONDITION\nDESCRIPTION CONSOLE\nGOAL_TYPE PRIMARY_GOAL\nOBJECT Keyboard\nRESULT PARTIAL_SUCCESS\nFAILS_CONDITION 0 1\n";

    #[test]
    fn a_goal_that_reads_failed_but_can_be_done_is_still_worked_by_both_ais() {
        for ai in [crate::sim::squad::elite::RainbowAi::Original, crate::sim::squad::elite::RainbowAi::Elite] {
            let (mut sim, mut squad) = with_goals(MARKED, None);
            squad.set_ai(ai, 1);
            sim.mission_objects = true;
            for p in &mut sim.players {
                p.electronics = 100.0;
            }
            sim.gadgets.objects.push(crate::gadget::MissionObject {
                action: "Download Files".into(), name: "Keyboard".into(), model: "keyboard.mso".into(), pos: [0.0, 100.0, 0.0], turn: [0.0, 0.0, 0.0, 1.0], linked: vec![],
                done: false, minimum: Some(1.0), skill: Some(crate::mission::MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None });
            sim.objective_event("Painting");
            spend(&mut sim, &mut squad, LATE_AFTER + 30.0);
            assert_eq!(outcome(&sim), crate::objectives::Outcome::Complete, "{ai:?}");
        }
    }

    #[test]
    fn a_hostage_who_is_a_goal_is_fetched_with_a_terrorist_still_up() {
        let (mut sim, mut squad) = with_goals(RESCUE, Some([20000.0, 0.0, 20000.0]));
        spend(&mut sim, &mut squad, LATE_AFTER + 60.0);
        assert_eq!(outcome(&sim), crate::objectives::Outcome::Complete, "{:?}", sim.rules.as_ref().unwrap().hostages[0].care);
    }

    #[test]
    fn a_hostage_who_looks_the_other_way_is_gone_round_to_his_face() {
        for yaw in [0.0, 90.0, 180.0, 270.0] {
            let (mut sim, mut squad) = with_goals(RESCUE, None);
            sim.npcs[0].pos = [0.0, 0.0, 0.0];
            sim.npcs[0].yaw = yaw;
            sim.escort_sight = true;
            spend(&mut sim, &mut squad, LATE_AFTER + 90.0);
            assert_eq!(outcome(&sim), crate::objectives::Outcome::Complete, "{yaw}: {:?}", sim.rules.as_ref().unwrap().hostages[0].care);
        }
    }

    #[test]
    fn the_team_goes_out_when_that_is_all_that_is_left() {
        let (mut sim, mut squad) = with_goals(TEAM_OUT, None);
        // Room for the three of them, one behind the other
        sim.rules.as_mut().unwrap().extraction = Some(Zone::new([-200.0, 0.0, 50.0], [200.0, 0.0, 450.0]));
        spend(&mut sim, &mut squad, LATE_AFTER + 40.0);
        assert_eq!(outcome(&sim), crate::objectives::Outcome::Complete, "{:?}", sim.players.iter().map(|p| p.player.pos).collect::<Vec<_>>());
    }

    #[test]
    fn a_point_he_cannot_come_to_is_left_for_the_next() {
        let (mut sim, mut squad) = with_goals(RESCUE, None);
        // The zone's middle is off the level; only its low corner is on it
        let c = sim.npcs[0].pos;
        sim.rules.as_mut().unwrap().extraction = Some(Zone::new([c[0] - 100.0, 0.0, 0.0], [c[0] + 100.0, 0.0, 6000.0]));
        let inside = |p: V3| p[2] > 0.0 && p[2] < 6000.0;
        assert!(!inside(sim.players[HUMAN].player.pos));
        spend(&mut sim, &mut squad, LATE_AFTER + 60.0);
        let points: Vec<String> = squad.events.iter().filter_map(|e| match e {
            AiEvent::Team { step, what: "go", detail, .. } if step == "LateFinish" && detail.contains("following=true") => Some(detail.clone()),
            _ => None,
        }).collect();
        assert!(points.len() >= 3, "{points:?}");
    }
}
