//! Orders of our own for a mission that its shipped plan does not win in watch mode. Only watch mode uses them, and only
//! while the plan played has the steps of the shipped plan they were written for: a plan the player changed stays his. Who
//! goes, with what and from where stays as the plan played has it.
//!
//! The form: a line `Team N`, then that team's steps as a plan file writes them. `Shipped A B` stands for the steps A to B
//! of the shipped plan's team, counted from 1, backwards when A is the higher; `Shipped A` for one. A team not named keeps
//! its own steps. A line `Primary "gun.wpn" 5 "round"` gives that first gun, with so many spare magazines, to every man of
//! the team who carries the shipped plan's.

use std::path::Path;

use super::{fields, steps, uncommented, Plan, Start, StartRule};

/// Our orders: how the name of the mission's file begins, the mark of the shipped plan's steps they were written for (`mark`),
/// and the text
const OURS: &[(&str, u64, &str)] = &[("bt04_mis", BT04, include_str!("watch/bt04.txt"))];

/// The mark of the shipped plan of Black Thorn's Copper King
const BT04: u64 = 0xfe6f_2c5d_8ec0_2cb6;

/// The start of the mission `teams_file` in watch mode by the plan file `given`, or by its shipped plan: with `orders` when
/// given, else with ours for the shipped plan when there are any
pub fn start(teams_file: &Path, given: Option<&Path>, orders: Option<&str>, rule: StartRule) -> Option<Start> {
    let read = |path: &Path| super::read(path).inspect_err(|e| eprintln!("{e:#}")).ok();
    let shipped = crate::mission::default_plan(teams_file).and_then(|p| read(&p));
    let plan = match given {
        Some(path) => read(path)?,
        None => shipped.clone()?,
    };
    let ordered = shipped.and_then(|shipped| {
        with_orders(&plan, &shipped, orders.or_else(|| ours(teams_file, mark(&shipped)))?)
    });
    if ordered.is_some() {
        println!("watch mode: orders of our own for {}", teams_file.display());
    }
    let own = ordered.is_some();
    let mut start = ordered.unwrap_or(plan).start(rule)?;
    // The orders file goes with the plan file it was written beside, not with the watch mode's orders
    if let Some(path) = given.filter(|_| !own) {
        super::holds::apply(&mut start, path);
    }
    Some(start)
}

/// Our orders for the mission file `teams_file` whose shipped plan has the mark `mark`
fn ours(teams_file: &Path, mark: u64) -> Option<&'static str> {
    let file = teams_file.file_name()?.to_string_lossy().to_ascii_lowercase();
    OURS.iter().find(|(name, m, _)| file.starts_with(name) && *m == mark).map(|&(_, _, text)| text)
}

/// A number that tells the steps of `plan`'s teams from another plan's (FNV-1a over the team numbers and the steps' lines)
fn mark(plan: &Plan) -> u64 {
    let lines = plan.teams.iter().flat_map(|t| std::iter::once(format!("Team {}", t.number)).chain(t.steps.iter().cloned()));
    lines.flat_map(|l| (l + "\n").into_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// `plan` with the orders `text`, written for the plan `shipped`. None when `plan` has other steps than `shipped`, when a
/// team ordered has no men in it, or when the text names a team or a step that is not there
fn with_orders(plan: &Plan, shipped: &Plan, text: &str) -> Option<Plan> {
    let same = plan.teams.len() == shipped.teams.len() && plan.teams.iter().zip(&shipped.teams).all(|(a, b)| a.number == b.number && a.orders == b.orders);
    if !same {
        return None;
    }
    let mut plan = plan.clone();
    let mut team = None;
    for line in text.lines().map(|l| uncommented(l).trim()).filter(|l| !l.is_empty()) {
        if let Some(number) = line.strip_prefix("Team ") {
            let number: u32 = number.trim().parse().ok()?;
            let k = plan.teams.iter().position(|t| t.number == number)?;
            plan.members.iter().find(|m| m.team == number as i32)?;
            (plan.teams[k].steps, plan.teams[k].orders) = Default::default();
            team = Some(k);
            continue;
        }
        let k = team?;
        let words = fields(line);
        match &words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["Primary", gun, magazines, round] => {
                let magazines = magazines.parse().ok()?;
                let number = plan.teams[k].number as i32;
                for m in plan.members.iter_mut().filter(|m| m.team == number) {
                    let as_shipped = shipped.members.iter().any(|s| s.actor == m.actor
                        && (s.weapons.first(), s.magazines.first(), s.ammo.first()) == (m.weapons.first(), m.magazines.first(), m.ammo.first()));
                    if let (true, Some(g), Some(n), Some(r)) = (as_shipped, m.weapons.get_mut(0), m.magazines.get_mut(0), m.ammo.get_mut(0)) {
                        (*g, *n, *r) = (gun.to_string(), magazines, round.to_string());
                    }
                }
            }
            ["Shipped", from, to @ ..] => {
                let from: usize = from.parse().ok()?;
                let to = to.first().map_or(Some(from), |t| t.parse().ok())?;
                if !(1..=shipped.teams[k].steps.len()).contains(&from.max(to)) {
                    return None;
                }
                let numbers: Vec<usize> = if from <= to { (from..=to).collect() } else { (to..=from).rev().collect() };
                for n in numbers {
                    plan.teams[k].steps.push(shipped.teams[k].steps.get(n.checked_sub(1)?)?.clone());
                    plan.teams[k].orders.push(shipped.teams[k].orders.get(n - 1)?.clone());
                }
            }
            _ => {
                plan.teams[k].steps.push(line.to_string());
                plan.teams[k].orders.push(steps::parse_step(line));
            }
        }
    }
    Some(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Member, Team};

    fn plan() -> Plan {
        let team = |number, lines: &[&str]| Team {
            number, starts: vec![([0.0; 3], 0)], steps: lines.iter().map(|l| l.to_string()).collect(),
            orders: lines.iter().map(|l| steps::parse_step(l)).collect(), has_plan: true,
        };
        let man = |actor: &str, team, gun: &str| Member {
            actor: actor.into(), team, weapons: vec![gun.into(), "pistol.wpn".into()], magazines: vec![3, 2], ammo: vec!["a".into(), "b".into()], ..Default::default()
        };
        Plan {
            members: vec![man("one.act", 0, "quiet.wpn"), man("two.act", 1, "rifle.wpn")],
            teams: vec![team(0, &["ROE Engage", "MoveTo 1 2 3 0", "WaitFor 0", "MoveTo 4 5 6 1"]), team(1, &["MoveTo 7 8 9 0"])],
            ..Default::default()
        }
    }

    fn steps_of(p: &Plan, k: usize) -> Vec<&str> {
        assert_eq!(p.teams[k].orders, p.teams[k].steps.iter().map(|s| steps::parse_step(s)).collect::<Vec<_>>(), "the typed steps are the lines'");
        p.teams[k].steps.iter().map(String::as_str).collect()
    }

    #[test]
    fn orders_take_the_shipped_steps_by_number_forwards_and_backwards() {
        let p = with_orders(&plan(), &plan(), "// a comment\nTeam 0\nShipped 1 2 // and this\nMoveTo 9 9 9 0\nShipped 4\nShipped 2 1\n").unwrap();
        assert_eq!(steps_of(&p, 0), ["ROE Engage", "MoveTo 1 2 3 0", "MoveTo 9 9 9 0", "MoveTo 4 5 6 1", "MoveTo 1 2 3 0", "ROE Engage"]);
        assert_eq!(steps_of(&p, 1), ["MoveTo 7 8 9 0"], "a team not named keeps its steps");
        assert_eq!((p.teams[0].starts.clone(), p.members.clone()), (plan().teams[0].starts.clone(), plan().members));
    }

    #[test]
    fn a_first_gun_goes_to_the_teams_men_who_carry_the_shipped_one() {
        let text = "Team 0\nPrimary \"loud.wpn\" 5 \"round\"\nShipped 1\n";
        let p = with_orders(&plan(), &plan(), text).unwrap();
        assert_eq!((p.members[0].weapons[0].as_str(), p.members[0].magazines[0], p.members[0].ammo[0].as_str()), ("loud.wpn", 5, "round"));
        assert_eq!(p.members[1], plan().members[1], "the other team's man keeps his");
        let mut own = plan();
        own.members[0].weapons[0] = "chosen.wpn".into();
        assert_eq!(with_orders(&own, &plan(), text).unwrap().members, own.members, "a gun the player chose stays");
        for change in [|m: &mut Member| m.magazines[0] = 7, |m: &mut Member| m.ammo[0] = "other".into()] {
            let mut own = plan();
            change(&mut own.members[0]);
            assert_eq!(with_orders(&own, &plan(), text).unwrap().members, own.members, "and so do the magazines and rounds he chose for it");
        }
    }

    #[test]
    fn a_plan_with_other_steps_or_without_the_ordered_team_stays_as_it_is() {
        let mut changed = plan();
        changed.teams[1].orders.pop();
        assert_eq!(with_orders(&changed, &plan(), "Team 0\nShipped 1\n"), None, "the player's own plan");
        let mut alone = plan();
        alone.members.retain(|m| m.team == 0);
        assert_eq!(with_orders(&alone, &plan(), "Team 1\nShipped 1\n"), None, "nobody in the team");
        for wrong in ["Shipped 1", "Team 7\nShipped 1", "Team 0\nShipped 0", "Team 0\nShipped 3 9", "Team 0\nShipped 1 18446744073709551615"] {
            assert_eq!(with_orders(&plan(), &plan(), wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_mark_tells_one_plans_steps_from_anothers() {
        let mut other = plan();
        other.teams[0].steps[1] = "MoveTo 1 2 4 0".into();
        assert_eq!(mark(&plan()), mark(&plan()));
        assert_ne!(mark(&plan()), mark(&other));
    }

    #[test]
    fn our_orders_are_for_the_one_mission_they_were_written_for() {
        for (file, theirs) in [("a/BT04_misMed.mdf", true), ("a/bt04_mishard.mdf", true), ("a/BT04_terMed.mdf", false), ("a/xx_mis.mdf", false)] {
            assert_eq!(ours(Path::new(file), BT04).is_some(), theirs, "{file}");
        }
        assert!(ours(Path::new("a/BT04_misMed.mdf"), BT04 ^ 1).is_none(), "another plan");
    }

    /// Needs the game's data: our orders fit the plans they were written for, also after the planning pages wrote them out
    #[test]
    fn our_orders_fit_their_shipped_plans() {
        let Some(path) = crate::gamedata::resolve(Path::new("data/plan/BT04_mis.pln")) else { return };
        let shipped = crate::plan::read(&path).unwrap();
        let text = super::ours(Path::new("BT04_misMed.mdf"), mark(&shipped)).unwrap_or_else(|| panic!("no orders for mark {:#x}", mark(&shipped)));
        let ours = with_orders(&shipped, &shipped, text).expect("the orders fit");
        assert_eq!(ours.teams.iter().map(super::super::Team::unknown_steps).sum::<usize>(), 0);
        assert_ne!(ours.teams, shipped.teams);
        let out = std::env::temp_dir().join(format!("rr-watch-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let written = crate::plan::planner::Planner::load("BT04", crate::mission::Difficulty::Medium, &path).unwrap().write_milestone(&out).unwrap();
        let again = crate::plan::read(&written).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        assert!(with_orders(&again, &shipped, text).is_some(), "a plan the pages wrote unchanged is still the shipped one");
    }
}
