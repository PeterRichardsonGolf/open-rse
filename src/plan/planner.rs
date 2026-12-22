//! The plan the planning pages share: one plan for a mission, loaded when the pages are entered
//! (the campaign's copy when there is one, else the plan the mission names as its default), changed
//! by the pages, and written as the milestone plan on the way to the action, which the game then
//! starts from.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use super::{write, Plan};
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

impl Planner {
    /// The plan for a mission on entering its planning pages: the campaign's copy when `campaign`
    /// names a file that exists, else the mission's default plan. None when the mission has
    /// neither (a mission with no plan to show).
    pub fn enter(mission: &str, difficulty: Difficulty, campaign: Option<&Path>) -> Option<Planner> {
        let file = mission::named(mission, difficulty)?;
        let source = Planner::pick_source(campaign, mission::default_plan(&file))?;
        Planner::load(mission, difficulty, &source)
            .inspect_err(|e| eprintln!("no plan for the planning pages: {e:#}"))
            .ok()
    }

    /// The file the pages load: the campaign's copy when it exists and its mission file line (the
    /// third line) is, exactly and case included, the one the mission's default plan has (the line
    /// our writer puts there is the loaded plan's own, so a retry of the mission finds its copy and
    /// the next mission does not); else the mission's default plan
    pub fn pick_source(campaign: Option<&Path>, default: Option<PathBuf>) -> Option<PathBuf> {
        let line = |p: &Path| super::read(p).ok().map(|plan| plan.mission);
        let copy = campaign.filter(|c| c.is_file()).filter(|c| {
            let wanted = default.as_deref().and_then(line);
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
        let plan = super::read(source)?;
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
