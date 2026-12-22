//! The squad the OPERATORS and GEAR screens built, as a plan `rr` can be started with (`--plan`):
//! the mission's own plan (its teams, where they start, their routes) with the roster's members
//! (their teams, order and kit) in place of its own.

use crate::plan::Plan;
use crate::plan::Member;

/// Whether `members` can be seated by the plan `base`: no more men than the roster and its teams hold, every man on a
/// team of the four, and a start for every team with men in the team's first definition (the one the game starts from).
/// The reason when they cannot
pub fn fit(base: &Plan, members: &[Member]) -> Result<(), String> {
    fit_said(base, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// Our words for a team with men that the plan has no start for (`fit`'s, where the game's text is not at hand)
pub fn no_start(team: usize) -> String {
    format!("This mission has no start for team {}", team + 1)
}

/// `fit` for teams of `size` (the team_size setting; the roster then holds `roster_cap` of it), a team with men and no
/// start refused in `no_start`'s words for that team
pub fn fit_said(base: &Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<(), String> {
    fit_free(base, members, size, level, no_start, None)
}

/// `fit_said`, a team with men and no start fitted when `free` (the mission's zones) can start it
pub fn fit_free(base: &Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<(), String> {
    use crate::shell::roster_page::{roster_cap, MOST_ON_ROSTER, TEAMS};
    // The level's own cap (MaxOperatives, LONE WOLF's one) holds at any size
    let most = level.map_or(roster_cap(size, MOST_ON_ROSTER), |c| c.min(size * TEAMS));
    if members.len() > most {
        return Err(format!("A squad holds at most {most} men, this one has {}", members.len()));
    }
    let mut men = [0usize; TEAMS];
    for m in members {
        match usize::try_from(m.team).ok().filter(|t| *t < TEAMS) {
            Some(t) => men[t] += 1,
            None => return Err(format!("{} is on no team", m.name)),
        }
    }
    for (team, n) in men.iter().enumerate() {
        if *n > size {
            return Err(format!("A team holds at most {size} men, team {} has {n}", team + 1));
        }
        if *n > 0 && !can_start(base, team) && !free.is_some_and(|z| !z.is_empty()) {
            return Err(no_start(team));
        }
    }
    Ok(())
}

/// Whether the plan `base` can start `team`: the team's first definition (the one the game starts from) has a start
pub fn can_start(base: &Plan, team: usize) -> bool {
    base.teams.iter().find(|t| t.number as usize == team).is_some_and(|t| !t.starts.is_empty())
}

/// Which of the four teams the plan `base` can start (`can_start`)
pub fn starts(base: &Plan) -> [bool; crate::shell::roster_page::TEAMS] {
    std::array::from_fn(|team| can_start(base, team))
}

/// The mission's plan `base` with `members` as its roster; the player leads the first team with a man.
/// An error says why the squad cannot be carried by this mission (a team it has no start for)
pub fn with_base(base: Plan, members: &[Member]) -> Result<Plan, String> {
    with_base_said(base, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// `with_base`, a team with men and no start refused in `no_start`'s words
pub fn with_base_said(base: Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<Plan, String> {
    with_base_free(base, members, size, level, no_start, None)
}

/// A start for a team with men that the plan has none for, in the first of `zones` where no team starts (else the
/// first zone); None when there is no zone. The point is the zone's centre at its floor, the heading 0, no route.
/// The launcher's own feature (`launcher_free_start`), not a rule of the game
pub fn free_start(base: &Plan, _team: usize, zones: &[crate::mission::Zone]) -> Option<([f32; 3], i32)> {
    let taken = |z: &crate::mission::Zone| base.teams.iter().any(|t| t.starts.iter().any(|(at, _)| z.contains(*at)));
    let zone = zones.iter().find(|z| !taken(z)).or(zones.first())?;
    let c = zone.center();
    Some(([c[0], zone.min[1], c[2]], 0))
}

/// Gives each team that has men in `members` and no start in `base` one from `free_start`, in team order, no route.
/// A team the mission has no zone for is left as it is (the fit then refuses it)
fn give_free_starts(base: &mut Plan, members: &[Member], zones: &[crate::mission::Zone]) {
    for team in 0..crate::shell::roster_page::TEAMS {
        if !members.iter().any(|m| usize::try_from(m.team) == Ok(team)) || can_start(base, team) {
            continue;
        }
        let Some(start) = free_start(base, team, zones) else { continue };
        match base.teams.iter_mut().find(|t| t.number as usize == team) {
            Some(t) => t.starts.push(start),
            None => base.teams.push(crate::plan::Team { number: team as u32, starts: vec![start], ..Default::default() }),
        }
    }
}

/// `with_base_said`; `free` is the mission's insertion zones when the launcher gives a team with men and no start one
/// (`launcher_free_start` on), None when it refuses such a team
pub fn with_base_free(mut base: Plan, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<Plan, String> {
    if members.is_empty() {
        return Err("The roster is empty".to_string());
    }
    if let Some(zones) = free {
        give_free_starts(&mut base, members, zones);
    }
    fit_said(&base, members, size, level, no_start)?;
    base.members = members.to_vec();
    if let Some(team) = crate::shell::plan_pages::player_team(&base) {
        crate::shell::plan_pages::lead_team(&mut base, team);
    }
    Ok(base)
}

/// The one rule PLAY follows on every screen: the plan to start the mission from, or None to start it as `rr` would
/// (its own plan, nobody put on a squad). `picked` is the plan chosen in the launcher, `default` the mission's own plan
/// (read only when nothing was picked), `members` the roster. A picked plan or a roster makes a plan; a roster alone goes
/// into the mission's own plan; a picked plan with an emptied roster is refused (one with no men of its own is played as it is)
pub fn squad_for(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member]) -> Result<Option<Plan>, String> {
    squad_for_said(picked, default, members, crate::plan::TEAM_SIZE, None, &no_start)
}

/// `squad_for`, a team with men and no start refused in `no_start`'s words (the game's own status prompt, PLAY's)
pub fn squad_for_said(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String) -> Result<Option<Plan>, String> {
    squad_for_free(picked, default, members, size, level, no_start, None)
}

/// The insertion zones of `mission` at `difficulty` (none when the mission or its zones are not found)
pub fn zones_for(mission: &str, difficulty: crate::mission::Difficulty) -> Vec<crate::mission::Zone> {
    crate::mission::named(mission, difficulty).map(|f| crate::mission::layout(&f).insertions).unwrap_or_default()
}

/// `starts` when the launcher gives a team with no start one (`free` the mission's zones, see `with_base_free`): every
/// team can start when the mission has a zone
pub fn starts_free(base: &Plan, free: Option<&[crate::mission::Zone]>) -> [bool; crate::shell::roster_page::TEAMS] {
    let free = free.is_some_and(|z| !z.is_empty());
    std::array::from_fn(|team| free || can_start(base, team))
}

/// `squad_for_said`, a team with men and no start given one in `free`'s zones when `free` is Some (see `with_base_free`)
pub fn squad_for_free(picked: Option<Plan>, default: impl FnOnce() -> Option<Plan>, members: &[Member], size: usize, level: Option<usize>, no_start: &dyn Fn(usize) -> String, free: Option<&[crate::mission::Zone]>) -> Result<Option<Plan>, String> {
    if picked.is_none() && members.is_empty() {
        return Ok(None);
    }
    let base = match picked {
        Some(p) => p,
        None => default().ok_or_else(|| "This mission has no plan to put your squad in".to_string())?,
    };
    if members.is_empty() {
        // The roster is the player's once a plan is picked: emptied, it stays empty
        return if base.members.is_empty() { Ok(Some(base)) } else { Err("The roster is empty: put men on it, or pick the plan again".to_string()) };
    }
    with_base_free(base, members, size, level, no_start, free).map(Some)
}

/// Writes the plan a launch starts from under the launcher's data folder `data`: the file `rr` is given with `--plan`
pub fn write_launched(plan: &Plan, data: &std::path::Path, mission: &str) -> Result<std::path::PathBuf, String> {
    write(plan, &data.join("launch-plans"), mission)
}

/// Keeps `plan` as the plan last played (`plan/mileston.pln` under `data`, where the list of plans looks for it, and our
/// copy of it beside, which the game's menus never delete), once the
/// game is running: written whole beside it under a name of this launch's own (never another launcher's file), then
/// moved over it, so the file is the old one or the new one, never half of either. What could not be done is said, and
/// nothing of it is left
pub fn record_last_played(plan: &Plan, data: &std::path::Path) -> Result<(), String> {
    let last = crate::plan::write::milestone_in(data);
    let dir = last.parent().ok_or_else(|| format!("{}: no folder", last.display()))?;
    let part = write_new(plan, dir, "mileston", "pln.part")?;
    std::fs::rename(&part, &last).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("{}: {e}", last.display())
    })?;
    // The copy, which outlives the game's menus deleting the milestone plan: written from the plan itself, so it
    // never hangs on the milestone plan still being there. One that cannot be put in place is taken away, so it
    // never names an older plan
    let copy = crate::plan::last_played::path(data);
    let part = write_new(plan, dir, crate::plan::last_played::FILE, "part")?;
    std::fs::rename(&part, &copy).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&copy);
        format!("{}: {e}", copy.display())
    })
}

/// The mission's own plan at `difficulty` (None when it names none), as `rr` would start it
pub fn base_for(mission: &str, difficulty: crate::mission::Difficulty) -> Option<Plan> {
    crate::plan::planner::Planner::enter(mission, difficulty, None).map(|p| p.plan)
}

/// Writes the squad's plan for `mission` into `dir` (the launcher's own folder) under a name of this launch's own, so
/// two launchers never hand their games one file, and gives its path
pub fn write(plan: &Plan, dir: &std::path::Path, mission: &str) -> Result<std::path::PathBuf, String> {
    write_new(plan, dir, &format!("squad-{}", mission.to_ascii_lowercase()), "pln")
}

/// Writes `plan` (Latin-1, as `plan::write::save` does) to a new file `<stem>.<this launch's tag>.<ext>` in `dir`, made
/// only when no file has that name, and flushed to the disk before its path is given. A write that fails leaves nothing
fn write_new(plan: &Plan, dir: &std::path::Path, stem: &str, ext: &str) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let bytes: Vec<u8> = crate::plan::write::plan_text(plan).chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect();
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let file = dir.join(format!("{stem}.{}-{n}.{ext}", std::process::id()));
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(f) => f,
            // Left by an earlier program that had this process's number: the next count
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        return match f.write_all(&bytes).and_then(|_| f.sync_all()) {
            Ok(()) => Ok(file),
            Err(e) => {
                drop(f);
                let _ = std::fs::remove_file(&file);
                Err(format!("{}: {e}", file.display()))
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan of two teams, each with a place to start and a route, and one member of its own
    fn base() -> Plan {
        crate::plan::parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Own, Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap()
    }

    fn man(name: &str, team: i32, slot: i32, primary: &str) -> Member {
        Member { id: format!("TeamMember{slot}{team}"), name: name.to_string(), actor: format!("{name}.act"), face: "x.bmp".to_string(), team, slot, kit: "Custom Kit".to_string(), kind: "TEAM MEMBER".to_string(), designation: "[ No Designation ]".to_string(), rating: "3".to_string(), tail: vec!["0".to_string(); 3], head_lines: vec!["none.bmp".to_string(), "dummy.txt".to_string()], labels: vec!["Primary+".to_string(), "Secondary+".to_string()], weapons: vec![primary.to_string(), "none.wpn".to_string()], magazines: vec![5, 0], ammo: vec!["556".to_string(), String::new()], uniform: "team_hrt".to_string(), models: vec!["black_M_a".to_string()], equipment: vec![("medium_black.eq".to_string(), 1), ("ex_frag.eq".to_string(), 3), ("none.eq".to_string(), 1)], ..Member::default() }
    }

    use crate::mission::Zone;

    /// Two zones: the first holds `base()`'s start (1, 2, 3), the second is far off
    fn zones() -> [Zone; 2] {
        [Zone::new([-10.0, 0.0, -10.0], [10.0, 0.0, 10.0]), Zone::new([1000.0, 40.0, 2000.0], [1100.0, 40.0, 2200.0])]
    }

    fn start_of(plan: &Plan, team: u32) -> Option<Vec<([f32; 3], i32)>> {
        plan.teams.iter().find(|t| t.number == team).map(|t| t.starts.clone())
    }

    #[test]
    fn a_staffed_team_with_no_start_starts_in_a_free_insertion_zone() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        // Team 0 stands in the first zone, so team 2 goes to the second, at its centre on its floor
        assert_eq!(start_of(&plan, 2), Some(vec![([1050.0, 40.0, 2100.0], 0)]));
        assert!(can_start(&plan, 2));
        assert_eq!(start_of(&plan, 0), base().teams[0].starts.clone().into(), "the team that had a start keeps it");
    }

    #[test]
    fn with_every_zone_taken_it_starts_in_the_first_zone() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let one = [zones()[0]];
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&one)).unwrap();
        assert_eq!(start_of(&plan, 2), Some(vec![([0.0, 0.0, 0.0], 0)]));
        // Two new teams do not share a zone while another is free
        let squad = [man("A", 1, 0, "pw_m4.wpn"), man("B", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        assert_eq!(start_of(&plan, 1), Some(vec![([1050.0, 40.0, 2100.0], 0)]));
        assert_eq!(start_of(&plan, 2), Some(vec![([0.0, 0.0, 0.0], 0)]), "all zones taken: the first");
    }

    #[test]
    fn a_mission_with_no_insertion_zones_still_refuses_the_team() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base_free(base(), &squad, 4, None, &no_start, Some(&[])).unwrap_err();
        assert_eq!(err, no_start(2));
        assert_eq!(free_start(&base(), 2, &[]), None);
    }

    #[test]
    fn a_picked_plan_is_started_for_a_team_it_has_no_start_for_when_the_setting_is_on() {
        let picked = base();
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        assert!(squad_for_free(Some(picked.clone()), || None, &squad, 4, None, &no_start, None).is_err());
        let plan = squad_for_free(Some(picked), || None, &squad, 4, None, &no_start, Some(&z)).unwrap().unwrap();
        assert!(can_start(&plan, 2));
        // The mission's own plan too
        let plan = squad_for_free(None, || Some(base()), &squad, 4, None, &no_start, Some(&z)).unwrap().unwrap();
        assert!(can_start(&plan, 2));
    }

    #[test]
    fn with_launcher_free_start_off_the_launch_is_refused_as_before() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base_free(base(), &squad, 4, None, &no_start, None).unwrap_err();
        assert_eq!(err, no_start(2));
    }

    #[test]
    fn the_new_team_gets_no_route() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let z = zones();
        let plan = with_base_free(base(), &squad, 4, None, &no_start, Some(&z)).unwrap();
        let t = plan.teams.iter().find(|t| t.number == 2).unwrap();
        assert!(t.steps.is_empty() && t.orders.is_empty() && !t.has_plan, "{t:?}");
        assert_eq!(plan.teams.iter().find(|t| t.number == 0).unwrap().steps, base().teams[0].steps, "the other team's route stays");
        // And it is written and read back as a team that holds at its start
        let back = crate::plan::parse(&crate::plan::write::plan_text(&plan)).unwrap();
        let t = back.teams.iter().find(|t| t.number == 2).unwrap();
        assert_eq!(t.starts.len(), 1);
        assert!(t.steps.is_empty());
    }

    // A mission whose own plan gives some teams no start: with every team staffed, each team gets one in the mission's zones
    #[test]
    fn real_missions_give_the_teams_their_plans_have_no_start_for_a_start_in_their_zones() {
        let Ok(dir) = std::fs::read_dir("data/mission") else { return };
        let (mut seen, mut checked) = (0, 0);
        for e in dir.flatten() {
            let path = e.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("mdf")) {
                continue;
            }
            let Some(plan) = crate::mission::default_plan(&path).and_then(|p| crate::plan::read(&p).ok()) else { continue };
            let zones = crate::mission::layout(&path).insertions;
            if zones.is_empty() || starts(&plan).iter().all(|s| *s) {
                continue;
            }
            seen += 1;
            let squad: Vec<Member> = (0..4).map(|t| man("M", t, 0, "pw_m4.wpn")).collect();
            let got = with_base_free(plan, &squad, 4, None, &no_start, Some(&zones));
            let got = got.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(starts(&got).iter().all(|s| *s), "{}", path.display());
            checked += 1;
        }
        println!("{seen} missions with a team the plan has no start for, {checked} started");
        assert_eq!(seen, checked);
    }

    #[test]
    fn the_squad_is_the_missions_plan_with_the_rosters_men_and_kits() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 0, 1, "pw_g36k.wpn")];
        let plan = with_base(base(), &squad).unwrap();
        // Written by the engine's writer and read back by its reader
        let back = crate::plan::parse(&crate::plan::write::plan_text(&plan)).unwrap();
        let names: Vec<&str> = back.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Chavez", "Price"]);
        assert_eq!(back.members[1].weapons[0], "pw_g36k.wpn");
        assert_eq!(back.members[0].equipment[1], ("ex_frag.eq".to_string(), 3));
        assert_eq!((back.members[0].team, back.members[1].team), (0, 0));
        assert_eq!(back.teams.len(), 1);
        assert!(back.teams[0].has_plan, "the mission's route stays");
        assert_eq!(back.teams[0].starts.len(), 1);
        assert_eq!(back.mission, "A.THT");
        assert_eq!(back.members.iter().filter(|m| m.avatar).count(), 1, "one man is the player");
        assert!(back.members[0].avatar, "the leader of the first team with a man");
    }

    #[test]
    fn a_team_the_mission_has_no_start_for_cannot_be_carried() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn"), man("Price", 2, 0, "pw_m4.wpn")];
        let err = with_base(base(), &squad).unwrap_err();
        assert!(err.contains("team 3") || err.contains("GREEN"), "{err}");
    }

    #[test]
    fn nothing_picked_and_nobody_on_the_roster_starts_the_mission_as_it_is() {
        assert_eq!(squad_for(None, || panic!("not read"), &[]), Ok(None));
    }

    #[test]
    fn a_roster_alone_goes_into_the_missions_own_plan() {
        let squad = [man("Chavez", 0, 0, "pw_m4.wpn")];
        let plan = squad_for(None, || Some(base()), &squad).unwrap().unwrap();
        assert_eq!(plan.members[0].name, "Chavez");
        assert!(plan.teams[0].has_plan);
    }

    #[test]
    fn an_emptied_roster_does_not_bring_the_picked_plans_men_back() {
        let mut picked = base();
        picked.teams[0].steps.push("x".to_string());
        let err = squad_for(Some(picked.clone()), || panic!("not read"), &[]).unwrap_err();
        assert!(err.to_lowercase().contains("empty"), "{err}");
        // A picked plan that has no men of its own is played as it is
        picked.members.clear();
        assert_eq!(squad_for(Some(picked.clone()), || panic!("not read"), &[]).unwrap(), Some(picked));
    }

    #[test]
    fn a_picked_plan_is_the_base_for_the_rosters_men() {
        let mut picked = base();
        picked.teams[0].steps.push("x".to_string());
        let squad = [man("Price", 0, 0, "pw_m4.wpn")];
        let with = squad_for(Some(picked.clone()), || panic!("not read"), &squad).unwrap().unwrap();
        assert_eq!(with.members[0].name, "Price");
        assert_eq!(with.teams, picked.teams, "the picked plan's routes stay");
    }

    #[test]
    fn a_squad_the_mission_cannot_carry_is_an_error_for_a_picked_plan_too() {
        let squad = [man("Price", 2, 0, "pw_m4.wpn")];
        assert!(squad_for(Some(base()), || None, &squad).is_err());
        assert!(squad_for(None, || None, &[man("A", 0, 0, "pw_m4.wpn")]).unwrap_err().contains("no plan"));
    }

    #[test]
    fn the_teams_a_plan_can_start_are_those_whose_first_definition_has_a_start() {
        let mut b = base();
        assert_eq!(starts(&b), [true, false, false, false]);
        let mut third = b.teams[0].clone();
        third.number = 2;
        b.teams.push(third);
        assert_eq!(starts(&b), [true, false, true, false]);
        b.teams[0].starts.clear();
        assert_eq!(starts(&b), [false, false, true, false]);
    }

    #[test]
    fn no_men_is_no_squad() {
        assert!(with_base(base(), &[]).is_err());
    }

    #[test]
    fn a_team_whose_first_definition_has_no_start_cannot_be_carried() {
        // The engine starts a team from the first definition of its number
        let mut b = base();
        let second = b.teams[0].clone();
        b.teams[0].starts.clear();
        b.teams.push(second);
        assert!(with_base(b, &[man("Chavez", 0, 0, "pw_m4.wpn")]).is_err());
    }

    #[test]
    fn a_roster_the_game_cannot_seat_is_refused() {
        let five: Vec<Member> = (0..5).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        let err = with_base(base(), &five).unwrap_err();
        assert!(err.contains('4') || err.to_lowercase().contains("team"), "{err}");
        let mut b = base();
        for n in 1..4 {
            let mut t = b.teams[0].clone();
            t.number = n;
            b.teams.push(t);
        }
        let nine: Vec<Member> = (0..9).map(|i| man("A", i % 4, i / 4, "pw_m4.wpn")).collect();
        assert!(with_base(b, &nine).is_err());
    }

    #[test]
    fn a_squad_takes_the_team_size_it_is_played_at() {
        let mut b = base();
        for n in 1..4 {
            let mut t = b.teams[0].clone();
            t.number = n;
            b.teams.push(t);
        }
        let six: Vec<Member> = (0..6).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        assert!(with_base_said(b.clone(), &six, 6, None, &no_start).is_ok(), "six a team at six");
        let err = with_base_said(b.clone(), &six, 4, None, &no_start).unwrap_err();
        assert!(err.contains("at most 4"), "{err}");
        let all: Vec<Member> = (0..24).map(|i| man("A", i % 4, i / 4, "pw_m4.wpn")).collect();
        assert!(with_base_said(b.clone(), &all, 6, None, &no_start).is_ok(), "24 in all at six");
        assert!(with_base_said(b.clone(), &all[..20], 5, None, &no_start).is_ok(), "20 in all at five");
        // The level's own cap (MaxOperatives, LONE WOLF's one) holds at any size
        for size in [4, 6] {
            let err = with_base_said(b.clone(), &all[..3], size, Some(2), &no_start).unwrap_err();
            assert!(err.contains("at most 2"), "size {size}: {err}");
            assert!(with_base_said(b.clone(), &all[..2], size, Some(2), &no_start).is_ok());
            assert!(with_base_said(b.clone(), &all[..2], size, Some(1), &no_start).is_err(), "LONE WOLF: one");
        }
        assert!(squad_for_said(None, || Some(b.clone()), &all, 6, None, &no_start).is_ok_and(|p| p.is_some_and(|p| p.members.len() == 24)));
        // A picked plan is offered when some team size the setting has seats it; PLAY then asks the size chosen
        let mut picked = b.clone();
        picked.members = six.clone();
        assert_eq!(crate::launcher::plan_pick::problem(&picked), None);
        picked.members = (0..7).map(|i| man("A", 0, i, "pw_m4.wpn")).collect();
        assert!(crate::launcher::plan_pick::problem(&picked).is_some(), "seven a team fits no size");
    }

    #[test]
    fn the_plan_a_launch_wrote_is_the_one_listed_as_last_played() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        let file = write_launched(&plan, dir.path(), "A").unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert!(file.is_file());
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan")]);
        let last = listed.iter().find(|e| e.kind == crate::launcher::plan_pick::Kind::Last).expect("a last played plan");
        assert_eq!(last.plan.as_ref().unwrap().members[0].name, "Chavez");
    }

    #[test]
    fn the_last_played_row_reads_our_copy_after_the_delete() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        // The game's menus delete the milestone plan when a mode is started
        std::fs::remove_file(crate::plan::write::milestone_in(dir.path())).unwrap();
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan")]);
        let last: Vec<_> = listed.iter().filter(|e| e.kind == crate::launcher::plan_pick::Kind::Last).collect();
        assert_eq!(last.len(), 1, "one last played row: {:?}", listed.iter().map(|e| &e.name).collect::<Vec<_>>());
        assert_eq!(last[0].path.as_deref(), Some(crate::plan::last_played::path(dir.path()).as_path()));
        assert_eq!(last[0].plan.as_ref().unwrap().members[0].name, "Chavez");
        assert!(!listed.iter().any(|e| e.kind == crate::launcher::plan_pick::Kind::Saved), "our copy is no saved plan");
    }

    #[test]
    fn a_mission_played_from_the_planning_pages_after_a_launch_leaves_the_launched_one_no_last_played_row() {
        let dir = tempfile::tempdir().unwrap();
        // The launcher plays A
        let a = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&a, dir.path()).unwrap();
        // Then the planning pages play B
        let b_file = dir.path().join("b.pln");
        std::fs::write(&b_file, crate::plan::write::plan_text(&a).replace("A.THT", "B.THT")).unwrap();
        let b = crate::plan::planner::Planner::load("B", crate::mission::Difficulty::Medium, &b_file).unwrap();
        b.write_milestone(dir.path()).unwrap();
        let kind = |m: &str| crate::launcher::plan_pick::list(m, None, None, &[dir.path().join("plan")]).iter().filter(|e| e.kind == crate::launcher::plan_pick::Kind::Last).count();
        assert_eq!(kind("A"), 0, "A was not the mission last played");
        assert_eq!(kind("B"), 1);
        // An older milestone plan of A in another plan folder (an install's) is not the plan last played either
        let install = dir.path().join("install-plan");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::write(install.join("mileston.pln"), crate::plan::write::plan_text(&a)).unwrap();
        let listed = crate::launcher::plan_pick::list("A", None, None, &[dir.path().join("plan"), install]);
        assert!(!listed.iter().any(|e| e.kind == crate::launcher::plan_pick::Kind::Last));
    }

    #[test]
    fn the_plan_last_played_is_moved_over_the_old_one_whole() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(last.parent().unwrap()).unwrap();
        std::fs::write(&last, b"older plan").unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert_eq!(crate::plan::parse(&std::fs::read_to_string(&last).unwrap()).unwrap().members[0].name, "Chavez");
        let mut left: Vec<_> = std::fs::read_dir(last.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        assert_eq!(left, [crate::plan::last_played::FILE, "mileston.pln"]);
    }

    #[test]
    fn each_launch_gets_a_squad_plan_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        let first = write_launched(&plan, dir.path(), "A").unwrap();
        let second = write_launched(&plan, dir.path(), "A").unwrap();
        assert_ne!(first, second, "two launchers would hand their games one file");
        assert!(first.is_file() && second.is_file());
    }

    #[test]
    fn another_launchers_half_written_plan_last_played_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        std::fs::create_dir_all(last.parent().unwrap()).unwrap();
        // What the old shared name held while another launcher wrote it
        let theirs = last.with_extension("pln.part");
        std::fs::write(&theirs, b"another launcher, half way").unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        record_last_played(&plan, dir.path()).unwrap();
        assert_eq!(std::fs::read(&theirs).unwrap(), b"another launcher, half way");
        assert_eq!(crate::plan::parse(&std::fs::read_to_string(&last).unwrap()).unwrap().members[0].name, "Chavez");
    }

    #[test]
    fn a_plan_last_played_that_cannot_be_put_in_place_says_so_and_leaves_no_part() {
        let dir = tempfile::tempdir().unwrap();
        let last = crate::plan::write::milestone_in(dir.path());
        // A folder with something in it where the file goes: the move cannot replace it
        std::fs::create_dir_all(last.join("held")).unwrap();
        let plan = with_base(base(), &[man("Chavez", 0, 0, "pw_m4.wpn")]).unwrap();
        assert!(record_last_played(&plan, dir.path()).is_err());
        let left: Vec<_> = std::fs::read_dir(last.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(left, ["mileston.pln"], "{left:?}");
    }
}
