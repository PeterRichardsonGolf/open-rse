//! The plans made for the same map's other mission types, offered beside a mission's own (the setting
//! `map_plans`, an addition), and what is done to one so this mission can play it.

use std::sync::atomic::{AtomicBool, Ordering};

use super::Plan;
use crate::mission::Zone;

static ON: AtomicBool = AtomicBool::new(true);

/// The setting `map_plans` as this process has it (the planning pages read it)
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The kind of mission a mission file line is for: its extension, lower case
pub fn kind(line: &str) -> String {
    base_name(line).rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// The last part of a path as a plan names it
fn base_name(line: &str) -> &str {
    line.rsplit(['/', '\\']).next().unwrap_or(line)
}

/// Whether a plan with the header `head` is of the map `map` in the folder `dir` and made for another kind of
/// mission than the mission file line `line`
pub fn other_type(head: &(String, String, String), map: &str, dir: &str, line: &str) -> bool {
    let stem = |s: &str| base_name(s).rsplit_once('.').map_or(base_name(s), |(s, _)| s).to_ascii_lowercase();
    stem(&head.0) == stem(map) && base_name(&head.1).eq_ignore_ascii_case(base_name(dir)) && kind(&head.2) != kind(line)
}

/// How far apart teams that share a zone start, as a part of its longer side (par+: launcher_free_start)
const SHARE_STEP: f32 = 0.2;

/// A start for a team in the first of `zones` with the fewest teams of `plan`; None when there is no zone. The point is
/// the zone's centre at its floor, the heading 0. A team that shares the zone stands beside the others, to one side of
/// the middle and the other in turn along the zone's longer side
pub fn free_start(plan: &Plan, zones: &[Zone]) -> Option<([f32; 3], i32)> {
    let taken = |z: &Zone| plan.teams.iter().filter(|t| t.starts.iter().any(|(at, _)| z.contains(*at))).count();
    let zone = zones.iter().min_by_key(|z| taken(z))?;
    let c = zone.center();
    let n = taken(zone);
    let side = if n % 2 == 1 { 1.0 } else { -1.0 };
    let off = side * n.div_ceil(2) as f32 * SHARE_STEP;
    let (wide, deep) = (zone.max[0] - zone.min[0], zone.max[2] - zone.min[2]);
    let (x, z) = if wide >= deep { (off * wide, 0.0) } else { (0.0, off * deep) };
    Some(([c[0] + x, zone.min[1], c[2] + z], 0))
}

/// par+: launcher_free_start
/// The squad of `plan` on a map it was not made for: its men and their gear, every team without orders and starting in
/// `zone` at the height `floor`
pub fn squad_in(mut plan: Plan, zone: &Zone, floor: f32) -> Plan {
    for team in &mut plan.teams {
        team.starts.clear();
        team.steps.clear();
        team.orders.clear();
    }
    let mut zone = *zone;
    zone.min[1] = floor;
    zone.max[1] = zone.max[1].max(floor);
    for i in 0..plan.teams.len() {
        if !plan.members.iter().any(|m| m.team == plan.teams[i].number as i32) {
            continue;
        }
        let start = free_start(&plan, std::slice::from_ref(&zone));
        plan.teams[i].starts.extend(start);
    }
    plan
}

/// Keeps one man of the plan: its own (the avatar), else the first of its first team
fn keep_one(plan: &mut Plan) {
    let one = plan.members.iter().find(|m| m.avatar).or_else(|| plan.members.iter().filter(|m| m.team >= 0).min_by_key(|m| (m.team, m.slot))).cloned();
    plan.members = one.into_iter().map(|m| crate::plan::Member { avatar: true, slot: 0, ..m }).collect();
}

/// Makes `plan`, shipped for another kind of mission on this map, one of the mission whose mission file line is
/// `line`. `alone`: the mission takes one operative. A team with men whose starts are all outside this mission's
/// insertion `zones` is moved into one of them when `relocate`, else the plan cannot be played
pub fn adopt(plan: &mut Plan, line: &str, zones: &[Zone], alone: bool, relocate: bool) -> Result<(), String> {
    plan.mission = line.to_string();
    if alone {
        keep_one(plan);
    }
    if zones.is_empty() {
        return Ok(());
    }
    let inside = |at: [f32; 3]| zones.iter().any(|z| z.contains(at));
    let mut out = Vec::new();
    for (i, team) in plan.teams.iter_mut().enumerate() {
        if team.starts.is_empty() || !plan.members.iter().any(|m| m.team == team.number as i32) {
            continue;
        }
        if team.starts.iter().any(|(at, _)| inside(*at)) {
            team.starts.retain(|(at, _)| inside(*at));
        } else if relocate {
            team.starts.clear();
            out.push(i);
        } else {
            return Err("It starts outside this mission's insertion zones".to_string());
        }
    }
    // In team order, each into a zone no team starts in yet
    out.sort_by_key(|&i| plan.teams[i].number);
    for i in out {
        let start = free_start(plan, zones);
        plan.teams[i].starts.extend(start);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(map: &str, dir: &str, line: &str) -> (String, String, String) {
        (map.into(), dir.into(), line.into())
    }

    #[test]
    fn teams_that_share_the_one_zone_start_side_by_side_in_it() {
        let zone = Zone { min: [29850.0, 32147.0, 31700.0], max: [30950.0, 32147.0, 32240.0] };
        let mut plan = Plan::default();
        for number in 0..4 {
            let start = free_start(&plan, std::slice::from_ref(&zone)).unwrap();
            plan.teams.push(crate::plan::Team { number, starts: vec![start], ..Default::default() });
        }
        let at: Vec<[f32; 3]> = plan.teams.iter().map(|t| t.starts[0].0).collect();
        assert_eq!(at[0], [30400.0, 32147.0, 31970.0], "the first team has the middle");
        for (i, a) in at.iter().enumerate() {
            assert!(zone.contains(*a), "{a:?}");
            // A team stands two metres wide
            assert!(at[..i].iter().all(|b| (a[0] - b[0]).hypot(a[2] - b[2]) > 200.0), "{at:?}");
        }
    }

    #[test]
    fn a_plans_squad_goes_to_another_map_with_its_gear_and_no_orders() {
        let before = plan();
        let zone = Zone::new([2000.0, 90.0, 2000.0], [3000.0, 400.0, 2400.0]);
        let moved = squad_in(before.clone(), &zone, -50.0);
        assert_eq!(moved.members, before.members);
        for t in &moved.teams {
            assert!(t.orders.is_empty() && t.steps.is_empty(), "team {}", t.number);
            assert_eq!(t.starts.len(), 1, "team {}", t.number);
            assert_eq!(t.starts[0].0[1], -50.0, "on the floor");
        }
        assert_ne!(moved.teams[0].starts[0].0, moved.teams[1].starts[0].0);
        let start = moved.start(crate::plan::StartRule::live(1)).expect("a start");
        assert_eq!(start.teams.len(), 2);
    }

    #[test]
    fn a_plan_of_the_same_map_for_another_kind_of_mission_is_another_type() {
        assert_eq!(kind("mission\\CL10_HRC.HRC"), "hrc");
        let yes = |h: (String, String, String)| other_type(&h, "cl10", "CL10", "CL10.mis");
        assert!(yes(head("CL10.map", "cl10", "CL10_HRC.HRC")));
        assert!(yes(head("maps\\cl10.map", "x\\CL10", "CL10_THT.tht")));
        assert!(!yes(head("CL10.map", "CL10", "CL10.MIS")), "the same kind");
        assert!(!yes(head("CL09.map", "CL10", "CL10_HRC.HRC")), "another map");
        assert!(!yes(head("CL10.map", "sp07", "CL10_THT.tht")), "another folder");
    }

    const PLAN: &str = "a.map\nA\nA_HRC.hrc\n3\n\"T0\" \"One, A\" \"x\" 0 x.bmp x.act ai 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a\"\n\n\"T1\" \"Two, B\" \"x\" 0 x.bmp x.act avatar 1 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a\"\n\n\"T2\" \"Three, C\" \"x\" 0 x.bmp x.act ai 1 1 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a\"\n\nA_HRC.hrc\n2\n\n0\n1\n5 0 5 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n\n1\n2\n500 0 500 0\n1005 0 1005 7\nBeginPlan\nMoveTo 4 5 6 0\nEndPlan\n";

    fn plan() -> Plan {
        crate::plan::parse(PLAN).unwrap()
    }

    fn zones() -> [Zone; 2] {
        [Zone::new([0.0, 0.0, 0.0], [10.0, 0.0, 10.0]), Zone::new([1000.0, 0.0, 1000.0], [1010.0, 0.0, 1010.0])]
    }

    #[test]
    fn an_adopted_plan_names_this_mission_and_keeps_the_starts_its_zones_hold() {
        let mut p = plan();
        adopt(&mut p, "A.mis", &zones(), false, false).unwrap();
        assert_eq!(p.mission, "A.mis");
        assert_eq!(p.teams[0].starts, [([5.0, 0.0, 5.0], 0)]);
        assert_eq!(p.teams[1].starts, [([1005.0, 0.0, 1005.0], 7)], "of two places the one in a zone stays");
        assert_eq!(p.teams[1].steps, plan().teams[1].steps);
        assert_eq!(p.members, plan().members);
        // A mission that gives no zone moves nobody
        let mut p = plan();
        adopt(&mut p, "A.mis", &[], false, false).unwrap();
        assert_eq!(p.teams, plan().teams);
    }

    #[test]
    fn a_team_that_starts_outside_every_zone_is_moved_to_a_free_one_or_refused() {
        let zones = [zones()[0], Zone::new([2000.0, 7.0, 2000.0], [2010.0, 7.0, 2010.0])];
        let mut p = plan();
        adopt(&mut p, "A.mis", &zones, false, true).unwrap();
        assert_eq!(p.teams[1].starts, [([2005.0, 7.0, 2005.0], 0)], "the zone no team starts in");
        assert_eq!(p.teams[0].starts, plan().teams[0].starts);
        let why = adopt(&mut plan(), "A.mis", &zones, false, false).unwrap_err();
        assert!(why.contains("insertion zone"), "{why}");
    }

    #[test]
    fn a_mission_for_one_operative_takes_the_plans_own_man() {
        let mut p = plan();
        adopt(&mut p, "A_LWF.lwf", &[], true, false).unwrap();
        assert_eq!(p.members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Two, B"]);
        assert!(p.members[0].avatar);
        let mut p = plan();
        p.members.iter_mut().for_each(|m| m.avatar = false);
        adopt(&mut p, "A_LWF.lwf", &[], true, false).unwrap();
        assert_eq!((p.members.len(), p.members[0].name.as_str(), p.members[0].avatar), (1, "One, A", true));
    }
}
