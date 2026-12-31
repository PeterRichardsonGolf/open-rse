//! The plan the planning pages share: one plan for a mission, loaded when the pages are entered
//! (the campaign's copy when there is one, else the plan the mission names as its default), changed
//! by the pages, and written as the milestone plan on the way to the action, which the game then
//! starts from.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{write, Plan, Team};
use crate::mission::{self, Difficulty};

/// The plan the planning pages hold for one mission
#[derive(Clone, Debug, PartialEq)]
pub struct Planner {
    /// The mission's name, as the game is started with it (`cl01_hrc`)
    pub mission: String,
    pub difficulty: Difficulty,
    pub plan: Plan,
    /// The file it was loaded from
    pub source: PathBuf,
}

/// The name a plan made from the mission file `file` alone carries on its mission line
pub fn own_name(file: &Path) -> Option<String> {
    mission::definition(file)?.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// A one-shot's plan names its own mission file, whichever mission's default plan it started from
pub fn stamp(plan: &mut Plan, mission: &str) {
    if mission::typed_name(mission).is_some() {
        plan.mission = mission.to_string();
    }
}

impl Planner {
    /// The plan for a mission on entering its planning pages: the campaign's copy when `campaign`
    /// names a file that exists, else the mission's default plan. None when the mission has
    /// neither (a mission with no plan to show).
    pub fn enter(mission: &str, difficulty: Difficulty, campaign: Option<&Path>) -> Option<Planner> {
        let file = mission::named(mission, difficulty)?;
        let source = Planner::pick_source(campaign, mission::default_plan(&file), own_name(&file).as_deref())?;
        Planner::load(mission, difficulty, &source)
            .inspect_err(|e| eprintln!("no plan for the planning pages: {e:#}"))
            .ok()
    }

    /// The planner of a mission that names no default plan, made from the mission alone
    pub fn from_mission(mission: &str, difficulty: Difficulty) -> Option<Planner> {
        let file = mission::definition(&mission::named(mission, difficulty)?)?;
        Planner::of_mission_file(mission, difficulty, &file)
    }

    /// `from_mission` with the mission's file given: its map and folder, nobody on the roster, and the four teams
    /// with no start and no step
    pub fn of_mission_file(mission: &str, difficulty: Difficulty, file: &Path) -> Option<Planner> {
        let text = std::fs::read(file).ok()?;
        let (map, dir, _) = crate::shell::content::mission_header(&String::from_utf8_lossy(&text))?;
        let teams = (0..4).map(|number| Team { number, ..Team::default() }).collect();
        let plan = Plan { map, dir, mission: file.file_name()?.to_string_lossy().into_owned(), members: Vec::new(), teams };
        Some(Planner { mission: mission.to_string(), difficulty, plan, source: file.to_path_buf() })
    }

    /// The file the pages load: the campaign's copy when it exists and its mission file line (the
    /// third line) is, exactly and case included, the one the mission's default plan has (the line
    /// our writer puts there is the loaded plan's own, so a retry of the mission finds its copy and
    /// the next mission does not); else the mission's default plan
    pub fn pick_source(campaign: Option<&Path>, default: Option<PathBuf>, mission_file: Option<&str>) -> Option<PathBuf> {
        let line = |p: &Path| super::read(p).ok().map(|plan| plan.mission);
        let copy = campaign.filter(|c| c.is_file()).filter(|c| {
            // With no default plan, the mission's own file name
            let wanted = default.as_deref().and_then(line).or_else(|| mission_file.map(String::from));
            wanted.is_some() && line(c) == wanted
        });
        copy.map(Path::to_path_buf).or(default)
    }

    /// The planner with nothing of the plan in it, as the planning pages hold it when HQ's plan is
    /// not taken: no operatives, and no steps for any team. What the file says of the level (its
    /// map, folder and mission file) and where each team can start stay, as the pages and the game
    /// need them (whether the original keeps them is not known).
    pub fn blanked(mut self) -> Planner {
        self.plan.members.clear();
        for team in &mut self.plan.teams {
            team.steps.clear();
            team.orders.clear();
            team.has_plan = false;
        }
        self
    }

    pub fn load(mission: &str, difficulty: Difficulty, source: &Path) -> Result<Planner> {
        let mut plan = super::read(source)?;
        stamp(&mut plan, mission);
        Ok(Planner { mission: mission.to_string(), difficulty, plan, source: source.to_path_buf() })
    }

    /// Going to action: write the plan as the milestone plan under `root` (our user data folder,
    /// never the game's data), and the copy of it the launcher reads, and give its path, which the
    /// game is started with (`--plan`)
    pub fn write_milestone(&self, root: &Path) -> Result<PathBuf> {
        let path = write::milestone_in(root);
        write::save(&self.plan, &path).with_context(|| format!("could not write {}", path.display()))?;
        // The copy the launcher's "Last played" row reads follows every milestone plan written; one that cannot
        // follow is taken away, so it never names an older plan
        if super::last_played::keep(&path, root).is_err() {
            let _ = std::fs::remove_file(super::last_played::path(root));
        }
        Ok(path)
    }

    /// The words that start the game from the milestone plan written at `path`
    pub fn start_words(&self, path: &Path) -> Vec<String> {
        let level = match self.difficulty {
            Difficulty::Easy => "easy",
            Difficulty::Medium => "medium",
            Difficulty::Hard => "hard",
        };
        vec!["--mission".into(), self.mission.clone(), "--difficulty".into(), level.into(), "--plan".into(), path.display().to_string()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A mission that names no default plan still has planning: its map, folder and file from the mission, nobody
    // on the roster, and four teams with no start and no step
    #[test]
    fn a_planner_is_made_from_the_mission_file_alone() {
        let dir = std::env::temp_dir().join(format!("rr-planner-blank-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("MP_Ring_lwf.lwf");
        std::fs::write(&file, "// MISSION DATA\n\"ring.map\"\t// Map Filename\n\"ring\"\t// Map Directory\n\"BO Ring\"\t// Mission Name\n\"NONE\"\t// Default Plan\n").unwrap();
        let p = Planner::of_mission_file("MP_Ring_lwf", Difficulty::Easy, &file).expect("a planner");
        assert_eq!((p.plan.map.as_str(), p.plan.dir.as_str(), p.plan.mission.as_str()), ("ring.map", "ring", "MP_Ring_lwf.lwf"));
        assert!(p.plan.members.is_empty());
        assert_eq!(p.plan.teams.iter().map(|t| t.number).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert!(p.plan.teams.iter().all(|t| t.starts.is_empty() && t.orders.is_empty() && !t.has_plan));
        // What is written of it reads back as the same plan
        assert_eq!(crate::plan::parse(&crate::plan::write::plan_text(&p.plan)).unwrap(), p.plan);
        let _ = std::fs::remove_dir_all(dir);
    }
    // With no plan of HQ's, a campaign's copy of exactly this mission is still the plan taken
    #[test]
    fn a_campaign_copy_is_taken_for_a_mission_with_no_default_plan() {
        let dir = std::env::temp_dir().join(format!("rr-planner-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("mileston.pln");
        std::fs::write(&copy, crate::plan::write::plan_text(&Plan { map: "a.map".into(), dir: "a".into(), mission: "CL09.MIS".into(), ..Default::default() })).unwrap();
        assert_eq!(Planner::pick_source(Some(&copy), None, Some("CL09.MIS")), Some(copy.clone()));
        assert_eq!(Planner::pick_source(Some(&copy), None, Some("CL08.MIS")), None);
        assert_eq!(Planner::pick_source(Some(&copy), None, Some("cl09.mis")), None, "exactly, case included");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod one_shot_line {
    use super::*;

    // A one-shot's plan names its own file, whichever mission's plan it started from
    #[test]
    fn a_one_shots_plan_names_the_one_shot_file() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("rm02.pln");
        let plan = Plan { map: "a.map".into(), dir: "A".into(), mission: "RM02.MIS".into(), members: Vec::new(), teams: (0..4).map(|number| Team { number, ..Team::default() }).collect() };
        write::save(&plan, &file).unwrap();
        let of = |m: &str| Planner::load(m, Difficulty::Medium, &file).unwrap().plan.mission;
        assert_eq!([of("rm02.tht"), of("rm02")], ["rm02.tht", "RM02.MIS"]);
    }
}
