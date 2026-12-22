//! AUTO squad (the launcher's own rule, not the game's: the game has no automatic squad pick). The places to fill
//! come from the picked plan's own squad, else the level's cap spread over the teams the plan can start; each place
//! takes the plan's man when he is fit, else the fittest free man of the same specialty in the game's order, else the
//! next free fit man; wounded men only when no healthy man is left. Then the mission's primary objectives ask for
//! specialists: one man of each needed specialty, swapped in for the lowest-placed man whose specialty meets no need,
//! never a team's leader. Sniper is never asked for.

use crate::objectives::{Class, Happening, Test, VicCond};
use crate::plan::{Member, Plan};
use crate::shell::roster_page::{self as rp, Operative, TEAMS};

/// A specialty an objective asks for
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Need {
    Demolitions,
    Electronics,
    Recon,
    Assault,
}

impl Need {
    /// The specialty's place in the game's specialty list (`rp::SPECIALTIES`: assault, sniper, recon, demolitions,
    /// electronics)
    pub fn specialty(self) -> usize {
        let word = self.word().to_ascii_lowercase();
        rp::SPECIALTIES.iter().position(|(_, w)| *w == word).unwrap_or(0)
    }

    /// Its word in the bar's note
    pub fn word(self) -> &'static str {
        match self {
            Need::Demolitions => "Demolitions",
            Need::Electronics => "Electronics",
            Need::Recon => "Recon",
            Need::Assault => "Assault",
        }
    }
}

/// The needs of a mission's conditions: one per kind, from its primary goals, each with the condition's DESCRIPTION
/// key
pub fn needs_of(vc: &VicCond) -> Vec<(Need, String)> {
    let mut out: Vec<(Need, String)> = Vec::new();
    for c in vc.conds.iter().filter(|c| c.primary) {
        // The words are looked for in the condition's text key and its object's name
        let object = match &c.test {
            Test::Object { name, .. } => name.as_str(),
            _ => "",
        };
        let key = format!("{} {}", c.description, object).to_ascii_uppercase();
        let holds = |words: &[&str]| words.iter().any(|w| key.contains(w));
        let seen = matches!(c.test, Test::Humans { happening: Some(Happening::Seen), .. } | Test::Actor { happening: Some(Happening::Seen), .. });
        let need = match &c.test {
            Test::Object { .. } if holds(&["DISARM", "BOMB", "EXPLOSIVES", "CAPSULE"]) => Some(Need::Demolitions),
            Test::Object { .. } if holds(&["BUG", "CAMERA", "CONSOLE", "DOWNLOAD", "PHONE", "SWITCH"]) => Some(Need::Electronics),
            _ if seen || holds(&["DONT_BE_SEEN", "AVOID_TERRORISTS", "ALARM"]) => Some(Need::Recon),
            Test::Humans { class: Class::Hostages, happening, .. } if *happening != Some(Happening::Killed) => Some(Need::Assault),
            Test::Humans { class: Class::Terrorists, happening: Some(Happening::Killed), .. } => Some(Need::Assault),
            Test::Object { .. } => Some(Need::Electronics),
            _ => None,
        };
        if let Some(n) = need.filter(|n| !out.iter().any(|(m, _)| m == n)) {
            out.push((n, c.description.clone()));
        }
    }
    out
}

/// What AUTO proposes: the places it fills (team, place in the team, the operative's place in the offered list), the
/// specialists it swapped in (the place in `places`, the need, the objective's text) and the bar's note
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proposal {
    pub places: Vec<(usize, usize, usize)>,
    pub swaps: Vec<(usize, Need, String)>,
    pub note: String,
}

/// AUTO's proposal for the roster `roster` (its men stay where they are): `plan_men` the picked plan's own men, `ops`
/// the game's operatives in its order, `cap` the most men in all, `team_size` the places a team has,
/// `teams_with_starts` the teams the plan can start (no other team is filled), `needs` the objectives' needs with the
/// text the note names them by, `only_team` a team's own AUTO
#[allow(clippy::too_many_arguments)]
pub fn auto_squad(plan_men: &[Member], roster: &Plan, ops: &[Operative], headings: &[String], cap: usize, team_size: usize, teams_with_starts: &[usize], needs: &[(Need, String)], only_team: Option<usize>) -> Proposal {
    let teams: Vec<usize> = teams_with_starts.iter().copied().filter(|t| *t < TEAMS && only_team.is_none_or(|o| o == *t)).collect();
    let spec = |k: usize| super::roster_model::specialty_of(&ops[k], headings);
    let healthy = |k: usize| ops[k].health == 0;
    // Who may be picked: in the game's order, not hidden, not a reserve copy, not barred, fit, not on the roster
    let order = super::roster_model::visible(ops, headings, None, super::roster_model::OpsSort::Order, None, None);
    let mut used: Vec<usize> = Vec::new();
    let free = |k: usize, used: &[usize]| !ops[k].reserve && !ops[k].barred && super::roster_model::fit(&ops[k]) && rp::on_roster(roster, &ops[k]).is_none() && !used.contains(&k);
    // The best free man: of `want` specialty (any when None), healthy before wounded, in the game's order
    let best = |want: Option<usize>, used: &[usize]| -> Option<usize> {
        let of = |h: bool| order.iter().copied().find(|&k| free(k, used) && healthy(k) == h && want.is_none_or(|s| spec(k) == s));
        of(true).or_else(|| of(false))
    };
    // The places: the plan's own squad on the teams with a start, else the cap spread over them
    let plan = Plan { members: plan_men.to_vec(), ..Plan::default() };
    let from_plan = plan_men.iter().any(|m| (0..TEAMS as i32).contains(&m.team));
    let mut wanted = [0usize; TEAMS];
    if from_plan {
        for &t in &teams {
            wanted[t] = rp::team_members(&plan, t).len().min(team_size);
        }
    } else if !teams.is_empty() {
        let mut left = cap;
        while left > 0 && teams.iter().any(|t| wanted[*t] < team_size) {
            for &t in &teams {
                if left > 0 && wanted[t] < team_size {
                    wanted[t] += 1;
                    left -= 1;
                }
            }
        }
    }
    let mut room = cap.saturating_sub(roster.members.len());
    let mut places: Vec<(usize, usize, usize)> = Vec::new();
    for &t in &teams {
        let plan_team = rp::team_members(&plan, t);
        for at in rp::team_members(roster, t).len()..wanted[t] {
            if room == 0 {
                break;
            }
            // The plan's man when he is fit and free, else the best of his specialty, else the best of any
            let own = plan_team.get(at).and_then(|&i| rp::operative_of(ops, &plan.members[i]));
            let pick = match own {
                Some(k) if free(k, &used) => Some(k),
                Some(k) => best(Some(spec(k)), &used).or_else(|| best(None, &used)),
                None => best(None, &used),
            };
            let Some(k) = pick else { break };
            used.push(k);
            places.push((t, at, k));
            room -= 1;
        }
    }
    // The objectives' specialists: one a need the squad does not meet, in place of the lowest-placed man whose
    // specialty meets no need (never a leader)
    let on_roster: Vec<usize> = roster.members.iter().filter_map(|m| rp::operative_of(ops, m)).collect();
    let mut swaps = Vec::new();
    let mut unmet = Vec::new();
    let needed: Vec<usize> = needs.iter().map(|(n, _)| n.specialty()).collect();
    for (need, text) in needs {
        let s = need.specialty();
        if on_roster.iter().chain(places.iter().map(|p| &p.2)).any(|&k| spec(k) == s) || places.is_empty() {
            continue;
        }
        let Some(k) = best(Some(s), &used) else {
            unmet.push(format!("no free {} man for {text}", need.word()));
            continue;
        };
        let victim = (0..places.len()).filter(|&i| places[i].1 > 0 && !needed.contains(&spec(places[i].2))).max_by_key(|&i| (places[i].1, places[i].0));
        let Some(i) = victim else {
            unmet.push(format!("no place for a {} man for {text}", need.word()));
            continue;
        };
        used.retain(|u| *u != places[i].2);
        used.push(k);
        places[i].2 = k;
        swaps.push((i, *need, text.clone()));
    }
    let surname = |k: usize| super::roster_model::surname(&ops[k].name);
    let mut said: Vec<String> = swaps.iter().map(|(i, n, text)| format!("{} ({}) for {text}", proper(&surname(places[*i].2)), n.word())).collect();
    said.extend(unmet);
    // Nobody proposed: no team can start, no place is open, or no fit man is free
    let open: usize = teams.iter().map(|&t| wanted[t].saturating_sub(rp::team_members(roster, t).len())).sum();
    let note = if places.is_empty() && teams.is_empty() {
        "Auto squad: this mission's plan has no team with a start".to_string()
    } else if places.is_empty() && (open == 0 || roster.members.len() >= cap) {
        "Auto squad: the roster is full".to_string()
    } else if places.is_empty() {
        "Auto squad: no fit operator is free".to_string()
    } else if said.is_empty() {
        format!("Auto squad: {} men proposed from {}", places.len(), if from_plan { "the mission's plan" } else { "the roster order" })
    } else {
        format!("Auto squad: {}", said.join("; "))
    };
    Proposal { places, swaps, note }
}

/// A surname as a sentence names him: "HAIDER" is "Haider"
fn proper(word: &str) -> String {
    let mut c = word.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect())
}

/// The needs of the mission `mission` at `difficulty`, from the victory conditions file the engine loads for it
/// (`mission::conditions`); None when the mission or its conditions cannot be read
pub fn needs_for(mission: &str, difficulty: crate::mission::Difficulty) -> Option<Vec<(Need, String)>> {
    crate::mission::named(mission, difficulty).and_then(|f| crate::mission::conditions(&f).ok()).map(|v| needs_of(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headings() -> Vec<String> {
        ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().map(|s| s.to_string()).collect()
    }

    /// An operative: name, specialty word, health (0 healthy, 1 wounded, 2 incapacitated, 3 dead)
    fn op(name: &str, specialty: &str, health: u8) -> Operative {
        Operative { name: format!("{name}, X"), actor: format!("{name}.act"), specialty: specialty.to_string(), health, ..Operative::default() }
    }

    fn man(name: &str, team: i32, slot: i32) -> Member {
        Member { name: format!("{name}, X"), actor: format!("{name}.act"), team, slot, ..Member::default() }
    }

    fn names(p: &Proposal, ops: &[Operative]) -> Vec<(usize, usize, String)> {
        p.places.iter().map(|&(t, at, k)| (t, at, ops[k].name.split(',').next().unwrap().to_string())).collect()
    }

    const ALL: [usize; 4] = [0, 1, 2, 3];

    #[test]
    fn the_plans_squad_is_kept_when_fit() {
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Recon", 1), op("Cole", "Sniper", 0), op("Dunn", "Assault", 0)];
        let plan = [man("Bell", 0, 1), man("Ash", 0, 0), man("Cole", 1, 0)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None);
        // Each team's men in the plan's order, the wounded Bell kept (he is fit)
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Bell".to_string()), (1, 0, "Cole".to_string())]);
        assert_eq!(p.note, "Auto squad: 3 men proposed from the mission's plan");
        // Men already on the roster stay: AUTO fills the places after them
        let mut roster = Plan::default();
        roster.members.push(man("Dunn", 0, 0));
        let p = auto_squad(&plan, &roster, &ops, &headings(), 8, 4, &ALL, &[], None);
        assert_eq!(names(&p, &ops), [(0, 1, "Bell".to_string()), (1, 0, "Cole".to_string())], "Ash's place is Dunn's");
    }

    #[test]
    fn an_unfit_man_is_replaced_by_his_specialty_in_game_order() {
        let ops = vec![op("Ash", "Assault", 3), op("Bell", "Recon", 0), op("Cole", "Assault", 0), op("Dunn", "Assault", 0)];
        let plan = [man("Ash", 0, 0)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None);
        assert_eq!(names(&p, &ops), [(0, 0, "Cole".to_string())], "the first free assault man in the game's order, not Bell");
        // No man of his specialty free: the next free fit man
        let ops = vec![op("Ash", "Assault", 2), op("Bell", "Recon", 0)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None);
        assert_eq!(names(&p, &ops), [(0, 0, "Bell".to_string())]);
        // Nobody fit at all: no one is proposed
        let ops = vec![op("Ash", "Assault", 2), op("Bell", "Recon", 3)];
        assert!(auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None).places.is_empty());
    }

    #[test]
    fn no_men_in_the_plan_spreads_the_cap_over_the_teams_with_starts() {
        let ops: Vec<Operative> = (0..30).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[0, 2], &[], None);
        let per: Vec<usize> = (0..TEAMS).map(|t| p.places.iter().filter(|x| x.0 == t).count()).collect();
        assert_eq!(per, [4, 0, 4, 0], "eight over the two teams with a start, four each");
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 6, 4, &[0, 1, 2], &[], None);
        let per: Vec<usize> = (0..TEAMS).map(|t| p.places.iter().filter(|x| x.0 == t).count()).collect();
        assert_eq!(per, [2, 2, 2, 0], "as evenly as the teams allow");
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 24, 6, &ALL, &[], None);
        assert_eq!(p.places.len(), 24, "four teams of six with the setting");
        assert_eq!(p.note, "Auto squad: 24 men proposed from the roster order");
        // The game's order: the first men of the list
        assert_eq!(names(&auto_squad(&[], &Plan::default(), &ops, &headings(), 2, 4, &[0], &[], None), &ops), [(0, 0, "M0".to_string()), (0, 1, "M1".to_string())]);
    }

    #[test]
    fn auto_never_places_a_man_on_a_team_with_no_start() {
        let ops: Vec<Operative> = (0..10).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        // The plan has men on team 1, which has no start: they are not kept, and nobody goes there
        let plan = [man("M0", 0, 0), man("M1", 1, 0), man("M2", 1, 1)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &[0], &[], None);
        assert!(p.places.iter().all(|x| x.0 == 0), "{:?}", p.places);
        assert_eq!(names(&p, &ops), [(0, 0, "M0".to_string())]);
        // A team's own AUTO on a team with no start does nothing
        assert!(auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &[0], &[], Some(1)).places.is_empty());
        assert!(auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[0, 2], &[], Some(3)).places.is_empty());
        // With no men in the plan, only the teams with a start
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[3], &[], None);
        assert!(p.places.iter().all(|x| x.0 == 3) && p.places.len() == 4);
    }

    #[test]
    fn lone_wolf_proposes_one_man() {
        let ops: Vec<Operative> = (0..10).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 1, 4, &ALL, &[], None);
        assert_eq!(names(&p, &ops), [(0, 0, "M0".to_string())]);
        // A plan of four on a level capped at one: one
        let plan = [man("M3", 0, 0), man("M4", 0, 1), man("M5", 1, 0), man("M6", 1, 1)];
        assert_eq!(auto_squad(&plan, &Plan::default(), &ops, &headings(), 1, 4, &ALL, &[], None).places.len(), 1);
    }

    #[test]
    fn a_bomb_objective_brings_a_demolitions_man() {
        let vc = VicCond::parse("OBJECT_CONDITION\n DESCRIPTION VC_GEN_DISARM_BOMB\n OBJECT \"Bomb\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT SUCCESS\n\
            OBJECT_CONDITION\n DESCRIPTION VC_GEN_PLANT_BUG\n OBJECT \"Phone\"\n GOAL_TYPE ADDITIONAL_GOAL\n RESULT SUCCESS\n\
            HUMAN_CLASS_CONDITION HOSTAGES\n DESCRIPTION VC_GEN_RESCUE_ALL_HOSTAGES\n HAS_BEEN_RESCUED 1\n NUMBER ALL\n GOAL_TYPE PRIMARY_GOAL\n RESULT SUCCESS\n\
            OBJECT_CONDITION\n DESCRIPTION VC_GEN_PLACE_EXPLOSIVES\n OBJECT \"Wall\"\n GOAL_TYPE PRIMARY_GOAL\n RESULT SUCCESS\n");
        // Primary goals only, one need a kind: the bomb (Demolitions, once), the hostages (Assault); the bug is not primary
        assert_eq!(needs_of(&vc), [(Need::Demolitions, "VC_GEN_DISARM_BOMB".to_string()), (Need::Assault, "VC_GEN_RESCUE_ALL_HOSTAGES".to_string())]);
        let kinds = |text: &str| needs_of(&VicCond::parse(text)).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(kinds("OBJECT_CONDITION\n DESCRIPTION VC_GEN_DOWNLOAD_FILES\n GOAL_TYPE PRIMARY_GOAL\n"), [Need::Electronics]);
        assert_eq!(kinds("OBJECT_CONDITION\n DESCRIPTION VC_M09_OPEN_GATE\n GOAL_TYPE PRIMARY_GOAL\n"), [Need::Electronics], "any other object");
        assert_eq!(kinds("HUMAN_CLASS_CONDITION TEAM_MEMBERS\n DESCRIPTION VC_GEN_DONT_BE_SEEN\n HAS_BEEN_SEEN 1\n GOAL_TYPE PRIMARY_GOAL\n"), [Need::Recon]);
        assert_eq!(kinds(crate::objectives::KILL_ALL), [Need::Assault]);
        // The squad: four assault men from the plan, the last one swapped for the first free demolitions man
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Cole", "Assault", 0), op("Dunn", "Assault", 0), op("Eyre", "Sniper", 0), op("Haider", "Demolitions", 0), op("Ince", "Demolitions", 0)];
        let plan = [man("Ash", 0, 0), man("Bell", 0, 1), man("Cole", 1, 0), man("Dunn", 1, 1)];
        let needs = [(Need::Demolitions, "Disarm the bomb".to_string())];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None);
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Bell".to_string()), (1, 0, "Cole".to_string()), (1, 1, "Haider".to_string())]);
        assert_eq!(p.swaps, [(3, Need::Demolitions, "Disarm the bomb".to_string())]);
        assert_eq!(p.note, "Auto squad: Haider (Demolitions) for Disarm the bomb");
        // A need the squad already meets swaps nobody
        let plan2 = [man("Ash", 0, 0), man("Haider", 0, 1)];
        assert!(auto_squad(&plan2, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None).swaps.is_empty());
        // No free man of the needed specialty: no swap, and the note says which need is unmet
        let few = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Haider", "Demolitions", 3)];
        let p = auto_squad(&plan[..2], &Plan::default(), &few, &headings(), 8, 4, &ALL, &needs, None);
        assert!(p.swaps.is_empty());
        assert!(p.note.contains("no free Demolitions man for Disarm the bomb"), "{}", p.note);
    }

    #[test]
    fn a_leader_is_never_swapped() {
        // Each team has one man, its leader: no one can make room for the specialist
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Haider", "Demolitions", 0)];
        let plan = [man("Ash", 0, 0), man("Bell", 1, 0)];
        let needs = [(Need::Demolitions, "Disarm the bomb".to_string())];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None);
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (1, 0, "Bell".to_string())]);
        assert!(p.swaps.is_empty());
        assert!(p.note.contains("no place for a Demolitions man for Disarm the bomb"), "the note says the need is unmet: {}", p.note);
        // A man of a needed specialty is not swapped out for another need
        let ops = vec![op("Ash", "Assault", 0), op("Ray", "Recon", 0), op("Haider", "Demolitions", 0)];
        let plan = [man("Ash", 0, 0), man("Ray", 0, 1)];
        let needs = [(Need::Recon, "Stay unseen".to_string()), (Need::Demolitions, "Disarm the bomb".to_string())];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None);
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Ray".to_string())], "the recon man stays, the leader stays");
    }

    #[test]
    fn auto_says_why_it_proposed_nobody() {
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0)];
        assert_eq!(auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[], &[], None).note, "Auto squad: this mission's plan has no team with a start");
        let hurt = vec![op("Ash", "Assault", 2), op("Bell", "Assault", 3)];
        assert_eq!(auto_squad(&[], &Plan::default(), &hurt, &headings(), 8, 4, &ALL, &[], None).note, "Auto squad: no fit operator is free");
        let mut full = Plan::default();
        full.members = (0..8).map(|k| man(&format!("F{k}"), (k / 2) as i32, (k % 2) as i32)).collect();
        assert_eq!(auto_squad(&[], &full, &ops, &headings(), 8, 4, &ALL, &[], None).note, "Auto squad: the roster is full");
        // The wording never names the game's order
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None);
        assert_eq!(p.note, "Auto squad: 2 men proposed from the roster order");
    }

    #[test]
    fn sniper_is_never_forced() {
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Sam", "Sniper", 0)];
        let plan = [man("Ash", 0, 0), man("Bell", 0, 1)];
        // Kill them all asks for Assault, which the squad has: nothing changes, and no condition kind asks for a sniper
        let needs = needs_of(&VicCond::parse(crate::objectives::KILL_ALL));
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None);
        assert!(p.swaps.is_empty() && !p.places.iter().any(|x| x.2 == 2));
        assert!([Need::Demolitions, Need::Electronics, Need::Recon, Need::Assault].iter().all(|n| n.specialty() != 1), "1 is the sniper's place");
    }

    #[test]
    fn wounded_only_when_no_healthy_man_is_left() {
        let ops = vec![op("Ash", "Assault", 1), op("Bell", "Assault", 0), op("Cole", "Assault", 1), op("Dunn", "Recon", 0)];
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 3, 4, &[0], &[], None);
        assert_eq!(names(&p, &ops), [(0, 0, "Bell".to_string()), (0, 1, "Dunn".to_string()), (0, 2, "Ash".to_string())]);
        // The plan's wounded man is replaced by a healthy one of his specialty only when the plan's man is unfit; wounded
        // he is fit and kept
        let p = auto_squad(&[man("Cole", 0, 0)], &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None);
        assert_eq!(names(&p, &ops), [(0, 0, "Cole".to_string())]);
    }
}
