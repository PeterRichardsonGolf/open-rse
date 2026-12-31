//! AUTO squad (the launcher's own rule, not the game's: the game has no automatic squad pick). The mission's plan
//! gives the number of teams and places and the specialty of each place, not the men; places past the plan's are
//! assault places. Each place goes to the fit man of its specialty with the best mark for that work, healthy men
//! before wounded ones, dealt over the teams in turn. The mark is the line of his actor file the game's own reserve
//! files raise for that specialty: assault, sniper, stealth for recon, demolitions, electronics. A leader is an
//! assault man, else a recon man, with the best leadership, never a sniper. A team has at most one sniper, in its
//! last place, and its shotguns walk behind the other guns, spread over the teams. Then the mission's primary
//! objectives ask for specialists: one man of each needed specialty, swapped in for the lowest-placed man whose
//! specialty meets no need, never a team's leader. Sniper is never asked for. With too few men for a rule the place
//! is filled all the same. Men already on the roster stay where they are.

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

/// What a man will carry, as far as his place in the file goes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gun {
    /// A rifle, a submachine gun or anything else
    Long,
    Shotgun,
    Sniper,
}

/// The guns the men will carry: an operative's by the kit he is added with, a roster man's by the one he has
pub struct Guns<'a> {
    pub of: &'a dyn Fn(usize) -> Gun,
    pub held: &'a dyn Fn(&Member) -> Gun,
}

/// The specialties' places in the game's list (`rp::SPECIALTIES`)
const ASSAULT: usize = 0;
const SNIPER: usize = 1;
const RECON: usize = 2;

/// The mark each specialty is chosen by, as the actor files label it, in `rp::SPECIALTIES` order: the one the game's
/// reserve file of that specialty raises above its others
const MARKS: [&str; 5] = ["assault", "sniper", "stealth", "demolitions", "electronics"];

/// His mark under `label` as the game's page shows it, lowered by wounds and fatigue
fn mark(op: &Operative, label: &str) -> u32 {
    rp::STATS.iter().position(|(_, l)| *l == label).and_then(|k| rp::shown_stats(op)[k]).unwrap_or(0)
}

/// AUTO's proposal for the roster `roster` (its men stay where they are): `plan_men` the picked plan's own men, `ops`
/// the game's operatives in its order, `cap` the most men in all, `team_size` the places a team has,
/// `teams_with_starts` the teams the plan can start (no other team is filled), `needs` the objectives' needs with the
/// text the note names them by, `only_team` a team's own AUTO
#[allow(clippy::too_many_arguments)]
pub fn auto_squad(plan_men: &[Member], roster: &Plan, ops: &[Operative], headings: &[String], cap: usize, team_size: usize, teams_with_starts: &[usize], needs: &[(Need, String)], only_team: Option<usize>, guns: &Guns) -> Proposal {
    let teams: Vec<usize> = teams_with_starts.iter().copied().filter(|t| *t < TEAMS && only_team.is_none_or(|o| o == *t)).collect();
    let spec = |k: usize| super::roster_model::specialty_of(&ops[k], headings);
    let wounded = |k: usize| ops[k].health != 0;
    let sniper = |k: usize| spec(k) == SNIPER || (guns.of)(k) == Gun::Sniper;
    // Who may be picked: in the game's order, not hidden, not a reserve copy, not barred, fit, not on the roster
    let order = super::roster_model::visible(ops, headings, None, super::roster_model::OpsSort::Order, None, None);
    let mut used: Vec<usize> = Vec::new();
    let free = |k: usize, used: &[usize]| !ops[k].reserve && !ops[k].barred && super::roster_model::fit(&ops[k]) && rp::on_roster(roster, &ops[k]).is_none() && !used.contains(&k);
    // Better first: the higher mark for the work, then the higher rating, then the game's order
    let by_work = |k: usize, want: usize| {
        let rating = super::roster_model::rating(&ops[k]).unwrap_or(0.0);
        (std::cmp::Reverse(mark(&ops[k], MARKS[want])), std::cmp::Reverse(rating.to_bits()))
    };
    // The places: as many a team as the plan has, then every team with a start filled to its size, the smallest first,
    // for as long as the cap has room
    let plan = Plan { members: plan_men.to_vec(), ..Plan::default() };
    let from_plan = plan_men.iter().any(|m| (0..TEAMS as i32).contains(&m.team));
    let held = |t: usize| rp::team_members(roster, t).len();
    let mut wanted = [0usize; TEAMS];
    for &t in &teams {
        wanted[t] = rp::team_members(&plan, t).len().min(team_size).max(held(t));
    }
    let spare = cap.saturating_sub(roster.members.len());
    while teams.iter().map(|&t| wanted[t] - held(t)).sum::<usize>() < spare {
        let Some(t) = teams.iter().copied().filter(|&t| wanted[t] < team_size).min_by_key(|&t| (wanted[t], t)) else { break };
        wanted[t] += 1;
    }
    // Dealt in turn: every team's first place, then every team's second, and so on. Each with the specialty the plan
    // has there
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    for at in 0..team_size {
        for &t in teams.iter().filter(|&&t| at >= held(t) && at < wanted[t]) {
            let there = rp::team_members(&plan, t).get(at).and_then(|&i| rp::operative_of(ops, &plan.members[i])).map_or(ASSAULT, spec);
            open.push((t, at, there));
        }
    }
    open.truncate(spare);
    let held_sniper = |m: &Member| (guns.held)(m) == Gun::Sniper || rp::operative_of(ops, m).is_some_and(|k| spec(k) == SNIPER);
    let mut has_sniper: [bool; TEAMS] = std::array::from_fn(|t| rp::team_members(roster, t).iter().any(|&m| held_sniper(&roster.members[m])));
    let mut chosen: Vec<Option<usize>> = vec![None; open.len()];
    // The leaders first, then each place from its own specialty's healthy men, then whoever is least bad for what is left
    for pass in 0..3 {
        for i in 0..open.len() {
            let (t, at, there) = open[i];
            if chosen[i].is_some() || (pass == 0 && at > 0) {
                continue;
            }
            // A team with its sniper takes a rifleman in a second sniper's place
            let want = if there == SNIPER && has_sniper[t] { ASSAULT } else { there };
            let men = order.iter().copied().filter(|&k| free(k, &used));
            let pick = match pass {
                0 => men.min_by_key(|&k| {
                    let class = match spec(k) {
                        ASSAULT => 0,
                        RECON => 1,
                        _ => 2,
                    };
                    (sniper(k), wounded(k), class, std::cmp::Reverse(mark(&ops[k], "leadership")), by_work(k, ASSAULT))
                }),
                1 => men.filter(|&k| !wounded(k) && if want == SNIPER { sniper(k) } else { spec(k) == want && !sniper(k) }).min_by_key(|&k| by_work(k, want)),
                _ => men.min_by_key(|&k| (sniper(k) && has_sniper[t], wounded(k), sniper(k) && want != SNIPER, spec(k) != want, by_work(k, want))),
            };
            let Some(k) = pick else { continue };
            used.push(k);
            chosen[i] = Some(k);
            has_sniper[t] |= sniper(k);
        }
    }
    let mut places: Vec<(usize, usize, usize)> = open.iter().zip(&chosen).filter_map(|(&(t, at, _), &k)| Some((t, at, k?))).collect();
    // The objectives' specialists: one a need the squad does not meet, in place of the lowest-placed man whose
    // specialty meets no need (never a leader)
    let on_roster: Vec<usize> = roster.members.iter().filter_map(|m| rp::operative_of(ops, m)).collect();
    let mut brought: Vec<(usize, Need, String)> = Vec::new();
    let mut unmet = Vec::new();
    let needed: Vec<usize> = needs.iter().map(|(n, _)| n.specialty()).collect();
    for (need, text) in needs {
        let s = need.specialty();
        if on_roster.iter().chain(places.iter().map(|p| &p.2)).any(|&k| spec(k) == s) || places.is_empty() {
            continue;
        }
        let Some(k) = order.iter().copied().filter(|&k| free(k, &used) && spec(k) == s).min_by_key(|&k| (wounded(k), by_work(k, s))) else {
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
        brought.push((k, *need, text.clone()));
    }
    // Spread over the teams, the snipers and then the shotguns: a man of a team that has two more than another changes
    // places with a man there
    let shotgun = |k: usize| (guns.of)(k) == Gun::Shotgun && !sniper(k);
    for snipers in [true, false] {
        let is = |k: usize| if snipers { sniper(k) } else { shotgun(k) };
        let held_of: [usize; TEAMS] = std::array::from_fn(|t| {
            let men = rp::team_members(roster, t).into_iter().map(|m| &roster.members[m]);
            men.filter(|m| if snipers { held_sniper(m) } else { (guns.held)(m) == Gun::Shotgun }).count()
        });
        loop {
            let count = |t: usize| held_of[t] + places.iter().filter(|p| p.0 == t && is(p.2)).count();
            let takes = |p: &(usize, usize, usize)| p.1 > 0 && !is(p.2) && !sniper(p.2);
            let Some(to) = teams.iter().copied().filter(|&t| places.iter().any(|p| p.0 == t && takes(p))).min_by_key(|&t| count(t)) else { break };
            let Some(from) = (0..places.len()).filter(|&i| places[i].1 > 0 && is(places[i].2) && count(places[i].0) > count(to) + 1).max_by_key(|&i| count(places[i].0)) else { break };
            let Some(with) = (0..places.len()).filter(|&i| places[i].0 == to && takes(&places[i])).min_by_key(|&i| (spec(places[i].2) != spec(places[from].2), std::cmp::Reverse(places[i].1))) else { break };
            let (a, b) = (places[from].2, places[with].2);
            places[from].2 = b;
            places[with].2 = a;
        }
    }
    // In each team, behind the leader: the other guns, then the shotguns, then the sniper
    places.sort_by_key(|p| (p.0, p.1));
    for &t in &teams {
        let behind: Vec<usize> = (0..places.len()).filter(|&i| places[i].0 == t && places[i].1 > 0).collect();
        let mut men: Vec<usize> = behind.iter().map(|&i| places[i].2).collect();
        men.sort_by_key(|&k| if sniper(k) { 2 } else if shotgun(k) { 1 } else { 0 });
        for (&i, &k) in behind.iter().zip(&men) {
            places[i].2 = k;
        }
    }
    let swaps: Vec<(usize, Need, String)> = brought.into_iter().filter_map(|(k, n, text)| Some((places.iter().position(|p| p.2 == k)?, n, text))).collect();
    let surname = |k: usize| super::roster_model::surname(&ops[k].name);
    let mut said: Vec<String> = swaps.iter().map(|(i, n, text)| format!("{} ({}) for {text}", proper(&surname(places[*i].2)), n.word())).collect();
    said.extend(unmet);
    // Nobody proposed: no team can start, no place is open, or no fit man is free
    let empty: usize = teams.iter().map(|&t| wanted[t] - held(t)).sum();
    let note = if places.is_empty() && teams.is_empty() {
        "Auto squad: this mission's plan has no team with a start".to_string()
    } else if places.is_empty() && (empty == 0 || roster.members.len() >= cap) {
        "Auto squad: the roster is full".to_string()
    } else if places.is_empty() {
        "Auto squad: no fit operator is free".to_string()
    } else if said.is_empty() {
        let shape = if from_plan { "in the mission plan's teams" } else { "over the teams that can start" };
        format!("Auto squad: {} men proposed {shape}, the best rated for each place", places.len())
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

    /// The guns as the default kits give them: a sniper his rifle, a demolitions man a shotgun
    fn usual(ops: &[Operative]) -> Guns<'static> {
        let of: Vec<Gun> = ops.iter().map(|o| match o.specialty.as_str() {
            "Sniper" => Gun::Sniper,
            "Demolitions" => Gun::Shotgun,
            _ => Gun::Long,
        }).collect();
        Guns { of: Box::leak(Box::new(move |k: usize| of[k])), held: &|_| Gun::Long }
    }

    /// An operative with the marks of his actor file: assault, demolitions, electronics, sniper, stealth, leadership
    fn marked(name: &str, specialty: &str, marks: [u32; 6]) -> Operative {
        let mut o = op(name, specialty, 0);
        o.stats = [Some(50); 10];
        for (label, v) in ["assault", "demolitions", "electronics", "sniper", "stealth", "leadership"].iter().zip(marks) {
            o.stats[rp::STATS.iter().position(|(_, l)| l == label).unwrap()] = Some(v);
        }
        o
    }

    /// The roster of the owner's run: 24 men, their specialties and marks as their files give them
    fn twenty_four() -> Vec<Operative> {
        [
            ("DuBarry", "Electronics", [84, 76, 100, 66, 73, 81]), ("Chavez", "Assault", [100, 71, 67, 63, 100, 100]), ("Burke", "Assault", [93, 75, 53, 36, 78, 85]), ("Arnavisc", "Assault", [100, 24, 34, 49, 82, 81]), ("Beckenba", "Demolitions", [76, 100, 91, 31, 72, 78]), ("Bogart", "Assault", [98, 20, 20, 51, 73, 96]),
            ("Filatov", "Assault", [91, 62, 36, 59, 70, 82]), ("Haider", "Assault", [89, 42, 55, 61, 74, 75]), ("Hanley", "Assault", [91, 75, 65, 43, 85, 86]), ("Galanos", "Sniper", [50, 45, 22, 96, 99, 88]), ("Johnston", "Sniper", [42, 55, 50, 100, 100, 83]), ("Lofquist", "Electronics", [85, 61, 97, 58, 69, 92]),
            ("Loiselle", "Assault", [94, 49, 70, 50, 78, 85]), ("Rakuzank", "Assault", [96, 50, 52, 73, 80, 85]), ("Murad", "Assault", [97, 16, 50, 42, 88, 86]), ("Maldini", "Recon", [90, 65, 65, 38, 100, 60]), ("McAllen", "Demolitions", [96, 97, 71, 65, 70, 70]), ("Morris", "Demolitions", [80, 99, 54, 63, 71, 72]),
            ("Narino", "Sniper", [39, 60, 56, 97, 90, 80]), ("Noronha", "Assault", [94, 50, 32, 56, 73, 91]), ("Novikov", "Assault", [94, 32, 85, 75, 70, 99]), ("Pak", "Recon", [89, 25, 67, 51, 99, 70]), ("Petersen", "Sniper", [36, 24, 49, 99, 89, 75]), ("Price", "Assault", [96, 71, 63, 52, 89, 95]),
        ]
        .iter()
        .map(|&(n, s, m)| marked(n, s, m))
        .collect()
    }

    /// The plan's teams as that run had them: Gold led by a sniper, two snipers on Red, two shotguns on Green
    fn their_plan() -> Vec<Member> {
        let teams = [["DuBarry", "Chavez", "Burke", "Arnavisc", "Beckenba", "Bogart"], ["Filatov", "Haider", "Hanley", "Galanos", "Johnston", "Lofquist"], ["Loiselle", "Rakuzank", "Murad", "Maldini", "McAllen", "Morris"], ["Narino", "Noronha", "Novikov", "Pak", "Petersen", "Price"]];
        teams.iter().enumerate().flat_map(|(t, men)| men.iter().enumerate().map(move |(at, n)| man(n, t as i32, at as i32))).collect()
    }

    /// The men of each team, as operatives, in place order
    fn teams_of(p: &Proposal, ops: &[Operative]) -> [Vec<usize>; 4] {
        let mut out: [Vec<usize>; 4] = Default::default();
        let mut places = p.places.clone();
        places.sort();
        for (t, _, k) in places {
            out[t].push(k);
        }
        let _ = ops;
        out
    }

    /// A team reads right: a leader who is an assault man (else recon) and never a sniper, the shotguns behind every
    /// other gun but the sniper's, and at most one sniper, last
    fn team_reads_right(team: &[usize], ops: &[Operative], guns: &Guns) {
        let names: Vec<&str> = team.iter().map(|&k| ops[k].name.as_str()).collect();
        assert!(["Assault", "Recon"].contains(&ops[team[0]].specialty.as_str()) && (guns.of)(team[0]) != Gun::Sniper, "leader of {names:?}");
        let rank: Vec<u8> = team[1..].iter().map(|&k| match (guns.of)(k) { Gun::Long => 0, Gun::Shotgun => 1, Gun::Sniper => 2 }).collect();
        assert!(rank.windows(2).all(|w| w[0] <= w[1]), "order of {names:?}: {rank:?}");
        assert!(rank.iter().filter(|r| **r == 2).count() <= 1, "snipers of {names:?}");
    }

    #[test]
    fn the_owners_roster_comes_out_right() {
        let ops = twenty_four();
        let guns = usual(&ops);
        let p = auto_squad(&their_plan(), &Plan::default(), &ops, &headings(), 24, 6, &ALL, &[], None, &guns);
        assert_eq!(p.places.len(), 24);
        let teams = teams_of(&p, &ops);
        for team in &teams {
            team_reads_right(team, &ops, &guns);
            assert_eq!(team.iter().filter(|&&k| (guns.of)(k) == Gun::Sniper).count(), 1, "four snipers, one a team");
        }
        let shotguns: Vec<usize> = teams.iter().map(|t| t.iter().filter(|&&k| (guns.of)(k) == Gun::Shotgun).count()).collect();
        assert!(shotguns.iter().all(|&n| (0..=1).contains(&n)) && shotguns.iter().sum::<usize>() == 3, "three shotguns over three teams: {shotguns:?}");
        // The four best leaders among the assault men lead, one a team in turn
        let leaders: Vec<&str> = teams.iter().map(|t| ops[t[0]].name.split(',').next().unwrap()).collect();
        assert_eq!(leaders, ["Chavez", "Novikov", "Bogart", "Price"]);
    }

    #[test]
    fn each_place_goes_to_the_best_rated_man_of_its_specialty_not_to_the_plans_man() {
        let ops = vec![marked("Ash", "Assault", [60, 0, 0, 0, 0, 90]), marked("Bell", "Sniper", [0, 0, 0, 70, 0, 0]), marked("Cole", "Sniper", [0, 0, 0, 95, 0, 0]), marked("Dunn", "Assault", [99, 0, 0, 0, 0, 50]), marked("Eddy", "Recon", [99, 0, 0, 0, 40, 99]), marked("Finn", "Recon", [20, 0, 0, 0, 90, 10])];
        let plan = [man("Ash", 0, 0), man("Ash", 0, 1), man("Bell", 0, 2), man("Eddy", 0, 3)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 4, 4, &[0], &[], None, &usual(&ops));
        // Ash leads by leadership, Dunn is the better rifleman, Cole the better shot, Finn the better scout
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Dunn".to_string()), (0, 2, "Finn".to_string()), (0, 3, "Cole".to_string())]);
    }

    #[test]
    fn healthy_men_go_before_wounded_ones_of_a_better_mark() {
        let mut ops = vec![marked("Ash", "Assault", [99, 0, 0, 0, 0, 99]), marked("Bell", "Assault", [40, 0, 0, 0, 0, 40]), marked("Cole", "Assault", [30, 0, 0, 0, 0, 30])];
        ops[0].health = 1;
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 2, 4, &[0], &[], None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Bell".to_string()), (0, 1, "Cole".to_string())]);
    }

    #[test]
    fn teams_of_one_to_six_read_right_and_eight_men_are_dealt_in_turn() {
        let ops = twenty_four();
        let guns = usual(&ops);
        for size in 1..=6 {
            let p = auto_squad(&their_plan(), &Plan::default(), &ops, &headings(), 4 * size, size, &ALL, &[], None, &guns);
            assert_eq!(p.places.len(), 4 * size);
            for team in teams_of(&p, &ops) {
                team_reads_right(&team, &ops, &guns);
            }
        }
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None, &guns);
        let assault: Vec<u32> = teams_of(&p, &ops).iter().map(|t| t.iter().map(|&k| ops[k].stats[0].unwrap()).max().unwrap()).collect();
        assert_eq!(p.places.len(), 8);
        assert!(assault.iter().all(|&a| a >= 96), "no team has all the best: {assault:?}");
    }

    #[test]
    fn with_only_snipers_left_the_places_are_still_filled() {
        let ops = vec![marked("Ash", "Sniper", [0, 0, 0, 60, 0, 90]), marked("Bell", "Sniper", [0, 0, 0, 70, 0, 20]), marked("Cole", "Sniper", [0, 0, 0, 80, 0, 10])];
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 3, 4, &[0], &[], None, &usual(&ops));
        assert_eq!(p.places.len(), 3);
        assert_eq!(names(&p, &ops)[0].2, "Ash", "the best leader of the men there are");
    }

    #[test]
    fn a_rogue_spear_roster_with_its_own_guns_follows_the_same_rules() {
        // No demolitions man carries a shotgun here; a recon man does, and there is no assault man to lead
        let ops = vec![marked("Ash", "Recon", [50, 0, 0, 0, 80, 60]), marked("Bell", "Recon", [50, 0, 0, 0, 90, 40]), marked("Cole", "Demolitions", [50, 90, 0, 0, 0, 99]), marked("Dunn", "Sniper", [0, 0, 0, 90, 0, 99]), marked("Eddy", "Electronics", [50, 0, 80, 0, 0, 50])];
        let guns = Guns { of: &|k| match k { 1 => Gun::Shotgun, 3 => Gun::Sniper, _ => Gun::Long }, held: &|_| Gun::Long };
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 5, 6, &[0], &[], None, &guns);
        let order: Vec<&str> = teams_of(&p, &ops)[0].iter().map(|&k| ops[k].name.split(',').next().unwrap()).collect();
        assert_eq!((order[0], order[3], order[4]), ("Ash", "Bell", "Dunn"), "{order:?}");
    }

    #[test]
    fn a_teams_own_auto_keeps_to_the_same_rules_around_the_players_men() {
        let ops = twenty_four();
        let guns = Guns { of: &|k| match k { 9 | 10 | 18 | 22 => Gun::Sniper, _ => Gun::Long }, held: &|m| if m.actor == "Galanos.act" { Gun::Sniper } else { Gun::Long } };
        let roster = Plan { members: vec![man("Galanos", 1, 0)], ..Plan::default() };
        let p = auto_squad(&their_plan(), &roster, &ops, &headings(), 24, 6, &ALL, &[], Some(1), &guns);
        assert_eq!(p.places.len(), 5);
        assert!(p.places.iter().all(|&(t, at, k)| t == 1 && at > 0 && (guns.of)(k) != Gun::Sniper), "the team has its sniper: {:?}", names(&p, &ops));
    }

    #[test]
    fn auto_fills_the_teams_past_the_plans_own_men() {
        let ops: Vec<Operative> = (0..30).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        let plan: Vec<Member> = (0..8).map(|k| man(&format!("M{}", 20 + k), [0, 0, 1, 1, 1, 2, 2, 2][k], [0, 1, 0, 1, 2, 0, 1, 2][k])).collect();
        let per = |p: &Proposal| -> Vec<usize> { (0..TEAMS).map(|t| p.places.iter().filter(|x| x.0 == t).count()).collect() };
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 24, 6, &ALL, &[], None, &usual(&ops));
        assert_eq!(per(&p), [6, 6, 6, 6], "the plan's 8 men, and 16 more");
        assert_eq!(names(&p, &ops)[..3], [(0, 0, "M0".to_string()), (0, 1, "M4".to_string()), (0, 2, "M8".to_string())], "dealt in turn, not the plan's men");
        assert_eq!(p.note, "Auto squad: 24 men proposed in the mission plan's teams, the best rated for each place");
        // Each man in one place, each place once
        let mut at: Vec<(usize, usize)> = p.places.iter().map(|x| (x.0, x.1)).collect();
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), 24);
        // At a cap of 8 the plan's eight men take every place, and nobody is added
        assert_eq!(per(&auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None, &usual(&ops))), [2, 3, 3, 0]);
        // A cap between: the smallest teams are filled first
        assert_eq!(per(&auto_squad(&plan, &Plan::default(), &ops, &headings(), 12, 4, &ALL, &[], None, &usual(&ops))), [3, 3, 3, 3]);
        // One team's own AUTO fills that team, and men already picked count against the cap
        let mut roster = Plan::default();
        roster.members.push(man("M29", 1, 0));
        assert_eq!(per(&auto_squad(&plan, &roster, &ops, &headings(), 24, 6, &ALL, &[], Some(0), &usual(&ops))), [6, 0, 0, 0]);
        assert_eq!(per(&auto_squad(&plan, &roster, &ops, &headings(), 4, 6, &ALL, &[], Some(0), &usual(&ops))), [3, 0, 0, 0]);
    }

    #[test]
    fn no_men_in_the_plan_spreads_the_cap_over_the_teams_with_starts() {
        let ops: Vec<Operative> = (0..30).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[0, 2], &[], None, &usual(&ops));
        let per: Vec<usize> = (0..TEAMS).map(|t| p.places.iter().filter(|x| x.0 == t).count()).collect();
        assert_eq!(per, [4, 0, 4, 0], "eight over the two teams with a start, four each");
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 6, 4, &[0, 1, 2], &[], None, &usual(&ops));
        let per: Vec<usize> = (0..TEAMS).map(|t| p.places.iter().filter(|x| x.0 == t).count()).collect();
        assert_eq!(per, [2, 2, 2, 0], "as evenly as the teams allow");
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 24, 6, &ALL, &[], None, &usual(&ops));
        assert_eq!(p.places.len(), 24, "four teams of six with the setting");
        assert_eq!(p.note, "Auto squad: 24 men proposed over the teams that can start, the best rated for each place");
        // Men alike in every mark go in the game's order
        assert_eq!(names(&auto_squad(&[], &Plan::default(), &ops, &headings(), 2, 4, &[0], &[], None, &usual(&ops)), &ops), [(0, 0, "M0".to_string()), (0, 1, "M1".to_string())]);
    }

    #[test]
    fn auto_never_places_a_man_on_a_team_with_no_start() {
        let ops: Vec<Operative> = (0..10).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        // The plan has men on team 1, which has no start: they are not kept, and nobody goes there
        let plan = [man("M0", 0, 0), man("M1", 1, 0), man("M2", 1, 1)];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &[0], &[], None, &usual(&ops));
        assert!(p.places.iter().all(|x| x.0 == 0), "{:?}", p.places);
        assert_eq!(p.places.len(), 4, "the team with a start is filled, no other");
        assert_eq!(names(&p, &ops)[0], (0, 0, "M0".to_string()));
        // A team's own AUTO on a team with no start does nothing
        assert!(auto_squad(&plan, &Plan::default(), &ops, &headings(), 8, 4, &[0], &[], Some(1), &usual(&ops)).places.is_empty());
        assert!(auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[0, 2], &[], Some(3), &usual(&ops)).places.is_empty());
        // With no men in the plan, only the teams with a start
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[3], &[], None, &usual(&ops));
        assert!(p.places.iter().all(|x| x.0 == 3) && p.places.len() == 4);
    }

    #[test]
    fn lone_wolf_proposes_one_man() {
        let ops: Vec<Operative> = (0..10).map(|k| op(&format!("M{k}"), "Assault", 0)).collect();
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 1, 4, &ALL, &[], None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "M0".to_string())]);
        // A plan of four on a level capped at one: one
        let plan = [man("M3", 0, 0), man("M4", 0, 1), man("M5", 1, 0), man("M6", 1, 1)];
        assert_eq!(auto_squad(&plan, &Plan::default(), &ops, &headings(), 1, 4, &ALL, &[], None, &usual(&ops)).places.len(), 1);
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
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 4, 4, &ALL, &needs, None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Cole".to_string()), (1, 0, "Bell".to_string()), (1, 1, "Haider".to_string())]);
        assert_eq!(p.swaps, [(3, Need::Demolitions, "Disarm the bomb".to_string())]);
        assert_eq!(p.note, "Auto squad: Haider (Demolitions) for Disarm the bomb");
        // A need the squad already meets swaps nobody
        let plan2 = [man("Ash", 0, 0), man("Haider", 0, 1)];
        assert!(auto_squad(&plan2, &Plan::default(), &ops, &headings(), 8, 4, &ALL, &needs, None, &usual(&ops)).swaps.is_empty());
        // No free man of the needed specialty: no swap, and the note says which need is unmet
        let few = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Haider", "Demolitions", 3)];
        let p = auto_squad(&plan[..2], &Plan::default(), &few, &headings(), 8, 4, &ALL, &needs, None, &usual(&ops));
        assert!(p.swaps.is_empty());
        assert!(p.note.contains("no free Demolitions man for Disarm the bomb"), "{}", p.note);
    }

    #[test]
    fn a_leader_is_never_swapped() {
        // Each team has one man, its leader: no one can make room for the specialist
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Haider", "Demolitions", 0)];
        let plan = [man("Ash", 0, 0), man("Bell", 1, 0)];
        let needs = [(Need::Demolitions, "Disarm the bomb".to_string())];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 2, 4, &ALL, &needs, None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (1, 0, "Bell".to_string())]);
        assert!(p.swaps.is_empty());
        assert!(p.note.contains("no place for a Demolitions man for Disarm the bomb"), "the note says the need is unmet: {}", p.note);
        // A man of a needed specialty is not swapped out for another need
        let ops = vec![op("Ash", "Assault", 0), op("Ray", "Recon", 0), op("Haider", "Demolitions", 0)];
        let plan = [man("Ash", 0, 0), man("Ray", 0, 1)];
        let needs = [(Need::Recon, "Stay unseen".to_string()), (Need::Demolitions, "Disarm the bomb".to_string())];
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 2, 4, &ALL, &needs, None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Ash".to_string()), (0, 1, "Ray".to_string())], "the recon man stays, the leader stays");
    }

    #[test]
    fn auto_says_why_it_proposed_nobody() {
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0)];
        assert_eq!(auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &[], &[], None, &usual(&ops)).note, "Auto squad: this mission's plan has no team with a start");
        let hurt = vec![op("Ash", "Assault", 2), op("Bell", "Assault", 3)];
        assert_eq!(auto_squad(&[], &Plan::default(), &hurt, &headings(), 8, 4, &ALL, &[], None, &usual(&ops)).note, "Auto squad: no fit operator is free");
        let mut full = Plan::default();
        full.members = (0..8).map(|k| man(&format!("F{k}"), (k / 2) as i32, (k % 2) as i32)).collect();
        assert_eq!(auto_squad(&[], &full, &ops, &headings(), 8, 4, &ALL, &[], None, &usual(&ops)).note, "Auto squad: the roster is full");
        // The wording never names the game's order
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 8, 4, &ALL, &[], None, &usual(&ops));
        assert_eq!(p.note, "Auto squad: 2 men proposed over the teams that can start, the best rated for each place");
    }

    #[test]
    fn sniper_is_never_forced() {
        let ops = vec![op("Ash", "Assault", 0), op("Bell", "Assault", 0), op("Sam", "Sniper", 0)];
        let plan = [man("Ash", 0, 0), man("Bell", 0, 1)];
        // Kill them all asks for Assault, which the squad has: nothing changes, and no condition kind asks for a sniper
        let needs = needs_of(&VicCond::parse(crate::objectives::KILL_ALL));
        let p = auto_squad(&plan, &Plan::default(), &ops, &headings(), 2, 4, &ALL, &needs, None, &usual(&ops));
        assert!(p.swaps.is_empty() && !p.places.iter().any(|x| x.2 == 2));
        assert!([Need::Demolitions, Need::Electronics, Need::Recon, Need::Assault].iter().all(|n| n.specialty() != 1), "1 is the sniper's place");
    }

    #[test]
    fn wounded_only_when_no_healthy_man_is_left() {
        let ops = vec![op("Ash", "Assault", 1), op("Bell", "Assault", 0), op("Cole", "Assault", 1), op("Dunn", "Recon", 0)];
        let p = auto_squad(&[], &Plan::default(), &ops, &headings(), 3, 4, &[0], &[], None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Bell".to_string()), (0, 1, "Dunn".to_string()), (0, 2, "Ash".to_string())]);
        // The plan's own man has no claim on the place: a healthy one goes before him
        let p = auto_squad(&[man("Cole", 0, 0)], &Plan::default(), &ops, &headings(), 1, 4, &ALL, &[], None, &usual(&ops));
        assert_eq!(names(&p, &ops), [(0, 0, "Bell".to_string())]);
    }
}
