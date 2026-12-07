//! A mission's plan file (`data/plan/cl01_Mis.pln`): the team the player leads, the other teams,
//! and where each starts. The mission's definition file names its plan (see `mission::default_plan`).
//!
//! The file is text, in Latin-1, with either kind of line ending. It holds the map's file, its
//! folder and the mission's file, the number of members, and each member: a line of quoted and
//! bare fields (id, name, designation, face number, picture, actor file, `avatar` for the
//! player or `ai`, then their team and their place in it), and a block of lines up to the next
//! blank one with their kit, weapons, uniform folder, models and equipment. Then comes the
//! mission file again, the number of teams, and each team: its number, how many places it
//! starts at, those places (`x y z flag`), and its plan from `BeginPlan` to `EndPlan`, whose
//! steps are `ROE`, `MoveTo x y z flag`, `WaitFor n` and the like.

pub mod steps;

use std::path::Path;

pub use steps::{Grenade, RoeMode, RoeSpeed, Step};

use anyhow::{Context, Result, bail};

type V3 = [f32; 3];

/// How far apart the members of a team stand when they start at one place
pub const SPACING: f32 = 70.0;

/// One of the plan's characters
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    /// The actor file (`data/actor`)
    pub actor: String,
    /// The player's own character, rather than one the game plays
    pub avatar: bool,
    /// The team's number, or -1 for none
    pub team: i32,
    /// Their place in the team
    pub slot: i32,
    /// The kit's name, as the planning screen shows it
    pub kit: String,
    /// The weapon files (`pw_mp5.wpn`), primary first
    pub weapons: Vec<String>,
    /// How many spare magazines of each, in the same order
    pub magazines: Vec<u32>,
    /// The folder of the models they wear (`data/character/team_hrt`) and the models in it
    pub uniform: String,
    pub models: Vec<String>,
    /// Their equipment files with how many of each
    pub equipment: Vec<(String, u32)>,
}

/// A team: where it can start and what its plan says, step by step as written
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Team {
    pub number: u32,
    /// Where it starts, each with the flag after it
    pub starts: Vec<(V3, i32)>,
    pub steps: Vec<String>,
    /// The same steps, typed and in order (see `steps`)
    pub orders: Vec<Step>,
}

impl Team {
    /// How many of the team's steps are not understood
    pub fn unknown_steps(&self) -> usize {
        self.orders.iter().filter(|s| matches!(s, Step::Other(_))).count()
    }

    /// The first place the plan sends the team to that is away from where it starts: the way it
    /// begins to go
    pub fn first_move(&self) -> Option<V3> {
        let at = self.starts.first()?.0;
        self.steps.iter().filter_map(|s| {
            let mut words = s.split_whitespace();
            (words.next()? == "MoveTo").then_some(())?;
            let v: Vec<f32> = words.take(3).filter_map(|n| n.parse().ok()).collect();
            (v.len() == 3).then(|| [v[0], v[1], v[2]])
        }).find(|p| ((p[0] - at[0]).powi(2) + (p[2] - at[2]).powi(2)).sqrt() > 50.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The map file, its folder, and the mission file
    pub map: String,
    pub dir: String,
    pub mission: String,
    pub members: Vec<Member>,
    pub teams: Vec<Team>,
}

impl Plan {
    /// How many steps of all the teams are not understood
    pub fn unknown_steps(&self) -> usize {
        self.teams.iter().map(Team::unknown_steps).sum()
    }
}

/// What an operative looks like: who plays them, and the uniform they wear
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// The actor file (`Chavez.act`), whose face and build they have
    pub actor: String,
    /// The folder of `data/character` the uniform is in (`team_hrt`), and its models, the most
    /// detailed first (`grey_M_a`, `grey_M_b`, `grey_M_c`)
    pub uniform: String,
    pub models: Vec<String>,
}

impl Member {
    pub fn look(&self) -> Look {
        Look { actor: self.actor.clone(), uniform: self.uniform.clone(), models: self.models.clone() }
    }
}

/// One operative of a team as the game plays it: who they are and what they carry
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operative {
    pub name: String,
    pub look: Look,
    /// Weapons (`pw_mp5.wpn`, primary first) with their spare magazines
    pub kit: Vec<(String, u32)>,
    /// Equipment files with how many of each
    pub gear: Vec<(String, u32)>,
    /// The player's own character
    pub avatar: bool,
}

/// A team as the game plays it: its own members in the order of their places, where it starts,
/// and its plan
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeamPlan {
    pub number: u32,
    /// The team's insertion point, and the way it faces (a view's yaw in degrees: along its first move)
    pub at: V3,
    pub yaw: f32,
    pub members: Vec<Operative>,
    pub orders: Vec<Step>,
}

impl TeamPlan {
    /// Where each member stands, side by side across the way the team faces, in the order of their places
    pub fn spots(&self) -> Vec<V3> {
        let n = self.members.len();
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        (0..n).map(|k| {
            let across = (k as f32 - (n.max(1) - 1) as f32 / 2.0) * SPACING;
            [self.at[0] + cos * across, self.at[1], self.at[2] + sin * across]
        }).collect()
    }
}

/// Where the player starts a mission, and who starts with them
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    /// Every team of the plan that has members and a place to start, lowest number first, the
    /// player's own among them (`team` says which). With several, each plays its own plan.
    pub teams: Vec<TeamPlan>,
    /// The team's insertion point, in map space
    pub at: V3,
    /// The way the team faces, as a view's yaw in degrees: along its first move
    pub yaw: f32,
    pub team: u32,
    /// The names of the team's other characters, in the order of their places
    pub mates: Vec<String>,
    /// The player's own character's name, or empty when the plan has none
    pub me: String,
    /// The names of the characters of the other teams, lowest team first and each in the order of
    /// its places: who fills the player's team when it has too few
    pub others: Vec<String>,
    /// Where the player is among the team, counting from 0, in the order of their places
    pub place: usize,
    /// Each member's weapons (`pw_mp5.wpn`, primary first) with their spare magazines, in the
    /// order of their places, the player's included
    pub kits: Vec<Vec<(String, u32)>>,
    /// Each member's equipment files with how many of each, in the same order (see `equipment`
    /// for which are grenades)
    pub gear: Vec<Vec<(String, u32)>>,
    /// The weapons and the equipment of each of `others`, in the same order: what one of them
    /// carries when he fills the player's team
    pub other_kits: Vec<Vec<(String, u32)>>,
    pub other_gear: Vec<Vec<(String, u32)>>,
    /// What each member looks like, in the order of their places, the player's included, and
    /// each of `others`
    pub looks: Vec<Look>,
    pub other_looks: Vec<Look>,
}

/// How many operatives a full team has, the player and three more
pub const TEAM_SIZE: usize = 4;

impl Start {
    /// The names of the player's teammates when the team is `size` strong: the team's own
    /// characters in the order of their places, then those of the other teams
    pub fn crew(&self, size: usize) -> Vec<String> {
        self.mates.iter().chain(&self.others).take(size.saturating_sub(1)).cloned().collect()
    }

    /// Where each member of the team stands, side by side across the way it faces, in the order
    /// of their places (the player's is `place`): the points are level with the insertion point
    pub fn spots(&self) -> Vec<V3> {
        let n = self.mates.len() + 1;
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        (0..n).map(|k| {
            let across = (k as f32 - (n - 1) as f32 / 2.0) * SPACING;
            [self.at[0] + cos * across, self.at[1], self.at[2] + sin * across]
        }).collect()
    }
}

impl Plan {
    /// Each team that has members and a place to start, lowest number first
    pub fn team_plans(&self) -> Vec<TeamPlan> {
        let mut out: Vec<TeamPlan> = self.teams.iter().filter_map(|t| {
            let at = t.starts.first()?.0;
            let mut crew: Vec<&Member> = self.members.iter().filter(|m| m.team == t.number as i32).collect();
            if crew.is_empty() {
                return None;
            }
            crew.sort_by_key(|m| (m.slot, !m.avatar));
            let yaw = t.first_move().map_or(0.0, |p| (at[0] - p[0]).atan2(p[2] - at[2]).to_degrees().rem_euclid(360.0));
            let members = crew.iter().map(|m| Operative {
                name: m.name.clone(),
                look: m.look(),
                kit: m.weapons.iter().cloned().zip(m.magazines.iter().copied()).collect(),
                gear: m.equipment.clone(),
                avatar: m.avatar,
            }).collect();
            Some(TeamPlan { number: t.number, at, yaw, members, orders: t.orders.clone() })
        }).collect();
        out.sort_by_key(|t| t.number);
        out
    }

    /// The player's character, if the plan has one
    pub fn avatar(&self) -> Option<&Member> {
        self.members.iter().find(|m| m.avatar)
    }

    /// Where the player's team starts: its insertion point, and which way it faces. None when
    /// the plan has no player, or its team has no place to start (a plan of hostages and
    /// terrorists the mission plays itself).
    pub fn start(&self) -> Option<Start> {
        // Some plans have no player, only characters the game plays (86 of Black Ops' 500): the
        // player then leads the first team that has a place to start
        let team = match self.avatar() {
            Some(me) => u32::try_from(me.team).ok()?,
            None => self.teams.iter().filter(|t| !t.starts.is_empty() && self.members.iter().any(|m| m.team == t.number as i32)).map(|t| t.number).min()?,
        };
        let t = self.teams.iter().find(|t| t.number == team)?;
        let at = t.starts.first()?.0;
        let yaw = t.first_move().map_or(0.0, |p| (at[0] - p[0]).atan2(p[2] - at[2]).to_degrees().rem_euclid(360.0));
        let mut crew: Vec<&Member> = self.members.iter().filter(|m| m.team == team as i32).collect();
        crew.sort_by_key(|m| (m.slot, !m.avatar));
        let place = crew.iter().position(|m| m.avatar).unwrap_or(0);
        let mates = crew.iter().enumerate().filter(|(k, _)| *k != place).map(|(_, m)| m.name.clone()).collect();
        let kits = crew.iter().map(|m| m.weapons.iter().cloned().zip(m.magazines.iter().copied()).collect()).collect();
        let gear = crew.iter().map(|m| m.equipment.clone()).collect();
        let me = crew.get(place).filter(|m| m.avatar).map(|m| m.name.clone()).unwrap_or_default();
        let mut rest: Vec<&Member> = self.members.iter().filter(|m| m.team != team as i32 && m.team >= 0).collect();
        rest.sort_by_key(|m| (m.team, m.slot));
        let others = rest.iter().map(|m| m.name.clone()).collect();
        let other_kits = rest.iter().map(|m| m.weapons.iter().cloned().zip(m.magazines.iter().copied()).collect()).collect();
        let other_gear = rest.iter().map(|m| m.equipment.clone()).collect();
        let looks = crew.iter().map(|m| m.look()).collect();
        let other_looks = rest.iter().map(|m| m.look()).collect();
        let teams = self.team_plans();
        Some(Start { teams, at, yaw, team, mates, me, others, place, kits, gear, other_kits, other_gear, looks, other_looks })
    }
}

/// The fields of a line: bare words, and quoted ones that may hold spaces
fn fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find('"').unwrap_or(quoted.len());
            out.push(quoted[..end].to_string());
            rest = quoted.get(end + 1..).unwrap_or("").trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            out.push(rest[..end].to_string());
            rest = rest[end..].trim_start();
        }
    }
    out
}

/// A line without its `//` comment, which does not start inside quotes
fn uncommented(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '/' if !quoted && line[i..].starts_with("//") => return &line[..i],
            _ => {}
        }
    }
    line
}

/// A member from its line and the block of lines that follows it
fn member(header: &str, body: &[&str]) -> Result<Member> {
    let f = fields(header);
    if f.len() < 9 {
        bail!("a member's line has {} fields, not 9 or more: {header}", f.len());
    }
    let number = |s: &str| s.parse::<i32>().with_context(|| format!("{s:?} is not a number, in {header}"));
    let mut m = Member {
        id: f[0].clone(),
        name: f[1].clone(),
        actor: f[5].clone(),
        avatar: f[6].eq_ignore_ascii_case("avatar"),
        team: number(&f[7])?,
        slot: number(&f[8])?,
        ..Member::default()
    };
    // The block: their type, their kit, two more lines, the weapons, then the uniform's folder and
    // how many models it has, the models, and how many pieces of equipment, and those
    let lines: Vec<Vec<String>> = body.iter().map(|l| fields(l)).collect();
    m.kit = lines.get(1).and_then(|l| l.first().cloned()).unwrap_or_default();
    let mut at = 2;
    while let Some(line) = lines.get(at) {
        if line.first().is_some_and(|w| w == "Primary+" || w == "Secondary+") {
            m.weapons.extend(line.get(1).cloned());
            m.magazines.push(line.get(2).and_then(|n| n.parse().ok()).unwrap_or(0));
        } else if !m.weapons.is_empty() {
            break;
        }
        at += 1;
    }
    m.uniform = lines.get(at).and_then(|l| l.first().cloned()).unwrap_or_default();
    let models: usize = lines.get(at + 1).and_then(|l| l.first()?.parse().ok()).unwrap_or(0);
    m.models = lines.iter().skip(at + 2).take(models).filter_map(|l| l.first().cloned()).collect();
    let gear = at + 2 + models;
    m.equipment = lines.iter().skip(gear + 1).filter_map(|l| Some((l.first()?.clone(), l.get(1)?.parse().ok()?))).collect();
    Ok(m)
}

pub fn read(path: &Path) -> Result<Plan> {
    let bytes = std::fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    // Latin-1
    let text: String = bytes.iter().map(|&b| b as char).collect();
    parse(&text).with_context(|| format!("{}", path.display()))
}

pub fn parse(text: &str) -> Result<Plan> {
    // Each line without its comment and its ends, blank ones kept: they end a member's block
    let mut r = Lines { lines: text.lines().map(|l| uncommented(l).trim()).collect(), at: 0 };
    let first = |l: &str| fields(l).into_iter().next().unwrap_or_default();
    let mut plan = Plan::default();
    plan.map = first(r.next("the map file")?);
    plan.dir = first(r.next("the map's folder")?);
    plan.mission = first(r.next("the mission file")?);
    let count: usize = r.next("the number of members")?.parse().context("the number of members")?;
    for _ in 0..count {
        let header = r.next("a member")?;
        plan.members.push(member(header, r.block())?);
    }
    // The mission file again, then the teams. A few plans (Black Ops' terrorist hunts) have no
    // blank line after the last member, so the file is already read as the end of its block.
    let again = r.lines.get(r.at.wrapping_sub(1)).is_some_and(|l| !plan.mission.is_empty() && first(l).eq_ignore_ascii_case(&plan.mission));
    if !again {
        r.next("the mission file after the members")?;
    }
    let teams: usize = r.next("the number of teams")?.parse().context("the number of teams")?;
    for _ in 0..teams {
        let number: u32 = r.next("a team's number")?.parse().context("a team's number")?;
        let places: usize = r.next("how many places a team starts at")?.parse().with_context(|| format!("team {number}'s count of places"))?;
        let mut team = Team { number, ..Team::default() };
        for _ in 0..places {
            let v: Vec<&str> = r.next("a starting place")?.split_whitespace().collect();
            let [x, y, z, flag] = v[..] else { bail!("team {number}'s starting place is not x y z and a flag") };
            let n = |s: &str| s.parse::<f32>().with_context(|| format!("team {number}'s starting place"));
            team.starts.push(([n(x)?, n(y)?, n(z)?], flag.parse().unwrap_or(0)));
        }
        r.skip_blank();
        if r.lines.get(r.at) == Some(&"BeginPlan") {
            r.at += 1;
            loop {
                let line = r.next("EndPlan")?;
                if line == "EndPlan" {
                    break;
                }
                team.orders.push(steps::parse_step(line));
                team.steps.push(line.to_string());
            }
        }
        plan.teams.push(team);
    }
    Ok(plan)
}

/// The lines of a plan, and how far along them the reader is
struct Lines<'a> {
    lines: Vec<&'a str>,
    at: usize,
}

impl<'a> Lines<'a> {
    /// The next line that is not blank
    fn next(&mut self, what: &str) -> Result<&'a str> {
        self.skip_blank();
        self.at += 1;
        self.lines.get(self.at - 1).copied().with_context(|| format!("the file ends before {what}"))
    }

    fn skip_blank(&mut self) {
        while self.lines.get(self.at).is_some_and(|l| l.is_empty()) {
            self.at += 1;
        }
    }

    /// The lines up to the next blank one
    fn block(&mut self) -> &[&'a str] {
        let from = self.at;
        while self.lines.get(self.at).is_some_and(|l| !l.is_empty()) {
            self.at += 1;
        }
        &self.lines[from..self.at]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMBER: &str = "\"TEAM MEMBER\"\n\"Grey Medium-MP5A4\"\n\"NONE\"\n\"NONE\"\n\
        \"Primary+\"\t\t\"pw_mp5.wpn\"\t\t6\t\t\"9mmP(FMJ)\"\n\"Secondary+\"\t\t\"sw_45.wpn\"\t\t3\t\t\"0.45(FMJ)\"\n\
        \"team_hrt\"\n3\n\"grey_M_a\"\n\"grey_M_b\"\n\"grey_M_c\"\n2\n\"medium_grey.eq\"\t\t1\n\"ex_flash.eq\"\t\t3\n";

    fn text(eol: &str) -> String {
        let mut s = String::from("cl01.map\ncl01 // the folder\nCL01.MIS\n3\n");
        for (id, name, role, team, slot) in [("TeamMember0", "Arnavisca, Santiago", "ai", 1, 0), ("TeamMember1", "Chavez, Domingo", "avatar", 0, 1), ("TeamMember2", "Haider, K\u{e4}rl", "ai", 0, 0)] {
            s += &format!("\"{id}\" \"{name}\" \"[ No Designation ]\" 4 chavezm.bmp Chavez.act {role} {team} {slot} 0 0 0 \n{MEMBER}\n");
        }
        s += "\"CL01.MIS\"\n\n2\n\n0\n1\n100 50 200 0\nBeginPlan\nROE Engage\nMoveTo 100 50 200 0\nMoveTo 100 50 900 1\nWaitFor 0\nEndPlan\n\n1\n2\n1 2 3 0\n4 5 6 1\n";
        s.replace('\n', eol)
    }

    #[test]
    fn reads_members_and_teams_with_either_line_ending() {
        for eol in ["\n", "\r\n"] {
            let plan = parse(&text(eol)).unwrap();
            assert_eq!((plan.map.as_str(), plan.dir.as_str(), plan.mission.as_str()), ("cl01.map", "cl01", "CL01.MIS"));
            assert_eq!(plan.members.len(), 3);
            let me = plan.avatar().unwrap();
            assert_eq!((me.name.as_str(), me.team, me.slot, me.actor.as_str()), ("Chavez, Domingo", 0, 1, "Chavez.act"));
            assert_eq!(plan.members[2].name, "Haider, K\u{e4}rl", "Latin-1 and the comma in a name");
            assert_eq!(me.kit, "Grey Medium-MP5A4");
            assert_eq!(me.weapons, ["pw_mp5.wpn", "sw_45.wpn"]);
            assert_eq!(me.magazines, [6, 3]);
            assert_eq!((me.uniform.as_str(), me.models.len()), ("team_hrt", 3));
            assert_eq!(me.equipment, [("medium_grey.eq".to_string(), 1), ("ex_flash.eq".to_string(), 3)]);
            assert_eq!(plan.teams.len(), 2);
            assert_eq!(plan.teams[0].starts, [([100.0, 50.0, 200.0], 0)]);
            assert_eq!(plan.teams[0].steps, ["ROE Engage", "MoveTo 100 50 200 0", "MoveTo 100 50 900 1", "WaitFor 0"]);
            assert_eq!(plan.teams[0].orders, [
                Step::Mode(RoeMode::Engage),
                Step::MoveTo { at: [100.0, 50.0, 200.0], flag: 0 },
                Step::MoveTo { at: [100.0, 50.0, 900.0], flag: 1 },
                Step::WaitFor { code: 0 },
            ]);
            assert_eq!(plan.unknown_steps(), 0);
            assert_eq!(plan.teams[1].starts.len(), 2);
            assert!(plan.teams[1].steps.is_empty());
        }
    }

    #[test]
    fn the_player_starts_where_their_team_does_facing_its_first_move() {
        let plan = parse(&text("\n")).unwrap();
        let start = plan.start().unwrap();
        assert_eq!((start.at, start.team), ([100.0, 50.0, 200.0], 0));
        // The first move away from the place is along +z, which a view faces at yaw 0
        assert!(start.yaw.abs() < 1e-3 || (start.yaw - 360.0).abs() < 1e-3, "{}", start.yaw);
        // Haider is in the team, in slot 0, and the player in slot 1
        assert_eq!((start.mates.as_slice(), start.place), (["Haider, K\u{e4}rl".to_string()].as_slice(), 1));
        // Each in the team has their kit, with its spare magazines
        let kit = vec![("pw_mp5.wpn".to_string(), 6), ("sw_45.wpn".to_string(), 3)];
        assert_eq!(start.kits, [kit.clone(), kit]);
        // ...and their equipment, the grenades among it
        let gear = vec![("medium_grey.eq".to_string(), 1), ("ex_flash.eq".to_string(), 3)];
        assert_eq!(start.gear, [gear.clone(), gear]);
        let spots = start.spots();
        assert_eq!(spots.len(), 2);
        assert!((spots[1][0] - spots[0][0] - SPACING).abs() < 1e-2 && spots[0][2] == 200.0);
    }

    #[test]
    fn the_team_is_filled_from_its_own_characters_and_then_the_lowest_teams_others() {
        let member = |name: &str, team: i32, slot: i32, avatar: bool| Member { name: name.to_string(), team, slot, avatar, ..Member::default() };
        let plan = Plan {
            members: vec![member("D", 2, 0, false), member("B", 1, 1, false), member("A", 1, 0, false), member("P", 0, 1, true),
                member("M", 0, 0, false), member("Free", -1, -1, false)],
            teams: vec![0, 1, 2].into_iter().map(|number| Team { number, starts: vec![([0.0; 3], 0)], ..Team::default() }).collect(),
            ..Plan::default()
        };
        let start = plan.start().unwrap();
        assert_eq!((start.me.as_str(), start.mates.as_slice()), ("P", ["M".to_string()].as_slice()));
        // Slot order within a team, the lowest team first, and no one who is on no team
        assert_eq!(start.others, ["A", "B", "D"]);
        assert_eq!(start.other_kits.len(), start.others.len(), "each of the others carries his own kit");
        assert_eq!(start.other_gear.len(), start.others.len());
        assert_eq!(start.crew(TEAM_SIZE), ["M", "A", "B"]);
        assert_eq!(start.crew(2), ["M"]);
        assert_eq!(start.crew(1), Vec::<String>::new());
    }

    #[test]
    fn every_team_with_members_and_a_place_has_its_own_plan_for_play() {
        let plan = parse(&text("\n")).unwrap();
        let teams = plan.team_plans();
        // Team 1 has Arnavisca but no steps, team 0 holds the player and Haider
        assert_eq!(teams.iter().map(|t| t.number).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(teams[0].members.iter().map(|m| (m.name.as_str(), m.avatar)).collect::<Vec<_>>(), [("Haider, K\u{e4}rl", false), ("Chavez, Domingo", true)]);
        assert_eq!(teams[0].orders.len(), 4);
        assert_eq!(teams[1].members.len(), 1);
        assert_eq!(plan.start().unwrap().teams, teams);
        assert_eq!(teams[0].spots().len(), 2);
    }

    #[test]
    fn a_plan_with_no_player_has_the_player_lead_its_first_team() {
        let mut plan = parse(&text("\n")).unwrap();
        for m in &mut plan.members {
            m.avatar = false;
        }
        let start = plan.start().unwrap();
        // Team 0 holds Haider (slot 0) and Chavez (slot 1): the first of them is the player
        assert_eq!((start.team, start.place, start.mates.as_slice()), (0, 0, ["Chavez, Domingo".to_string()].as_slice()));
    }

    #[test]
    fn a_plan_with_no_team_for_the_player_has_no_start() {
        // A mission of hostages and terrorists the game plays has members with no team and no places
        let plan = parse("tm01.map\nTM01\nTM01_HRC.HRC\n1\n\"TeamMember0\" \"Choi\" \"[ No Designation ]\" 31 c.bmp c.ACT ai -1 -1 0 0 0\n\"TEAM MEMBER\"\n\"Black\"\n\n\"TM01_HRC.HRC\"\n\n0\n").unwrap();
        assert_eq!((plan.members[0].team, plan.teams.len()), (-1, 0));
        assert_eq!(plan.start(), None);
    }

    #[test]
    fn the_mission_file_may_follow_the_last_member_with_no_blank_line() {
        let plan = parse("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"X\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"a.THT\"\n\n1\n\n0\n1\n1 2 3 0\nBeginPlan\nMoveTo 1 2 3 0\nEndPlan\n").unwrap();
        assert_eq!((plan.teams.len(), plan.teams[0].orders.len()), (1, 1));
    }

    #[test]
    fn a_comment_ends_a_line_but_not_inside_quotes() {
        assert_eq!(uncommented("MoveTo 1 2 3 0 // there"), "MoveTo 1 2 3 0 ");
        assert_eq!(uncommented("\"http://x\" y"), "\"http://x\" y");
        assert_eq!(fields("\"a b\" c \"\" d"), ["a b", "c", "", "d"]);
    }

    #[test]
    fn reads_every_plan_in_the_game() {
        let Ok(dir) = std::fs::read_dir("data/plan") else { return };
        let mut read = 0;
        let mut with_start = 0;
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))) {
            let plan = super::read(&path).unwrap_or_else(|e| panic!("{e:#}"));
            assert!(plan.members.iter().all(|m| !m.name.is_empty() && !m.kit.is_empty()), "{}", path.display());
            assert!(plan.teams.iter().all(|t| !t.starts.is_empty()), "{} has a team with no place", path.display());
            with_start += plan.start().is_some() as usize;
            read += 1;
        }
        println!("{read} plans, {with_start} with a start for the player");
        assert!(read > 0 && with_start * 10 > read * 8, "{with_start} of {read}");
    }

    #[test]
    fn every_step_in_the_game_is_understood_and_counted() {
        let Ok(dir) = std::fs::read_dir("data/plan") else {
            println!("SKIPPED: no data/plan");
            return;
        };
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut plans = 0;
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))) {
            let plan = super::read(&path).unwrap_or_else(|e| panic!("{e:#}"));
            assert_eq!(plan.unknown_steps(), 0, "{} has steps not understood: {:?}", path.display(),
                plan.teams.iter().flat_map(|t| &t.orders).filter(|s| matches!(s, Step::Other(_))).take(3).collect::<Vec<_>>());
            for t in &plan.teams {
                assert_eq!(t.steps.len(), t.orders.len());
                for s in &t.orders {
                    *counts.entry(match s {
                        Step::MoveTo { .. } => "MoveTo",
                        Step::Mode(_) | Step::Speed(_) => "ROE",
                        Step::WaitFor { .. } => "WaitFor",
                        Step::Cover { .. } => "Cover",
                        Step::Defend { .. } => "Defend",
                        Step::Snipe { .. } => "Snipe",
                        Step::ManipulateObject { .. } => "ManipulateObject",
                        Step::GrenadeRoom { .. } => "GrenadeRoom",
                        Step::BreachDoor { .. } => "BreachDoor",
                        Step::ClearRoom { .. } => "ClearRoom",
                        Step::Other(_) => "Other",
                    }).or_default() += 1;
                }
            }
            plans += 1;
        }
        println!("{plans} plans: {counts:?}");
        // The totals over data/plan of Black Ops 2.0 (500 plans); only checked when all are there
        let want = [("MoveTo", 53903), ("ROE", 4145), ("WaitFor", 919), ("Cover", 743), ("Defend", 262), ("Snipe", 148),
            ("ManipulateObject", 135), ("GrenadeRoom", 43), ("BreachDoor", 8)];
        if plans == 500 {
            for (word, n) in want {
                assert_eq!(counts.get(word), Some(&n), "{word}");
            }
            assert_eq!(counts.get("Other"), None);
        }
    }
}
