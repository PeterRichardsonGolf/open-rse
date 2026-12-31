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
pub mod planner;
pub mod write;
pub mod edit;
pub mod history;
pub mod orders;
pub mod orders_file;
pub mod last_played;
pub mod maps;
pub mod holds;
pub mod watch;

use std::path::Path;

pub use steps::{Grenade, RoeMode, RoeSpeed, Step};

use anyhow::{Context, Result, bail};

type V3 = [f32; 3];

/// How far apart the members of a team stand when they start at one place side by side, as they
/// did before the start in file (`StartRule::Before`)
pub const SPACING: f32 = 70.0;

/// Where the members of a team stand when it starts, as the original lays them out: each place
/// (across, along) from the start point, a member to a place in order, the first on the point and
/// the next ones 80 apart behind it (behind is -along), then files to either side. The game fills
/// this table in its own code when it starts, so it is one of its rules and in no data file.
/// Changing it later changes where a replayed hunt's terrorists start (its safe distance keeps them
/// from the teams' spots, which version 27 recordings lay out again): it needs a new recording
/// version or bit.
pub const FILE_OFFSETS: [[f32; 2]; 18] = [
    [0.0, 0.0], [0.0, -80.0], [0.0, -160.0], [0.0, -240.0],
    [-80.0, -80.0], [80.0, -80.0], [-80.0, -160.0], [80.0, -160.0], [-80.0, -240.0], [80.0, -240.0],
    [-80.0, 0.0], [80.0, 0.0],
    [-160.0, -80.0], [160.0, -80.0], [-160.0, -160.0], [160.0, -160.0], [-160.0, -240.0], [160.0, -240.0],
];

/// Who stands on a team's start point: true for the leader, with the team behind him in its order.
/// The original puts the first of the team's members as the plan lists them there, whoever leads,
/// so in 33 of the plans' teams the player starts behind his own teammate: a defect of the
/// original, fixed (false keeps the original's order, to compare the two). Changing it later
/// changes where a replayed hunt's terrorists start (its safe distance keeps them from the teams'
/// spots, which version 27 recordings lay out again): it needs a new recording version or bit.
pub const LEADER_FIRST: bool = true;

/// How a game starts the plan's teams
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRule {
    /// As the original: one of a team's start places picked from the game's `seed`, the members in
    /// file behind the point, their order and who leads as the original sets them. `heading`: the
    /// start's heading turns the file and the way the team faces (the original loses it, so a
    /// team always files along -z and faces +z; false keeps that, to compare the two).
    /// `leader_first`: see `LEADER_FIRST`.
    Original { seed: u64, heading: bool, leader_first: bool },
    /// As before recording version 27: the first start place, the members side by side across
    /// the way of the team's first move, in the order of their places
    Before,
}

impl StartRule {
    /// The rule a live game starts its teams by (`recording::Rules::plan_execution` on)
    pub fn live(seed: u64) -> StartRule {
        StartRule::Original { seed, heading: true, leader_first: LEADER_FIRST }
    }
}

/// The yaw of a view that faces a start's heading `k` (256ths of a turn, 0 along +z, 64 along
/// +x), in degrees
pub fn heading_yaw(k: i32) -> f32 {
    // A view's yaw turns the other way: yaw 270 faces +x
    ((256 - k.rem_euclid(256)) % 256) as f32 * 360.0 / 256.0
}

/// Which of a team's `places` start places it starts at, picked from the game's `seed` on a stream
/// of its own, so that the other draws of the game are not moved, and the same for a replay
pub fn start_pick(seed: u64, team: u32, places: usize) -> usize {
    if places <= 1 {
        return 0;
    }
    // The seed mixed with a fixed odd number and the team, then stirred, so that each team draws
    // apart from the others and from the game's own draws
    let mut z = (seed ^ 0xd1b5_4a32_d192_ed03).wrapping_add((team as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z % places as u64) as usize
}

/// A team's order, as the original sets it: its `members` are taken as the plan lists them, and
/// each is put at its place in the team when that place is within those taken so far, else after
/// them. Indices into `members`: the first leads, the second is the one the team's plan hands its
/// grenades and breaches to.
pub fn team_order(members: &[&Member]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(members.len());
    for (i, m) in members.iter().enumerate() {
        match usize::try_from(m.slot) {
            Ok(slot) if slot < order.len() => order.insert(slot, i),
            _ => order.push(i),
        }
    }
    order
}

/// Who stands where in a team's file: for each place of the file (`FILE_OFFSETS`), the member
/// there, as an index into the team's order `team` (which holds, for each member, his index in
/// the plan's list). Who stands on the point is the one choice of the start rule left open: see
/// `LEADER_FIRST`.
pub fn file_order(team: &[usize], leader_first: bool) -> Vec<usize> {
    let mut file: Vec<usize> = (0..team.len()).collect();
    if !leader_first {
        // As the plan lists them
        file.sort_by_key(|&k| team[k]);
    }
    file
}

/// Each member's spot in a file at `at` turned by the heading `k`, the members standing as `file`
/// gives them (see `file_order`), in the order of the members. A spot whose room (`room_of`) is
/// not the start's is passed over, as the original does: its place is used up and the member takes
/// the next. Past the table's last place, the start point itself. A start with no room has every
/// spot counted as in it.
pub(crate) fn file_spots(at: V3, k: i32, file: &[usize], room_of: impl Fn(V3) -> Option<u32>) -> Vec<V3> {
    let mut spots = vec![at; file.len()];
    for (&member, place) in file.iter().zip(file_places(at, k, file.len(), room_of)) {
        if let Some(spot) = spots.get_mut(member) {
            *spot = place.map_or(at, |c| file_point(at, k, c));
        }
    }
    spots
}

/// The place of the table (`FILE_OFFSETS`) each of `n` places of a file at `at` turned by `k`
/// takes, in file order, passing over those whose room is not the start's (see `file_spots`):
/// none for the start point itself once the table is used up
pub(crate) fn file_places(at: V3, k: i32, n: usize, room_of: impl Fn(V3) -> Option<u32>) -> Vec<Option<usize>> {
    let (height, room) = start_room(at, &room_of);
    let mut next = 0;
    (0..n).map(|_| {
        while next < FILE_OFFSETS.len() {
            let c = next;
            next += 1;
            let p = file_point(at, k, c);
            if room.is_none() || room_of([p[0], height, p[2]]) == room {
                return Some(c);
            }
        }
        None
    }).collect()
}

/// The room of a team's start point (`room_of`), and the height its file's spots are looked at
/// for theirs: the point's own, where a floor with a room is under it, as the original has it.
/// Where none is (ours: a few plans' points lie a little under their floor in our levels), the
/// point and its spots are looked at from as high as a start is put on its floor from
/// (`sim::START_REACH`); with no room there either, every spot counts as in the start's room.
pub(crate) fn start_room(at: V3, room_of: impl Fn(V3) -> Option<u32>) -> (f32, Option<u32>) {
    match room_of(at) {
        Some(room) => (at[1], Some(room)),
        None => {
            let up = at[1] + crate::sim::START_REACH;
            (up, room_of([at[0], up, at[2]]))
        }
    }
}

/// Offset `c` of the table from `at`, turned by the heading `k`: a turn about +y of k 256ths of a
/// turn, so that the file lies behind a facing of (sin, cos) of it
pub fn file_point(at: V3, k: i32, c: usize) -> V3 {
    let [x, z] = FILE_OFFSETS[c];
    let (sin, cos) = (k as f32 * std::f32::consts::TAU / 256.0).sin_cos();
    [at[0] + x * cos + z * sin, at[1], at[2] - x * sin + z * cos]
}

/// Side by side across the way `yaw` faces, as before the start in file: `n` spots
fn side_by_side(at: V3, yaw: f32, n: usize) -> Vec<V3> {
    let (sin, cos) = yaw.to_radians().sin_cos();
    (0..n).map(|k| {
        let across = (k as f32 - (n.max(1) - 1) as f32 / 2.0) * SPACING;
        [at[0] + cos * across, at[1], at[2] + sin * across]
    }).collect()
}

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
    /// The ammunition of each weapon (`9mmP(FMJ)`), in the same order
    pub ammo: Vec<String>,
    // What the file says that the game does not read, kept so a plan can be written back whole
    /// The designation, the number after it, the face's picture, and the fields after the slot
    pub designation: String,
    pub rating: String,
    pub face: String,
    pub tail: Vec<String>,
    /// The block's first line (`TEAM MEMBER`), and the two lines between the kit's name and the weapons
    pub kind: String,
    pub head_lines: Vec<String>,
    /// What each weapon line starts with (`Primary+`)
    pub labels: Vec<String>,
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
    /// Whether the file gives the team a plan block (`BeginPlan` to `EndPlan`), even an empty one
    pub has_plan: bool,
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
    /// The kit's name, as the planning screen shows it: the member page's kit line
    pub kit: String,
}

impl Member {
    pub fn look(&self) -> Look {
        Look { actor: self.actor.clone(), uniform: self.uniform.clone(), models: self.models.clone(), kit: self.kit.clone() }
    }
}

/// One operative of a team as the game plays it: who they are and what they carry
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Operative {
    pub name: String,
    pub look: Look,
    /// Weapons (`pw_mp5.wpn`, primary first) with their spare magazines
    pub kit: Vec<(String, u32)>,
    /// The round the plan names for each gun of `kit`, in the same order
    pub rounds: Vec<String>,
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
    /// The team's insertion point, and the way it faces (a view's yaw in degrees: its heading's,
    /// or before the start in file along its first move)
    pub at: V3,
    pub yaw: f32,
    /// The members in the team's order: the leader first (`team_order`), or before the start in
    /// file in the order of their places
    pub members: Vec<Operative>,
    pub orders: Vec<Step>,
    /// The start's heading in 256ths of a turn, as it turns the file (0 when the rule keeps the
    /// original's loss of it)
    pub heading: i32,
    /// Who stands at each place of the file, as an index into `members` (`file_order`); empty
    /// when the team starts side by side (`StartRule::Before`)
    pub file: Vec<usize>,
}

impl TeamPlan {
    /// Where each member stands, in the order of `members`: in file behind the start point turned
    /// by the heading, a spot whose room (`room_of`) is not the start's passed over; or before the
    /// start in file, side by side across the way the team faces
    pub fn spots(&self, room_of: impl Fn(V3) -> Option<u32>) -> Vec<V3> {
        if self.file.is_empty() {
            side_by_side(self.at, self.yaw, self.members.len())
        } else {
            file_spots(self.at, self.heading, &self.file, room_of)
        }
    }
}

/// Where the player starts a mission, and who starts with them
#[derive(Clone, Debug, Default, PartialEq)]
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
    /// The round the plan names for each gun of `kits`, in the same order
    pub rounds: Vec<Vec<String>>,
    /// Each member's equipment files with how many of each, in the same order (see `equipment`
    /// for which are grenades)
    pub gear: Vec<Vec<(String, u32)>>,
    /// The weapons and the equipment of each of `others`, in the same order: what one of them
    /// carries when he fills the player's team
    pub other_kits: Vec<Vec<(String, u32)>>,
    /// As `rounds`, for `other_kits`
    pub other_rounds: Vec<Vec<String>>,
    pub other_gear: Vec<Vec<(String, u32)>>,
    /// What each member looks like, in the order of their places, the player's included, and
    /// each of `others`
    pub looks: Vec<Look>,
    pub other_looks: Vec<Look>,
    /// The start's heading and who stands at each place of the team's file, as an index into the
    /// team's order (the player's is `place`): as `TeamPlan`'s
    pub heading: i32,
    pub file: Vec<usize>,
    /// What the mission's log says of the plan's orders file (`holds`)
    pub notes: Vec<String>,
}

/// How many operatives a full team has, the player and three more
pub const TEAM_SIZE: usize = 4;

/// The most a team holds under the `team_size` setting (an addition: the original's teams hold
/// four); the setting offers the sizes from the original's four to this
pub const MOST_TEAM_SIZE: usize = 6;
/// The sizes the `team_size` setting offers, as the console takes them
pub const TEAM_SIZES: [&str; 3] = ["4", "5", "6"];

/// The team size the `team_size` setting chose (the original's four until it is changed)
static CHOSEN_TEAM_SIZE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(TEAM_SIZE);

/// How many operatives a team holds: the `team_size` setting, four (the original's) by default
pub fn team_size() -> usize {
    CHOSEN_TEAM_SIZE.load(std::sync::atomic::Ordering::Relaxed)
}

/// The size teams are shown and played at for `plan`: the setting's, or the plan's largest team when it holds more
/// (a plan made at six, loaded with the setting at four, keeps its six)
pub fn size_for(plan: &Plan) -> usize {
    let mut men = std::collections::HashMap::new();
    for m in plan.members.iter().filter(|m| m.team >= 0) {
        *men.entry(m.team).or_insert(0usize) += 1;
    }
    let largest = men.into_values().max().unwrap_or(0);
    team_size().max(largest)
}

/// The size a value of the `team_size` setting stands for: one it does not offer is the original's four
pub fn size_of_setting(value: &str) -> usize {
    value.trim().parse::<usize>().ok().filter(|n| (TEAM_SIZE..=MOST_TEAM_SIZE).contains(n)).unwrap_or(TEAM_SIZE)
}

/// Set the team size from the `team_size` setting's value (see `size_of_setting`)
pub fn set_team_size(value: &str) {
    CHOSEN_TEAM_SIZE.store(size_of_setting(value), std::sync::atomic::Ordering::Relaxed);
}

impl Start {
    /// The names of the player's teammates when the team is `size` strong: the team's own
    /// characters in the order of their places, then those of the other teams
    pub fn crew(&self, size: usize) -> Vec<String> {
        self.mates.iter().chain(&self.others).take(size.saturating_sub(1)).cloned().collect()
    }

    /// The player's teammates as the game enlists them: a crew of the setting's size, or of his own team's when the plan
    /// gives it more men
    pub fn crew_now(&self) -> Vec<String> {
        self.crew(team_size().max(self.mates.len() + 1))
    }

    /// How many men the plan's teams hold in all (the player among them)
    pub fn men(&self) -> usize {
        self.teams.iter().map(|t| t.members.len()).sum()
    }

    /// Where the player stands in the team's line (`spots`, at `place`)
    pub fn own_spot(&self, room_of: impl Fn(V3) -> Option<u32>) -> V3 {
        self.spots(room_of)[self.place]
    }

    /// The player's team as the plan has it, with its orders
    pub fn own_team(&self) -> Option<&TeamPlan> {
        self.teams.iter().find(|t| t.number == self.team)
    }

    /// Whether the plan has teams besides the player's, each to play its own plan
    pub fn several_teams(&self) -> bool {
        self.teams.iter().any(|t| t.number != self.team)
    }

    /// Where each member of the team stands, in the team's order (the player's is `place`), as
    /// `TeamPlan::spots` has it: the points are level with the insertion point
    pub fn spots(&self, room_of: impl Fn(V3) -> Option<u32>) -> Vec<V3> {
        if self.file.is_empty() {
            side_by_side(self.at, self.yaw, self.mates.len() + 1)
        } else {
            file_spots(self.at, self.heading, &self.file, room_of)
        }
    }
}

/// How a team starts: its point, the way it faces, its heading, its members in the team's order
/// and who stands at each place of its file (see `TeamPlan`)
struct Layout<'a> {
    at: V3,
    yaw: f32,
    heading: i32,
    crew: Vec<&'a Member>,
    file: Vec<usize>,
}

/// How team `t`, whose members are `roster` as the plan lists them, starts under `rule`. None
/// when it has no place to start.
fn lay_out<'a>(t: &Team, roster: &[&'a Member], rule: StartRule) -> Option<Layout<'a>> {
    match rule {
        StartRule::Before => {
            let at = t.starts.first()?.0;
            let mut crew = roster.to_vec();
            crew.sort_by_key(|m| (m.slot, !m.avatar));
            let yaw = t.first_move().map_or(0.0, |p| (at[0] - p[0]).atan2(p[2] - at[2]).to_degrees().rem_euclid(360.0));
            Some(Layout { at, yaw, heading: 0, crew, file: Vec::new() })
        }
        StartRule::Original { seed, heading, leader_first } => {
            let (at, k) = *t.starts.get(start_pick(seed, t.number, t.starts.len()))?;
            let order = team_order(roster);
            let heading = if heading { k } else { 0 };
            let crew = order.iter().map(|&i| roster[i]).collect();
            Some(Layout { at, yaw: heading_yaw(heading), heading, crew, file: file_order(&order, leader_first) })
        }
    }
}

/// The magazines the pouches among `equipment` add to the first gun and to the second
fn pouches(equipment: &[(String, u32)]) -> [u32; 2] {
    ["ex_primmags.eq", "ex_secmags.eq"].map(|file| equipment.iter().filter(|(f, _)| f.eq_ignore_ascii_case(file)).fold(0u32, |all, (_, n)| all.saturating_add(*n)))
}

impl Start {
    /// With the plan's own magazines alone, as before the pouches counted (an older scene is played back so)
    pub fn without_pouches(mut self) -> Start {
        for m in self.teams.iter_mut().flat_map(|t| &mut t.members) {
            for (gun, more) in m.kit.iter_mut().zip(pouches(&m.gear)) {
                gun.1 = gun.1.saturating_sub(more);
            }
        }
        self
    }
}

impl Member {
    /// The guns carried, each with its spare magazines: the plan's own number and what the magazine pouches among the
    /// special equipment add, `ex_primmags.eq` to the first gun and `ex_secmags.eq` to the second
    pub fn guns(&self) -> Vec<(String, u32)> {
        let more = pouches(&self.equipment).into_iter().chain(std::iter::repeat(0));
        self.weapons.iter().cloned().zip(self.magazines.iter().copied()).zip(more).map(|((gun, n), more)| (gun, n.saturating_add(more))).collect()
    }

    /// The round the plan names for each of `guns`, in the same order
    pub fn rounds(&self) -> Vec<String> {
        self.ammo.clone()
    }
}

impl Plan {
    /// Each team that has members and a place to start, lowest number first, starting by `rule`
    pub fn team_plans(&self, rule: StartRule) -> Vec<TeamPlan> {
        let mut out: Vec<TeamPlan> = self.teams.iter().filter_map(|t| {
            let roster: Vec<&Member> = self.members.iter().filter(|m| m.team == t.number as i32).collect();
            if roster.is_empty() {
                return None;
            }
            let Layout { at, yaw, heading, crew, file } = lay_out(t, &roster, rule)?;
            let members = crew.iter().map(|m| Operative {
                name: m.name.clone(),
                look: m.look(),
                kit: m.guns(),
                rounds: m.rounds(),
                gear: m.equipment.clone(),
                avatar: m.avatar,
            }).collect();
            Some(TeamPlan { number: t.number, at, yaw, members, orders: t.orders.clone(), heading, file })
        }).collect();
        out.sort_by_key(|t| t.number);
        out
    }

    /// The player's character, if the plan has one
    pub fn avatar(&self) -> Option<&Member> {
        self.members.iter().find(|m| m.avatar)
    }

    /// Where the player's team starts under `rule`: its insertion point, and which way it faces.
    /// None when the plan has no player, or its team has no place to start (a plan of hostages and
    /// terrorists the mission plays itself).
    pub fn start(&self, rule: StartRule) -> Option<Start> {
        // Some plans have no player, only characters the game plays (86 of Black Ops' 500): the
        // player then leads the first team that has a place to start
        let team = match self.avatar() {
            Some(me) => u32::try_from(me.team).ok()?,
            None => self.teams.iter().filter(|t| !t.starts.is_empty() && self.members.iter().any(|m| m.team == t.number as i32)).map(|t| t.number).min()?,
        };
        let t = self.teams.iter().find(|t| t.number == team)?;
        let roster: Vec<&Member> = self.members.iter().filter(|m| m.team == team as i32).collect();
        let Layout { at, yaw, heading, crew, file } = lay_out(t, &roster, rule)?;
        let place = crew.iter().position(|m| m.avatar).unwrap_or(0);
        let mates = crew.iter().enumerate().filter(|(k, _)| *k != place).map(|(_, m)| m.name.clone()).collect();
        let kits = crew.iter().map(|m| m.guns()).collect();
        let rounds = crew.iter().map(|m| m.rounds()).collect();
        let gear = crew.iter().map(|m| m.equipment.clone()).collect();
        let me = crew.get(place).filter(|m| m.avatar).map(|m| m.name.clone()).unwrap_or_default();
        let mut rest: Vec<&Member> = self.members.iter().filter(|m| m.team != team as i32 && m.team >= 0).collect();
        rest.sort_by_key(|m| (m.team, m.slot));
        if let StartRule::Original { .. } = rule {
            // Each team in its own order, as `team_plans` lists its men
            let teams: std::collections::BTreeSet<i32> = rest.iter().map(|m| m.team).collect();
            rest = teams.into_iter().flat_map(|t| {
                let roster: Vec<&Member> = self.members.iter().filter(|m| m.team == t).collect();
                team_order(&roster).into_iter().map(|i| roster[i]).collect::<Vec<_>>()
            }).collect();
        }
        let others = rest.iter().map(|m| m.name.clone()).collect();
        let other_kits = rest.iter().map(|m| m.guns()).collect();
        let other_rounds = rest.iter().map(|m| m.rounds()).collect();
        let other_gear = rest.iter().map(|m| m.equipment.clone()).collect();
        let looks = crew.iter().map(|m| m.look()).collect();
        let other_looks = rest.iter().map(|m| m.look()).collect();
        let teams = self.team_plans(rule);
        Some(Start { teams, at, yaw, team, mates, me, others, place, kits, rounds, other_rounds, gear, other_kits, other_gear, looks, other_looks, heading, file, notes: Vec::new() })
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
        designation: f[2].clone(),
        rating: f[3].clone(),
        face: f[4].clone(),
        tail: f[9..].to_vec(),
        ..Member::default()
    };
    // The block: their type, their kit, two more lines, the weapons, then the uniform's folder and
    // how many models it has, the models, and how many pieces of equipment, and those
    let lines: Vec<Vec<String>> = body.iter().map(|l| fields(l)).collect();
    m.kind = lines.first().and_then(|l| l.first().cloned()).unwrap_or_default();
    m.kit = lines.get(1).and_then(|l| l.first().cloned()).unwrap_or_default();
    let mut at = 2;
    while let Some(line) = lines.get(at) {
        if line.first().is_some_and(|w| w == "Primary+" || w == "Secondary+") {
            m.labels.push(line[0].clone());
            m.weapons.extend(line.get(1).cloned());
            m.magazines.push(line.get(2).and_then(|n| n.parse().ok()).unwrap_or(0));
            m.ammo.push(line.get(3).cloned().unwrap_or_default());
        } else if !m.weapons.is_empty() {
            break;
        } else {
            m.head_lines.push(line.first().cloned().unwrap_or_default());
        }
        at += 1;
    }
    m.uniform = lines.get(at).and_then(|l| l.first().cloned()).unwrap_or_default();
    let models: usize = lines.get(at + 1).and_then(|l| l.first()?.parse().ok()).unwrap_or(0);
    // A count the block cannot hold is a broken file, whatever it would do to the places after it
    if models > lines.len() {
        bail!("a member's model count {models} is more than the lines of his block");
    }
    m.models = lines.iter().skip(at + 2).take(models).filter_map(|l| l.first().cloned()).collect();
    let gear = at + 2 + models;
    m.equipment = lines.iter().skip(gear + 1).filter_map(|l| Some((l.first()?.clone(), l.get(1)?.parse().ok()?))).collect();
    Ok(m)
}

pub fn read(path: &Path) -> Result<Plan> {
    let bytes = crate::gamedata::read(path).with_context(|| format!("could not read {}", path.display()))?;
    // Latin-1
    let text: String = bytes.iter().map(|&b| b as char).collect();
    parse(&text).with_context(|| format!("{}", path.display()))
}

/// The first three lines of a plan file (its map, the map's folder, the mission file), without reading the rest
pub fn header(text: &str) -> Option<(String, String, String)> {
    // Blank lines and comment lines are skipped, as `parse` does
    let mut lines = text.lines().map(|l| uncommented(l).trim()).filter(|l| !l.is_empty());
    let mut first = || fields(lines.next()?).into_iter().next();
    Some((first()?, first()?, first()?))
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
            let n = |s: &str| s.parse::<f32>().ok().filter(|v| v.is_finite()).with_context(|| format!("team {number}'s starting place is not a finite number: {s}"));
            team.starts.push(([n(x)?, n(y)?, n(z)?], flag.parse().unwrap_or(0)));
        }
        r.skip_blank();
        if r.lines.get(r.at) == Some(&"BeginPlan") {
            r.at += 1;
            team.has_plan = true;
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
    #[test]
    fn an_older_scene_has_the_plans_own_magazines_alone() {
        let member = Member {
            weapons: vec!["a.wpn".into(), "b.wpn".into()], magazines: vec![5, 4], equipment: vec![("ex_primmags.eq".into(), 3), ("ex_secmags.eq".into(), 2)], ..Default::default()
        };
        let man = Operative { kit: member.guns(), gear: member.equipment.clone(), ..Default::default() };
        assert_eq!(man.kit.iter().map(|k| k.1).collect::<Vec<_>>(), [8, 6]);
        let start = Start { teams: vec![TeamPlan { members: vec![man], ..Default::default() }], ..Default::default() }.without_pouches();
        assert_eq!(start.teams[0].members[0].kit.iter().map(|k| k.1).collect::<Vec<_>>(), [5, 4]);
        let huge = Member { equipment: vec![("ex_primmags.eq".into(), u32::MAX), ("ex_primmags.eq".into(), 9)], ..member };
        assert_eq!(huge.guns()[0].1, u32::MAX);
    }

    #[test]
    fn a_magazine_pouch_adds_its_count_to_its_own_gun() {
        let pouches = |weapons: &[&str], equipment: &[(&str, u32)]| Member {
            weapons: weapons.iter().map(|w| w.to_string()).collect(),
            magazines: vec![5; weapons.len()],
            equipment: equipment.iter().map(|&(f, n)| (f.to_string(), n)).collect(),
            ..Member::default()
        }.guns().into_iter().map(|g| g.1).collect::<Vec<_>>();
        let both = ["pw_mp5.wpn", "sw_mark23.wpn"];
        assert_eq!(pouches(&both, &[("ex_flash.eq", 3)]), [5, 5]);
        assert_eq!(pouches(&both, &[("ex_primmags.eq", 3)]), [8, 5]);
        assert_eq!(pouches(&both, &[("EX_SecMags.eq", 2), ("ex_frag.eq", 3)]), [5, 7]);
        // One in each place for special equipment
        assert_eq!(pouches(&both, &[("ex_primmags.eq", 3), ("ex_primmags.eq", 3)]), [11, 5]);
        // No second gun, nothing to add it to
        assert_eq!(pouches(&both[..1], &[("ex_secmags.eq", 3)]), [5]);
    }

    #[test]
    fn the_header_skips_blank_and_comment_lines_as_the_parse_does() {
        let body = "a.map\nA\nA.THT\n0\n";
        assert_eq!(header(body), Some(("a.map".into(), "A".into(), "A.THT".into())));
        let lead = format!("\n// a comment first\n\n{body}");
        assert_eq!(header(&lead), Some(("a.map".into(), "A".into(), "A.THT".into())));
        assert_eq!(header("\n\n"), None);
    }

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
        let start = plan.start(StartRule::Before).unwrap();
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
        let spots = start.spots(|_| None);
        assert_eq!(spots.len(), 2);
        assert!((spots[1][0] - spots[0][0] - SPACING).abs() < 1e-2 && spots[0][2] == 200.0);
    }

    // Each gun's round goes with its member, in the same order as the kits
    #[test]
    fn each_members_rounds_go_with_his_kit() {
        let plan = parse(&text("\n")).unwrap();
        let rounds = vec!["9mmP(FMJ)".to_string(), "0.45(FMJ)".to_string()];
        for rule in [StartRule::Before, StartRule::Original { seed: 1, heading: true, leader_first: true }] {
            let start = plan.start(rule).unwrap();
            assert_eq!(start.rounds, [rounds.clone(), rounds.clone()]);
            assert_eq!(start.other_rounds.len(), start.other_kits.len());
            assert!(start.teams.iter().flat_map(|t| &t.members).all(|m| m.rounds == rounds));
        }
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
        let start = plan.start(StartRule::Before).unwrap();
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
        let teams = plan.team_plans(StartRule::Before);
        // Team 1 has Arnavisca but no steps, team 0 holds the player and Haider
        assert_eq!(teams.iter().map(|t| t.number).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(teams[0].members.iter().map(|m| (m.name.as_str(), m.avatar)).collect::<Vec<_>>(), [("Haider, K\u{e4}rl", false), ("Chavez, Domingo", true)]);
        assert_eq!(teams[0].orders.len(), 4);
        assert_eq!(teams[1].members.len(), 1);
        assert_eq!(plan.start(StartRule::Before).unwrap().teams, teams);
        assert_eq!(teams[0].spots(|_| None).len(), 2);
    }

    // The other teams' men are listed in their own teams' order, which a team's places make by putting each man in at his
    // place: A at 0, then B at 0 before him, C at 1 between them
    #[test]
    fn the_other_teams_men_are_listed_in_their_teams_order() {
        let mut plan = parse(&text("\n")).unwrap();
        let like = plan.members[0].clone();
        plan.members.retain(|m| m.avatar);
        for (name, slot) in [("A", 0), ("B", 0), ("C", 1)] {
            plan.members.push(Member { name: name.into(), avatar: false, team: 1, slot, ..like.clone() });
        }
        let start = plan.start(StartRule::Original { seed: 0, heading: true, leader_first: true }).unwrap();
        let team: Vec<String> = start.teams.iter().find(|t| t.number == 1).unwrap().members.iter().map(|m| m.name.clone()).collect();
        assert_eq!(team, ["B", "C", "A"]);
        assert_eq!(start.others, team, "each with his own kit");
    }

    #[test]
    fn a_plan_with_no_player_has_the_player_lead_its_first_team() {
        let mut plan = parse(&text("\n")).unwrap();
        for m in &mut plan.members {
            m.avatar = false;
        }
        let start = plan.start(StartRule::Before).unwrap();
        // Team 0 holds Haider (slot 0) and Chavez (slot 1): the first of them is the player
        assert_eq!((start.team, start.place, start.mates.as_slice()), (0, 0, ["Chavez, Domingo".to_string()].as_slice()));
    }

    #[test]
    fn a_plan_with_no_team_for_the_player_has_no_start() {
        // A mission of hostages and terrorists the game plays has members with no team and no places
        let plan = parse("tm01.map\nTM01\nTM01_HRC.HRC\n1\n\"TeamMember0\" \"Choi\" \"[ No Designation ]\" 31 c.bmp c.ACT ai -1 -1 0 0 0\n\"TEAM MEMBER\"\n\"Black\"\n\n\"TM01_HRC.HRC\"\n\n0\n").unwrap();
        assert_eq!((plan.members[0].team, plan.teams.len()), (-1, 0));
        assert_eq!(plan.start(StartRule::Before), None);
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

    /// A plan of one team, number 1, that starts at `starts`, whose members are listed as
    /// (name, slot, avatar), and whose plan moves along +x
    fn team_plan(members: &[(&str, i32, bool)], starts: &[(V3, i32)]) -> Plan {
        Plan {
            members: members.iter().map(|&(name, slot, avatar)| Member { name: name.to_string(), team: 1, slot, avatar, ..Member::default() }).collect(),
            teams: vec![Team { number: 1, starts: starts.to_vec(), steps: vec!["MoveTo 900 50 200 0".to_string()], ..Team::default() }],
            ..Plan::default()
        }
    }

    const ORIGINAL: StartRule = StartRule::Original { seed: 7, heading: true, leader_first: false };
    const LEADER: StartRule = StartRule::Original { seed: 7, heading: true, leader_first: true };
    const LOST: StartRule = StartRule::Original { seed: 7, heading: false, leader_first: false };

    fn near(a: V3, b: V3) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 0.01)
    }

    fn names(t: &TeamPlan) -> Vec<&str> {
        t.members.iter().map(|m| m.name.as_str()).collect()
    }

    /// Where the view with this yaw looks, on the floor plan
    fn facing(yaw: f32) -> [f32; 2] {
        let (s, c) = yaw.to_radians().sin_cos();
        [-s, c]
    }

    #[test]
    fn the_roster_first_stands_on_the_point_the_leader_by_slot_80_behind() {
        // The plan lists the second (slot 1) before the leader (slot 0): the leader leads, and the
        // second stands on the start point with the leader 80 behind him along -z
        let at = [24200.3, 33000.0, 30049.6];
        let plan = team_plan(&[("Listed", 1, false), ("Leader", 0, false)], &[(at, 0)]);
        let t = &plan.team_plans(ORIGINAL)[0];
        assert_eq!(names(t), ["Leader", "Listed"], "the team's order: the leader first");
        let spots = t.spots(|_| Some(3));
        assert!(near(spots[1], at), "Listed on the point: {spots:?}");
        assert!(near(spots[0], [24200.3, 33000.0, 29969.6]), "Leader 80 behind: {spots:?}");
        // The player's own team the same: he leads, and may stand behind his teammate
        let plan = team_plan(&[("Listed", 1, false), ("Leader", 0, true)], &[(at, 0)]);
        let s = plan.start(ORIGINAL).unwrap();
        assert_eq!((s.me.as_str(), s.place, s.mates.as_slice()), ("Leader", 0, ["Listed".to_string()].as_slice()));
        assert!(near(s.own_spot(|_| Some(3)), [24200.3, 33000.0, 29969.6]));
        assert!(near(s.spots(|_| Some(3))[1], at));
    }

    #[test]
    fn with_leader_first_the_leader_stands_on_the_point_and_the_rest_follow_in_team_order() {
        let at = [100.0, 50.0, 200.0];
        // Listed C (slot 2), A (slot 0), B (slot 1): the team's order is A, B, C
        let plan = team_plan(&[("C", 2, false), ("A", 0, false), ("B", 1, false)], &[(at, 0)]);
        let t = &plan.team_plans(LEADER)[0];
        assert_eq!(names(t), ["A", "B", "C"]);
        assert_eq!(t.file, [0, 1, 2]);
        let spots = t.spots(|_| None);
        assert!(near(spots[0], at) && near(spots[1], [100.0, 50.0, 120.0]) && near(spots[2], [100.0, 50.0, 40.0]), "{spots:?}");
        // The original's order on the same plan: C on the point, then A, then B
        let t = &plan.team_plans(ORIGINAL)[0];
        assert_eq!(t.file, [2, 0, 1]);
        let spots = t.spots(|_| None);
        assert!(near(spots[2], at) && near(spots[0], [100.0, 50.0, 120.0]) && near(spots[1], [100.0, 50.0, 40.0]), "{spots:?}");
        // The one choice, each way
        assert_eq!(file_order(&[1, 2, 0], false), [2, 0, 1]);
        assert_eq!(file_order(&[1, 2, 0], true), [0, 1, 2]);
        assert_eq!(file_order(&[0, 1], false), [0, 1], "a team listed in its order stands so either way");
        // The owner's answer: the leader on the point (the original's order is a defect, fixed)
        assert!(LEADER_FIRST, "the leader stands on the point");
    }

    #[test]
    fn team_order_is_insert_at_slot_in_roster_order() {
        let m = |slot: i32| Member { slot, ..Member::default() };
        let order = |slots: &[i32]| {
            let members: Vec<Member> = slots.iter().map(|&s| m(s)).collect();
            team_order(&members.iter().collect::<Vec<_>>())
        };
        // Slots 1 then 0: the second listed leads, the first is second
        assert_eq!(order(&[1, 0]), [1, 0]);
        // A gap: 0, 3, 1 listed: 0 leads, then the one of slot 1 (put in at its place), then slot 3
        assert_eq!(order(&[0, 3, 1]), [0, 2, 1]);
        // Where it is not the slots' order: 2, 1, 0 listed. Slot 1 comes when one is taken, so it
        // goes after him; slot 0 goes first
        assert_eq!(order(&[2, 1, 0]), [2, 0, 1]);
        assert_eq!(order(&[]), Vec::<usize>::new());
        assert_eq!(order(&[5]), [0], "a team of one");
    }

    #[test]
    fn heading_0_files_along_minus_z_and_faces_plus_z() {
        let at = [100.0, 50.0, 200.0];
        let plan = team_plan(&[("A", 0, false), ("B", 1, false), ("C", 2, false), ("D", 3, false)], &[(at, 0)]);
        let t = &plan.team_plans(ORIGINAL)[0];
        let spots = t.spots(|_| None);
        for (k, z) in [200.0, 120.0, 40.0, -40.0].into_iter().enumerate() {
            assert!(near(spots[k], [100.0, 50.0, z]), "{k}: {spots:?}");
        }
        assert_eq!(heading_yaw(0), 0.0);
        assert_eq!(t.yaw, 0.0);
        let f = facing(t.yaw);
        assert!(f[0].abs() < 1e-5 && (f[1] - 1.0).abs() < 1e-5, "faces +z: {f:?}");
        // Not along the first move, which is +x here
        assert_ne!(t.yaw, plan.team_plans(StartRule::Before)[0].yaw);
    }

    #[test]
    fn heading_64_turns_the_file_to_minus_x_and_faces_plus_x() {
        let at = [100.0, 50.0, 200.0];
        let plan = team_plan(&[("A", 0, false), ("B", 1, false), ("C", 2, false), ("D", 3, false), ("E", 4, false)], &[(at, 64)]);
        let t = &plan.team_plans(ORIGINAL)[0];
        assert_eq!(t.heading, 64);
        let spots = t.spots(|_| None);
        for (k, x) in [100.0, 20.0, -60.0, -140.0].into_iter().enumerate() {
            assert!((spots[k][0] - x).abs() < 0.01 && (spots[k][2] - 200.0).abs() < 0.01, "{k}: {spots:?}");
        }
        // The fifth takes the table's place to the side, (-80, -80), turned: behind and to +z
        assert!(near(spots[4], [20.0, 50.0, 280.0]), "{spots:?}");
        let f = facing(t.yaw);
        assert!((f[0] - 1.0).abs() < 1e-5 && f[1].abs() < 1e-5, "faces +x: {f:?} (yaw {})", t.yaw);
        assert!((heading_yaw(64) - 270.0).abs() < 1e-3);
        assert!((heading_yaw(128) - 180.0).abs() < 1e-3);
        assert!((heading_yaw(-64) - 90.0).abs() < 1e-3);
    }

    #[test]
    fn without_the_heading_fix_64_files_along_minus_z_and_faces_plus_z() {
        // As the original runs a mission started through its planning screens
        let at = [100.0, 50.0, 200.0];
        let plan = team_plan(&[("A", 0, false), ("B", 1, false)], &[(at, 64)]);
        let t = &plan.team_plans(LOST)[0];
        let spots = t.spots(|_| None);
        assert!(near(spots[0], at) && near(spots[1], [100.0, 50.0, 120.0]), "{spots:?}");
        assert_eq!((t.heading, t.yaw), (0, 0.0));
    }

    #[test]
    fn a_team_of_one_stands_on_the_point_and_one_of_eight_takes_the_table_in_order() {
        let at = [0.0, 0.0, 0.0];
        let plan = team_plan(&[("A", 0, false)], &[(at, 0)]);
        assert_eq!(plan.team_plans(ORIGINAL)[0].spots(|_| None), [at]);
        let eight: Vec<(String, i32, bool)> = (0..8).map(|k| (format!("M{k}"), k, false)).collect();
        let eight: Vec<(&str, i32, bool)> = eight.iter().map(|(n, s, a)| (n.as_str(), *s, *a)).collect();
        let plan = team_plan(&eight, &[(at, 0)]);
        let spots = plan.team_plans(ORIGINAL)[0].spots(|_| None);
        for (k, s) in spots.iter().enumerate() {
            assert!(near(*s, [FILE_OFFSETS[k][0], 0.0, FILE_OFFSETS[k][1]]), "{k}: {s:?}");
        }
        assert!(near(spots[7], [80.0, 0.0, -160.0]));
    }

    #[test]
    fn a_spot_in_another_room_uses_its_offset_up_and_after_18_the_start_is_used() {
        let at = [100.0, 50.0, 200.0];
        let plan = team_plan(&[("A", 0, false), ("B", 1, false), ("C", 2, false)], &[(at, 0)]);
        let t = &plan.team_plans(LEADER)[0];
        // Past z 100 is another room: the third's place (z 40) and the fourth's (-40) are passed
        // over, and he takes the next, (-80, -80)
        let rooms = |p: V3| Some(if p[2] >= 100.0 { 1 } else { 2 });
        let spots = t.spots(rooms);
        assert!(near(spots[0], at) && near(spots[1], [100.0, 50.0, 120.0]) && near(spots[2], [20.0, 50.0, 120.0]), "{spots:?}");
        assert_eq!(file_places(at, 0, 3, rooms), [Some(0), Some(1), Some(4)]);
        // Every place but the point in another room: past the table the start point itself
        let only_the_point = |p: V3| Some(if near(p, at) { 1 } else { 2 });
        assert_eq!(t.spots(only_the_point), [at, at, at]);
        assert_eq!(file_places(at, 0, 3, only_the_point), [Some(0), None, None]);
        // A start with no room counts every spot as in it
        let no_start_room = |p: V3| if near(p, at) { None } else { Some(2) };
        assert_eq!(file_places(at, 0, 3, no_start_room), [Some(0), Some(1), Some(2)]);
        // Past 18 members, the start point
        let many: Vec<(String, i32, bool)> = (0..20).map(|k| (format!("M{k}"), k, false)).collect();
        let many: Vec<(&str, i32, bool)> = many.iter().map(|(n, s, a)| (n.as_str(), *s, *a)).collect();
        let spots = team_plan(&many, &[(at, 0)]).team_plans(LEADER)[0].spots(|_| Some(1));
        assert!(near(spots[17], [260.0, 50.0, -40.0]) && near(spots[18], at) && near(spots[19], at), "{spots:?}");
    }

    #[test]
    fn one_of_several_places_is_picked_from_the_seed_each_team_its_own() {
        // One place: always it
        for seed in 0..50 {
            assert_eq!(start_pick(seed, 1, 1), 0);
        }
        // Three: the same for the same seed and team, each in time, and teams apart
        let picks: Vec<usize> = (0..60).map(|seed| start_pick(seed, 1, 3)).collect();
        assert!(picks.iter().all(|&p| p < 3));
        assert_eq!(picks, (0..60).map(|seed| start_pick(seed, 1, 3)).collect::<Vec<_>>());
        for p in 0..3 {
            assert!(picks.contains(&p), "{picks:?}");
        }
        assert!((0..60).any(|seed| start_pick(seed, 1, 3) != start_pick(seed, 2, 3)), "each team draws its own");
        // A made-up plan with three places starts at the one picked, and the same again
        let starts = [([0.0, 0.0, 0.0], 0), ([500.0, 0.0, 0.0], 0), ([1000.0, 0.0, 0.0], 64)];
        let plan = team_plan(&[("A", 0, false)], &starts);
        for seed in [1, 2, 3, 99] {
            let rule = StartRule::live(seed);
            let t = &plan.team_plans(rule)[0];
            let (at, k) = starts[start_pick(seed, 1, 3)];
            assert_eq!((t.at, t.heading), (at, k));
            assert_eq!(plan.team_plans(rule), plan.team_plans(rule));
            assert_eq!(plan.start(rule).unwrap().at, at, "the player's team: the same place");
        }
        // Before, the first
        assert_eq!(plan.team_plans(StartRule::Before)[0].at, starts[0].0);
    }

    #[test]
    fn with_the_rule_off_the_start_is_as_before() {
        // Haider (slot 0) and the player (slot 1) at (100, 50, 200), the first move along +z
        let plan = parse(&text("\n")).unwrap();
        let s = plan.start(StartRule::Before).unwrap();
        assert_eq!((s.at, s.yaw, s.place, s.heading), ([100.0, 50.0, 200.0], 0.0, 1, 0));
        assert!(s.file.is_empty());
        // Side by side across the way it faces, 70 apart, in the order of their places
        assert_eq!(s.spots(|_| Some(1)), [[65.0, 50.0, 200.0], [135.0, 50.0, 200.0]]);
        let t = &s.teams[0];
        assert_eq!((t.yaw, t.spots(|_| Some(1))), (0.0, vec![[65.0, 50.0, 200.0], [135.0, 50.0, 200.0]]));
        // Of two places, the first, whatever the seed
        let t1 = &plan.team_plans(StartRule::Before)[1];
        assert_eq!(t1.at, [1.0, 2.0, 3.0]);
        // A team whose first move is along +x faces it: yaw 270
        let plan = team_plan(&[("A", 0, false), ("B", 1, false)], &[([100.0, 50.0, 200.0], 0)]);
        let t = &plan.team_plans(StartRule::Before)[0];
        assert!((t.yaw - 270.0).abs() < 1e-3, "{}", t.yaw);
        assert!(t.file.is_empty());
        // The live rule is the original's, with the heading kept
        assert_eq!(StartRule::live(5), StartRule::Original { seed: 5, heading: true, leader_first: LEADER_FIRST });
    }

    /// Every plan of the game, by path, when the game's data is there
    fn shipped() -> Vec<(std::path::PathBuf, Plan)> {
        let Ok(dir) = std::fs::read_dir("data/plan") else { return Vec::new() };
        let mut out: Vec<_> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln")))
            .map(|p| { let plan = super::read(&p).unwrap(); (p, plan) }).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    #[test]
    fn every_shipped_team_has_one_place_and_a_heading_of_0_or_64() {
        let plans = shipped();
        if plans.is_empty() {
            println!("SKIPPED: no data/plan");
            return;
        }
        let mut headings = std::collections::BTreeMap::<i32, usize>::new();
        let mut several = Vec::new();
        for (path, plan) in &plans {
            for t in &plan.teams {
                if t.starts.len() != 1 {
                    several.push(format!("{} team {}: {} places", path.display(), t.number, t.starts.len()));
                }
                for (_, k) in &t.starts {
                    *headings.entry(*k).or_default() += 1;
                }
            }
        }
        println!("{} plans; headings {headings:?}; teams with other than one place: {several:?}", plans.len());
        assert!(several.is_empty(), "{several:?}");
        assert!(headings.keys().all(|k| *k == 0 || *k == 64), "{headings:?}");
        if plans.len() == 500 {
            assert_eq!(headings.get(&0), Some(&1172));
            assert_eq!(headings.get(&64), Some(&2));
        }
    }

    #[test]
    fn the_roster_first_is_not_the_leader_in_142_shipped_teams_and_not_the_player_in_33() {
        let plans = shipped();
        if plans.is_empty() {
            println!("SKIPPED: no data/plan");
            return;
        }
        let (mut teams, mut not_leader, mut with_player, mut player_behind, mut player_leads) = (0, 0, 0, 0, 0);
        for (_, plan) in &plans {
            for t in &plan.teams {
                let roster: Vec<&Member> = plan.members.iter().filter(|m| m.team == t.number as i32).collect();
                if roster.is_empty() {
                    continue;
                }
                teams += 1;
                let order = team_order(&roster);
                // The leader is the lowest slot
                assert_eq!(roster[order[0]].slot, roster.iter().map(|m| m.slot).min().unwrap());
                not_leader += (order[0] != 0) as usize;
                if let Some(me) = roster.iter().position(|m| m.avatar) {
                    with_player += 1;
                    player_behind += (me != 0) as usize;
                    player_leads += (order[0] == me) as usize;
                    // The original puts the roster's first on the point; under the live rule the
                    // player, who leads, stands there in every team
                    let original = plan.start(ORIGINAL).unwrap();
                    assert_eq!(original.file[0] == original.place, me == 0);
                    let live = plan.start(StartRule::live(1)).unwrap();
                    assert_eq!(live.file[0], live.place, "the player on the point");
                }
            }
        }
        println!("{teams} teams: roster first not the leader in {not_leader} (the original puts him on the point); {with_player} with the player, who leads in {player_leads} and is not first in {player_behind}: he started behind a teammate there in the original, and starts on the point now");
        assert_eq!(player_leads, with_player, "the player leads his team");
        if plans.len() == 500 {
            assert_eq!((teams, not_leader, with_player, player_behind), (1169, 142, 414, 33));
        }
    }

    #[test]
    fn every_shipped_start_point_over_a_floor_has_a_room_and_the_used_up_offsets_are_counted() {
        let plans = shipped();
        if plans.is_empty() || !std::path::Path::new("data/map").exists() {
            println!("SKIPPED: no data/plan or data/map");
            return;
        }
        // Each level once
        let mut by_map = std::collections::BTreeMap::<std::path::PathBuf, Vec<&Plan>>::new();
        let mut no_map = Vec::new();
        for (path, plan) in &plans {
            match crate::util::find_named(std::path::Path::new("data/map"), &plan.dir).and_then(|d| crate::util::find_named(&d, &plan.map)) {
                Some(map) => by_map.entry(map).or_default().push(plan),
                None => no_map.push(path.display().to_string()),
            }
        }
        let (mut starts, mut used_up, mut at_the_point, mut members) = (0, 0, 0, 0);
        let (mut roomless, mut floorless) = (Vec::new(), Vec::new());
        for (map, plans) in &by_map {
            let level = crate::map::read(map).unwrap();
            let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
            let room_of = |p: V3| crate::sim::room_with_floor(&level, &world, p);
            for plan in plans {
                for t in &plan.teams {
                    let n = plan.members.iter().filter(|m| m.team == t.number as i32).count();
                    for &(at, k) in &t.starts {
                        starts += 1;
                        if start_room(at, room_of).1.is_none() {
                            // A start with no floor under it in the level at all is one the game
                            // starts elsewhere (a player's at a spawn point): counted apart
                            let floor = world.ground_at(at[0], at[2], at[1] + 1000.0);
                            let players = plan.members.iter().any(|m| m.avatar && m.team == t.number as i32) || (plan.avatar().is_none() && plan.start(StartRule::Before).is_some_and(|s| s.team == t.number));
                            let line = format!("{} {} team {} at {at:?}{}", map.display(), plan.mission, t.number, if players { " (the player's team)" } else { "" });
                            if floor.is_some() { roomless.push(line) } else { floorless.push(line) }
                            continue;
                        }
                        let places = file_places(at, k, n, room_of);
                        members += n;
                        at_the_point += places.iter().filter(|p| p.is_none()).count();
                        used_up += places.iter().flatten().max().map_or(0, |last| last + 1).saturating_sub(places.iter().flatten().count());
                    }
                }
            }
        }
        println!("{} levels, {starts} start points, {members} members placed; {used_up} places of the table passed over (another room), {at_the_point} put on the point past the table; plans whose level is missing: {no_map:?}; start points with no floor in the level: {floorless:#?}", by_map.len());
        assert!(roomless.is_empty(), "start points over a floor with no room: {roomless:#?}");
        assert!(starts > 0);
        if plans.len() == 500 {
            assert_eq!((starts, floorless.len()), (1123, 11), "{floorless:#?}");
        }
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
            with_start += plan.start(StartRule::Before).is_some() as usize;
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

    #[test]
    fn a_written_plan_reads_back_with_every_members_kit() {
        let plan = parse(&text("\n")).unwrap();
        let again = parse(&write::plan_text(&plan)).unwrap();
        assert_eq!(again, plan);
        let me = again.avatar().unwrap();
        assert_eq!(me.ammo, ["9mmP(FMJ)", "0.45(FMJ)"]);
        assert_eq!(me.labels, ["Primary+", "Secondary+"]);
        assert_eq!((me.uniform.as_str(), me.models.as_slice()), ("team_hrt", &["grey_M_a".to_string(), "grey_M_b".to_string(), "grey_M_c".to_string()][..]));
        assert_eq!(again.members[2].name, "Haider, K\u{e4}rl");
        // each member's kit, uniform and models, as the game is dealt them
        let (a, b) = (plan.start(StartRule::Before).unwrap(), again.start(StartRule::Before).unwrap());
        assert_eq!((a.kits, a.gear, a.looks, a.other_kits, a.other_gear, a.other_looks), (b.kits, b.gear, b.looks, b.other_kits, b.other_gear, b.other_looks));
    }

    #[test]
    fn every_plan_in_the_game_reads_back_as_written() {
        let Ok(dir) = std::fs::read_dir("data/plan") else { return };
        for path in dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))) {
            let plan = super::read(&path).unwrap_or_else(|e| panic!("{e:#}"));
            let again = parse(&write::plan_text(&plan)).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
            assert_eq!(again, plan, "{}", path.display());
        }
    }

    /// A plan file for a mission named on its third line, in a scratch folder; its path
    fn plan_for(dir: &std::path::Path, file: &str, mission_line: &str) -> std::path::PathBuf {
        let mut plan = parse(&text("\n")).unwrap();
        plan.mission = mission_line.to_string();
        let path = dir.join(file);
        write::save(&plan, &path).unwrap();
        path
    }

    #[test]
    fn a_campaigns_milestone_is_used_only_when_its_mission_line_is_the_current_missions() {
        let dir = std::env::temp_dir().join(format!("rr-milestone-pick-{}", std::process::id()));
        let a = plan_for(&dir, "a_default.pln", "A.MIS");
        let b = plan_for(&dir, "b_default.pln", "B.MIS");
        // What the pages wrote on the way to action in mission A (its plan, written as it was read)
        let planner = planner::Planner::load("a_hrc", crate::mission::Difficulty::Hard, &a).unwrap();
        let milestone = planner.write_milestone(&dir.join("camp")).unwrap();
        // RETRY of A: its own milestone
        assert_eq!(planner::Planner::pick_source(Some(&milestone), Some(a.clone()), None), Some(milestone.clone()));
        // CONTINUE into B: B's default plan, not A's milestone
        assert_eq!(planner::Planner::pick_source(Some(&milestone), Some(b.clone()), None), Some(b.clone()));
        // The compare is exact, case included
        let lower = plan_for(&dir, "a_lower.pln", "a.mis");
        assert_eq!(planner::Planner::pick_source(Some(&milestone), Some(lower.clone()), None), Some(lower));
        // No campaign copy: the default; a copy that is not there: the default
        assert_eq!(planner::Planner::pick_source(None, Some(b.clone()), None), Some(b.clone()));
        assert_eq!(planner::Planner::pick_source(Some(&dir.join("none.pln")), Some(b.clone()), None), Some(b));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_milestone_plan_is_written_under_the_user_data_folder() {
        let root = std::env::temp_dir().join(format!("rr-milestone-{}", std::process::id()));
        let plan = parse(&text("\n")).unwrap();
        let planner = planner::Planner { mission: "cl01_hrc".into(), difficulty: crate::mission::Difficulty::Hard, plan: plan.clone(), source: "x.pln".into() };
        let path = planner.write_milestone(&root).unwrap();
        assert_eq!(path, root.join("plan").join("mileston.pln"));
        assert_eq!(read(&path).unwrap(), plan);
        assert_eq!(planner.start_words(&path), ["--mission", "cl01_hrc", "--difficulty", "hard", "--plan", path.to_str().unwrap()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A plan with one member whose block says `models` models
    fn plan_with_models(models: &str, start: &str) -> String {
        format!("a.map\nA\nA.THT\n1\n\"TeamMember0\" \"Man\" \"[ No Designation ]\" 0 x.bmp x.act avatar 0 0 0 0 0\n\"TEAM MEMBER\"\n\"Kit\"\n\"NONE\"\n\"NONE\"\n\"Primary+\" \"pw.wpn\" 5 \"556\"\n\"team_hrt\"\n{models}\n\"m_a\"\n1\n\"x.eq\" 1\n\nA.THT\n1\n0\n1\n{start} 0\nBeginPlan\nEndPlan\n")
    }

    #[test]
    fn an_absurd_model_count_is_an_error_not_an_overflow() {
        let text = plan_with_models("18446744073709551615", "1 2 3");
        assert!(parse(&text).is_err(), "a count the block cannot hold");
        assert!(parse(&plan_with_models("1", "1 2 3")).is_ok());
    }

    #[test]
    fn a_start_that_is_not_a_finite_number_is_an_error() {
        assert!(parse(&plan_with_models("1", "NaN 2 3")).is_err());
        assert!(parse(&plan_with_models("1", "1 inf 3")).is_err());
    }

    #[test]
    fn the_header_is_the_first_three_lines_alone() {
        let h = header("\"cl09.map\" // x\nCL09\nCL09_THT.tht\ngarbage that is no plan\n").unwrap();
        assert_eq!(h, ("cl09.map".to_string(), "CL09".to_string(), "CL09_THT.tht".to_string()));
        assert_eq!(header("one\ntwo\n"), None);
    }
    #[test]
    fn team_size_defaults_to_the_games_4_and_4_changes_nothing() {
        // The setting starts at the original's four, and the crew it asks for is the one the game's
        // own size asks for
        assert_eq!(team_size(), TEAM_SIZE);
        assert_eq!(TEAM_SIZES, ["4", "5", "6"]);
        assert_eq!(size_of_setting("4"), TEAM_SIZE);
        assert_eq!(size_of_setting("6"), MOST_TEAM_SIZE);
        assert_eq!(size_of_setting("9"), TEAM_SIZE, "a size the setting does not offer plays as the original");
        let member = |name: &str, team: i32, slot: i32, avatar: bool| Member { name: name.to_string(), team, slot, avatar, ..Member::default() };
        let plan = Plan {
            members: vec![member("P", 0, 0, true), member("A", 1, 0, false), member("B", 1, 1, false), member("C", 1, 2, false), member("D", 1, 3, false)],
            teams: vec![0, 1].into_iter().map(|number| Team { number, starts: vec![([0.0; 3], 0)], ..Team::default() }).collect(),
            ..Plan::default()
        };
        let start = plan.start(StartRule::Before).unwrap();
        // The player's team has him alone: the others fill a crew of the size asked
        assert_eq!(start.crew(TEAM_SIZE), ["A", "B", "C"]);
        assert_eq!(start.crew(5), ["A", "B", "C", "D"]);
        assert_eq!(start.crew(MOST_TEAM_SIZE), ["A", "B", "C", "D"], "no more than the plan has");
        assert_eq!(start.crew_now(), ["A", "B", "C"], "at the setting's four");
    }

    #[test]
    fn a_plan_with_six_on_a_team_loads_without_overrun_and_plays_six() {
        let mut s = String::from("cl01.map\ncl01\nCL01.MIS\n7\n");
        for k in 0..7 {
            let (role, team, slot) = if k == 0 { ("avatar", 0, 0) } else if k < 6 { ("ai", 0, k) } else { ("ai", 1, 0) };
            s += &format!("\"TeamMember{k}\" \"Man{k}, A\" \"[ No Designation ]\" 4 chavezm.bmp Chavez.act {role} {team} {slot} 0 0 0 \n{MEMBER}\n");
        }
        s += "\"CL01.MIS\"\n\n2\n\n0\n1\n100 50 200 0\n\n1\n1\n1 2 3 0\n";
        let plan = parse(&s).unwrap();
        assert_eq!(plan.members.len(), 7, "every member the file counts, none past it");
        let teams = plan.team_plans(StartRule::Before);
        assert_eq!(teams.iter().map(|t| t.members.len()).collect::<Vec<_>>(), [6, 1]);
        let start = plan.start(StartRule::Before).unwrap();
        assert_eq!(start.mates.len(), 5, "the player's team plays all six");
        assert_eq!(start.spots(|_| None).len(), 6);
        assert_eq!(start.kits.len(), 6);
        // A plan of one team asks for a crew of the setting's size: six at six, four at the game's own
        assert_eq!(start.crew(MOST_TEAM_SIZE).len(), 5);
        assert_eq!(start.crew(TEAM_SIZE).len(), 3);
        // At the setting's four the plan's six still play and show: the plan's size wins over a smaller setting
        assert_eq!(team_size(), TEAM_SIZE);
        assert_eq!(size_for(&plan), 6);
        assert_eq!(start.crew_now().len(), 5, "all six enlist at the setting's four");
        assert_eq!(start.men(), 7);
        let small = Plan { members: plan.members[5..].to_vec(), ..plan.clone() };
        assert_eq!(size_for(&small), TEAM_SIZE, "a smaller plan plays at the setting's size");
    }

}
