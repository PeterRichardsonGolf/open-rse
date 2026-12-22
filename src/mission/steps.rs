//! The steps of a terrorist's plan, typed. Each line between `BeginPlan` and `EndPlan` of a
//! mission's difficulty file (`data/mission/*.mdf`) is a word and its arguments; a few steps
//! (`PatrolPath`) take the lines after them too. What a field means is written where the data
//! settles it. A line that is not one of these words, or whose arguments do not fit, is
//! `Step::Other` with the line as written: it never fails a plan.
//!
//! The terrorist plans differ from the team plans of `plan::steps` in the order of their
//! places: `Snipe`, `Cover` and `GrenadeLocation` give the place to watch or hit first, and the
//! place to stand at second (a sniper's second place is where it starts, a thrower's second
//! place is the last `MoveTo` before it).

use crate::plan::Grenade;

type V3 = [f32; 3];

/// One step of a terrorist's plan
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// `MoveTo x y z flag`: go to the point (the flag is 0 or 1, as in the team plans)
    MoveTo { at: V3, flag: i32 },
    /// `PatrolPath Once n` and the `n` points after it (each `x y z flag`): go through them once
    PatrolPath(Vec<V3>),
    PlanLoop,
    EndLoop,
    PlanTrack,
    EndTrack,
    /// `ChangeSpeed v`: move at `v` units a second from here on
    ChangeSpeed(f32),
    /// `GuardSpot plus seconds flag`: stand guard where it is for that many seconds (10000 is
    /// as good as for good), then go on to the next step. The flag is 0, or 1 on 453 of the
    /// 10000 second guards: its meaning is not known.
    GuardSpot { seconds: f32, flag: i32 },
    AddZone(u32),
    ClearZones,
    PatrolZones,
    /// `Cover watch at -1`: take cover at the second place, watching the first
    Cover { watch: V3, at: V3 },
    /// `Defend x y z -1`: go to the point and hold it
    Defend { at: V3 },
    /// `Snipe target at -1`: go to the second place, and hold it watching the first
    Snipe { target: V3, at: V3 },
    /// `GrenadeLocation kind target from -1`: throw a grenade at the first place, from the
    /// second
    GrenadeLocation { grenade: Grenade, target: V3, from: V3 },
    /// `GrenadeRoom kind -1 x y z`: throw a grenade into the room at the point, from where it is
    GrenadeRoom { grenade: Grenade, at: V3 },
    /// `ManipulateObject "name"`: go to the mission's object of that name and work it
    ManipulateObject(String),
    /// `SearchAndDestroy "name"`: hunt a character by name
    SearchAndDestroy(String),
    EngageHostages(bool),
    /// `TargetActor "name"`, `EscortHostage "name"`
    TargetActor(String),
    /// `EscortHostage "name"` and the `BeginPlan` .. `EndPlan` after it: the walk with the hostage
    EscortHostage { name: String, walk: Vec<Step> },
    /// `UseRadio`: call for help, which the other teams hear as an alarm
    UseRadio,
    /// `RadioCheckIn`, then a line `n t1 .. tn` (the seconds of the check-ins) and a line of
    /// the interval after them
    RadioCheckIn { times: Vec<f32>, interval: f32 },
    /// `PlaySound word`, `PlayAnimation word`
    PlaySound(String),
    PlayAnimation(String),
    /// `KillSelf Wound`: take its own life, as the wound says
    KillSelf(String),
    ActivateTeam(String),
    SetBreachingCharge(V3),
    DetonateBreachingCharge,
    Surrender,
    /// A line not understood, as written
    Other(String),
}

/// Whether the word is a `ROE` one: those are the plan's, not a step
pub fn is_roe(line: &str) -> bool {
    line.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("ROE"))
}

fn point(words: &mut std::str::SplitWhitespace) -> Option<V3> {
    let v: Vec<f32> = words.take(3).filter_map(|n| n.parse().ok()).collect();
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

/// What follows the word, without the quotes
fn name(line: &str) -> String {
    line.split_once(char::is_whitespace).map_or("", |(_, rest)| rest).trim().trim_matches('"').to_string()
}

/// The steps of a plan's lines (the `ROE` ones, which are not steps, left out), in order: a
/// `PatrolPath` takes the lines of its points
pub fn parse(lines: &[String]) -> Vec<Step> {
    let mut out = Vec::new();
    let mut lines = lines.iter().filter(|l| !is_roe(l)).peekable();
    while let Some(line) = lines.next() {
        let mut words = line.split_whitespace();
        let Some(word) = words.next() else { continue };
        // A plan's own markers, which some files repeat inside a plan, are no steps
        if word.eq_ignore_ascii_case("BeginPlan") || word.eq_ignore_ascii_case("EndPlan") {
            continue;
        }
        let is = |w: &str| word.eq_ignore_ascii_case(w);
        let step = (|| -> Option<Step> {
            Some(match () {
                _ if is("MoveTo") => Step::MoveTo { at: point(&mut words)?, flag: words.next()?.parse().ok()? },
                _ if is("PatrolPath") => {
                    let n: usize = words.nth(1)?.parse().ok()?;
                    let points = lines.by_ref().take(n).filter_map(|p| point(&mut p.split_whitespace())).collect();
                    Step::PatrolPath(points)
                }
                _ if is("PlanLoop") => Step::PlanLoop,
                _ if is("EndLoop") => Step::EndLoop,
                _ if is("PlanTrack") => Step::PlanTrack,
                _ if is("EndTrack") => Step::EndTrack,
                _ if is("ChangeSpeed") => Step::ChangeSpeed(words.next()?.parse().ok()?),
                _ if is("GuardSpot") => {
                    words.next().filter(|w| w.eq_ignore_ascii_case("plus"))?;
                    Step::GuardSpot { seconds: words.next()?.parse().ok()?, flag: words.next()?.parse().ok()? }
                }
                _ if is("AddZone") => Step::AddZone(words.next()?.parse().ok()?),
                _ if is("ClearZones") => Step::ClearZones,
                _ if is("PatrolZones") => Step::PatrolZones,
                _ if is("Cover") => Step::Cover { watch: point(&mut words)?, at: point(&mut words)? },
                _ if is("Defend") => Step::Defend { at: point(&mut words)? },
                _ if is("Snipe") => Step::Snipe { target: point(&mut words)?, at: point(&mut words)? },
                _ if is("GrenadeLocation") => {
                    let grenade = grenade(words.next()?)?;
                    Step::GrenadeLocation { grenade, target: point(&mut words)?, from: point(&mut words)? }
                }
                _ if is("GrenadeRoom") => {
                    let grenade = grenade(words.next()?)?;
                    words.next()?;
                    Step::GrenadeRoom { grenade, at: point(&mut words)? }
                }
                _ if is("ManipulateObject") => Step::ManipulateObject(name(line)),
                _ if is("SearchAndDestroy") => Step::SearchAndDestroy(name(line)),
                _ if is("EngageHostagesOn") => Step::EngageHostages(true),
                _ if is("EngageHostagesOff") => Step::EngageHostages(false),
                _ if is("TargetActor") => Step::TargetActor(name(line)),
                _ if is("EscortHostage") => {
                    // The walk with the hostage is the plan that follows, `BeginPlan` to its own `EndPlan`
                    let mut walk = Vec::new();
                    if lines.next_if(|l| l.trim().eq_ignore_ascii_case("BeginPlan")).is_some() {
                        let mut depth = 0;
                        while let Some(l) = lines.next() {
                            match l.trim() {
                                w if w.eq_ignore_ascii_case("BeginPlan") => depth += 1,
                                w if w.eq_ignore_ascii_case("EndPlan") && depth == 0 => break,
                                w if w.eq_ignore_ascii_case("EndPlan") => depth -= 1,
                                _ => {}
                            }
                            walk.push(l.clone());
                        }
                    }
                    Step::EscortHostage { name: name(line), walk: parse(&walk) }
                }
                _ if is("UseRadio") => Step::UseRadio,
                _ if is("RadioCheckIn") => {
                    let times: Vec<f32> = lines.next()?.split_whitespace().skip(1).filter_map(|t| t.parse().ok()).collect();
                    Step::RadioCheckIn { times, interval: lines.next()?.split_whitespace().next()?.parse().ok()? }
                }
                _ if is("PlaySound") => Step::PlaySound(name(line)),
                _ if is("PlayAnimation") => Step::PlayAnimation(name(line)),
                _ if is("KillSelf") => Step::KillSelf(name(line)),
                _ if is("ActivateTeam") => Step::ActivateTeam(name(line)),
                _ if is("SetBreachingCharge") => Step::SetBreachingCharge(point(&mut words)?),
                _ if is("DetonateBreachingCharge") => Step::DetonateBreachingCharge,
                _ if is("Surrender") => Step::Surrender,
                _ => return None,
            })
        })();
        out.push(step.unwrap_or_else(|| Step::Other(line.clone())));
    }
    out
}

fn grenade(word: &str) -> Option<Grenade> {
    if word.eq_ignore_ascii_case("FragGrenade") {
        Some(Grenade::FragGrenade)
    } else if word.eq_ignore_ascii_case("Flashbang") {
        Some(Grenade::Flashbang)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(lines: &[&str]) -> Vec<Step> {
        parse(&lines.iter().map(|l| l.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn each_terrorist_step_parses_with_its_arguments() {
        let s = steps(&[
            "MoveTo 1 2 3 1", "PlanLoop", "EndLoop", "PlanTrack", "EndTrack", "ChangeSpeed 250", "GuardSpot plus 4 0", "GuardSpot plus 10000 1",
            "AddZone 3", "ClearZones", "PatrolZones", "Cover 1 2 3  4 5 6 -1", "Defend 1 2 3  -1", "Snipe 1 2 3 4 5 6 -1",
            "GrenadeLocation FragGrenade 1 2 3 4 5 6 -1", "GrenadeLocation Flashbang 1 2 3 4 5 6 -1", "GrenadeRoom FragGrenade -1 7 8 9",
            "ManipulateObject \"Big Red Button\"", "SearchAndDestroy \"Female VIP\"", "EngageHostagesOn", "EngageHostagesOff",
            "TargetActor \"General 2\"", "EscortHostage \"General\"", "UseRadio", "RadioCheckIn", "\t3 15 30 45\t", "\t60", "PlaySound Intruders",
            "PlayAnimation Salute", "KillSelf BulletToHeadFront", "ActivateTeam \"BusDriver\"", "SetBreachingCharge 1 2 3", "Surrender",
        ]);
        assert!(s.iter().all(|s| !matches!(s, Step::Other(_))), "{s:?}");
        assert_eq!(s[0], Step::MoveTo { at: [1.0, 2.0, 3.0], flag: 1 });
        assert_eq!(s[6], Step::GuardSpot { seconds: 4.0, flag: 0 });
        assert_eq!(s[11], Step::Cover { watch: [1.0, 2.0, 3.0], at: [4.0, 5.0, 6.0] });
        assert_eq!(s[12], Step::Defend { at: [1.0, 2.0, 3.0] });
        assert_eq!(s[13], Step::Snipe { target: [1.0, 2.0, 3.0], at: [4.0, 5.0, 6.0] });
        assert_eq!(s[14], Step::GrenadeLocation { grenade: Grenade::FragGrenade, target: [1.0, 2.0, 3.0], from: [4.0, 5.0, 6.0] });
        assert_eq!(s[15], Step::GrenadeLocation { grenade: Grenade::Flashbang, target: [1.0, 2.0, 3.0], from: [4.0, 5.0, 6.0] });
        assert_eq!(s[16], Step::GrenadeRoom { grenade: Grenade::FragGrenade, at: [7.0, 8.0, 9.0] });
        assert_eq!(s[17], Step::ManipulateObject("Big Red Button".into()));
        assert_eq!(s[22], Step::EscortHostage { name: "General".into(), walk: Vec::new() });
        assert_eq!(s[24], Step::RadioCheckIn { times: vec![15.0, 30.0, 45.0], interval: 60.0 });
        assert_eq!(s[27], Step::KillSelf("BulletToHeadFront".into()));
    }

    /// BT02's hard defence sends a lone frag thrower (team "MedWaveFrag"): its plan line names the place it throws at first,
    /// then the place it throws from, then the go code. The place it throws from is on its start's floor; the target is a
    /// floor lower.
    #[test]
    fn a_grenade_location_line_reads_its_target_then_its_throw_from_point() {
        let Ok(teams) = super::super::read(std::path::Path::new("data/mission/BT02_DEFHard.mdf")) else { return };
        let team = teams.iter().find(|t| t.name == "MedWaveFrag").expect("the frag thrower's team");
        let line = team.plan.steps.iter().find(|l| l.trim_start().starts_with("GrenadeLocation")).expect("its GrenadeLocation line");
        let words: Vec<&str> = line.split_whitespace().collect();
        let num = |k: usize| words[k].parse::<f32>().unwrap();
        let Step::GrenadeLocation { grenade, target, from } = parse(std::slice::from_ref(line))[0].clone() else { panic!("{line}") };
        assert_eq!(grenade, Grenade::FragGrenade);
        assert_eq!(target, [num(2), num(3), num(4)], "{line}");
        assert_eq!(from, [num(5), num(6), num(7)], "{line}");
        assert_eq!(words[8], "-1", "no go code: {line}");
        let start = team.starts[0].0;
        assert_eq!(from[1], start[1], "throws from its start's floor");
        assert!(target[1] < from[1], "at the floor below: {line}");
    }

    #[test]
    fn an_escort_takes_the_plan_after_it_as_its_walk() {
        let s = steps(&["EscortHostage \"General\"", "BeginPlan", "MoveTo 1 2 3 0", "ROE Defend", "MoveTo 4 5 6 1", "EndPlan", "MoveTo 7 8 9 0", "DetonateBreachingCharge"]);
        assert_eq!(s, [
            Step::EscortHostage { name: "General".into(), walk: vec![Step::MoveTo { at: [1.0, 2.0, 3.0], flag: 0 }, Step::MoveTo { at: [4.0, 5.0, 6.0], flag: 1 }] },
            Step::MoveTo { at: [7.0, 8.0, 9.0], flag: 0 },
            Step::DetonateBreachingCharge,
        ]);
    }

    #[test]
    fn a_patrol_path_takes_the_lines_of_its_points_and_roe_is_no_step() {
        let s = steps(&["ROE Advance", "PatrolPath Once 2", "\t\t1 2 3 0", "\t\t4 5 6 1", "MoveTo 7 8 9 0", "ROE Blitz"]);
        assert_eq!(s, [Step::PatrolPath(vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]), Step::MoveTo { at: [7.0, 8.0, 9.0], flag: 0 }]);
    }

    #[test]
    fn what_is_not_understood_is_kept_as_written() {
        for line in ["Dance 1 2 3", "MoveTo 1 2", "GrenadeRoom Smoke -1 1 2 3", "GuardSpot minus 4 0", "Snipe 1 2 3"] {
            assert_eq!(steps(&[line]), [Step::Other(line.to_string())], "{line}");
        }
    }

    /// Every step of every terrorist plan in the game's missions, counted by word
    #[test]
    fn every_terrorist_step_the_data_uses_is_understood() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let mut counts: std::collections::BTreeMap<&'static str, usize> = Default::default();
        let (mut files, mut other) = (0, Vec::new());
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdf"))) {
            // A file the teams reader refuses (BT08_LWF.mdf runs two team names together) has no plans to count
            let Ok(teams) = super::super::read(&path) else { continue };
            files += 1;
            for team in teams.iter().filter(|t| t.terrorists) {
                for plan in std::iter::once(&team.plan).chain(team.reactions.iter().map(|r| &r.plan)) {
                    for step in parse(&plan.steps) {
                        let word = match &step {
                            Step::MoveTo { .. } => "MoveTo",
                            Step::PatrolPath(_) => "PatrolPath",
                            Step::PlanLoop => "PlanLoop",
                            Step::EndLoop => "EndLoop",
                            Step::PlanTrack => "PlanTrack",
                            Step::EndTrack => "EndTrack",
                            Step::ChangeSpeed(_) => "ChangeSpeed",
                            Step::GuardSpot { .. } => "GuardSpot",
                            Step::AddZone(_) => "AddZone",
                            Step::ClearZones => "ClearZones",
                            Step::PatrolZones => "PatrolZones",
                            Step::Cover { .. } => "Cover",
                            Step::Defend { .. } => "Defend",
                            Step::Snipe { .. } => "Snipe",
                            Step::GrenadeLocation { grenade: Grenade::FragGrenade, .. } => "GrenadeLocation Frag",
                            Step::GrenadeLocation { grenade: Grenade::Flashbang, .. } => "GrenadeLocation Flash",
                            Step::GrenadeRoom { .. } => "GrenadeRoom",
                            Step::ManipulateObject(_) => "ManipulateObject",
                            Step::SearchAndDestroy(_) => "SearchAndDestroy",
                            Step::EngageHostages(_) => "EngageHostages",
                            Step::TargetActor(_) => "TargetActor",
                            Step::EscortHostage { .. } => "EscortHostage",
                            Step::UseRadio => "UseRadio",
                            Step::RadioCheckIn { .. } => "RadioCheckIn",
                            Step::PlaySound(_) => "PlaySound",
                            Step::PlayAnimation(_) => "PlayAnimation",
                            Step::KillSelf(_) => "KillSelf",
                            Step::ActivateTeam(_) => "ActivateTeam",
                            Step::SetBreachingCharge(_) => "SetBreachingCharge",
                            Step::DetonateBreachingCharge => "DetonateBreachingCharge",
                            Step::Surrender => "Surrender",
                            Step::Other(l) => {
                                other.push(format!("{}: {l}", path.display()));
                                continue;
                            }
                        };
                        *counts.entry(word).or_default() += 1;
                    }
                }
            }
        }
        println!("{files} files: {counts:#?}");
        assert!(other.is_empty(), "{} steps not understood: {:#?}", other.len(), &other[..other.len().min(10)]);
        if files >= 570 {
            // The Black Ops data: its terrorist plans, base and trigger plans together
            for (word, least) in [("GrenadeLocation Frag", 100), ("GrenadeLocation Flash", 3), ("GrenadeRoom", 50), ("Defend", 500), ("Snipe", 400), ("ManipulateObject", 800), ("UseRadio", 400)] {
                assert!(counts.get(word).copied().unwrap_or(0) >= least, "{word}: {:?}", counts.get(word));
            }
        }
    }
}
