//! The characters standing in the level: where they are, how they are posed for hit
//! detection, and the models they wear: the team members' one, and the kits' own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::actor::{self, Actor};
use crate::collision::CollisionWorld;
use crate::combat::{self, Health, NpcState, Placement};
use crate::crp::{self, Crp, Skin};
use crate::mission::Stance;
use crate::motion::{self, Motion};
use crate::skeleton::{self, Skeleton};
use crate::util::find_file;

type V3 = [f32; 3];

/// How a character walks somewhere: creeping, walking or running
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gait {
    Creep,
    #[default]
    Walk,
    Run,
}

/// A character in the level
#[derive(Clone)]
pub struct Npc {
    /// What its upper body does with its radio, for drawing only (`Sim::radio_motions`)
    pub radio_arm: Option<RadioArm>,
    pub health: Health,
    /// The model's origin in map space
    pub pos: V3,
    /// Where its feet are
    pub floor: f32,
    /// Degrees about the vertical axis
    pub yaw: f32,
    pub scale: V3,
    /// How far its eyes are under a standing man's now (`collision::Params::step_eye`); 0 without the rule
    pub eye_drop: f32,
    /// The fire team a hunt's terrorist started in (`hunt_spawn`); none otherwise
    pub fire_team: Option<usize>,
    /// For such a man, whether he started in plain sight and how far from the zones (`hunt_spawn::Spawn`)
    pub start_sight: Option<(bool, f32)>,
    /// Staggers each character's idle animation and blinking, so they do not all move as one
    pub stagger: f32,
    /// Which of `Characters::bodies` it wears, or the team members' model
    pub body: Option<usize>,
    /// How it waits, as a mission's characters do, or else idling as `Characters::idle`
    pub stance: Option<Stance>,
    /// Which of `Characters::weapons` is in its hands
    pub weapon: Option<usize>,
    /// Aiming at a player, which it stands (or kneels) to do, and when it last fired
    pub aiming: bool,
    pub last_shot: f32,
    /// When it began to aim, raising its weapon (see `terrorist::raise`)
    pub aim_since: f32,
    /// Walking somewhere, and how
    pub walking: bool,
    pub gait: Gait,
    /// The motion its legs play walking, where the pace rule has it (`Sim::terrorist_pace`); else the body's own walk
    pub legs: Option<&'static str>,
    /// What it knows and holds, as a terrorist: only the game's own copy keeps it
    pub mind: Option<super::terrorist::Mind>,
    /// Its name in the mission, which plans name it by
    pub name: String,
    /// How far through a reload it is, 0 to 1
    pub reload: Option<f32>,
    /// That reload is one shell into a shotgun
    pub reload_shell: bool,
    /// A terrorist's bullet or blast is what felled it, or in games made now nobody did (a fall, a car, its own
    /// hand): not the team's kill, for the casualty conditions
    pub felled_by_enemy: bool,
    /// Dead, its fall is over and it has been rested on the floor under it (see `rest_on_floor`)
    pub rested: bool,
    /// Placed from a terrorists' team, armed or not (a hostage's team is not one): its fall plays
    /// at the host's `Sim::death_fall_speed` (see `fall_rate`). Set where it is placed, so every
    /// copy of the game built from the same setup has it.
    pub terrorist: bool,
    /// How its fall is kept off the walls, as chosen when it fell (see `choose_fall`)
    pub fall: FallHold,
    /// The rooms it walks against, kept from move to move (`Sim::body_rooms`)
    pub walk_rooms: super::WalkRooms,
    /// The ladder it is on (a following hostage's), as a player's `ladder`
    pub ladder: Option<crate::ladder::OnLadder>,
    /// Killed off a ladder: how fast it is falling, till it lands
    pub drop: Option<f32>,
    /// Its fall from high, and the landing from it (`airfall`)
    pub plunge: super::airfall::Plunge,
    /// Its Stamina, as the difficulty leaves a terrorist's: none without an actor file
    pub stamina: Option<i32>,
    /// The body armor its kit puts on it (light all over without one); it counts only under
    /// `Sim::armour_damage`
    pub armor: crate::gfcm::BodyArmor,
    /// What its kit's armor, items and guns weigh, and what each frag grenade and flashbang it may throw does
    pub gear_load: u32,
    pub frag_weight: u32,
    pub flash_weight: u32,
    /// Its whole load while it slows it (`Sim::load_pace`), for the pace its motions are drawn at
    pub carried: Option<u32>,
    /// A corpse the mission lays out (a `KillSelf` plan): no terrorist scans it as a body
    pub removed: bool,
    /// A gesture it plays where it stands (a startle, a glance round) and when it began: it plays
    /// once through, over whatever else it does standing still (`Sim::heard_reaction`)
    pub gesture: Option<(&'static str, f32)>,
    /// A hostage a flash stunned (`Sim::hostage_flash`): stunned until this time. Terrorists keep
    /// their stun in their mind; a hostage has none.
    pub stunned_until: f32,
    /// A hostage a bullet dazed: dazed until this time, stunned after it (`Sim::bullet_stun`)
    pub dazed_until: f32,
    /// In a vehicle's seat (`Sim::cars`): he is held there and his brain does not run
    pub seated: bool,
    /// A hostage held captive, standing on its floor, holds its hands up (`idle::hands_up_arms`)
    pub hands_up: bool,
    /// On a client, which has no minds: the server says it has given up
    pub gave_up: bool,
    /// A hostage posed by `Sim::stock_ai_rest`: its chair's rest and arms, and its chest's yawn
    pub stock_pose: bool,
    /// The name of its team, for a team that starts inactive
    pub team_off: Option<String>,
    /// Its team is inactive and no plan step has woken it: not in the world yet, though a blast reaches it
    pub inactive: bool,
    /// A plan step woke its team: it is in play, with the slimmer body of a woken man
    pub woken: bool,
    /// The game time at which it was woken
    pub woken_at: f32,
    /// The vehicle its last walked step ran into, by its number, for its next think
    pub touched_vehicle: Option<usize>,
    /// The voice a terrorist shouts in, from its actor file and its mission. Set where it is
    /// placed; only what is heard goes by it.
    pub voice: crate::voice::TerroristVoice,
    /// Whether its mission's terrorists speak Russian, which voice its radio lines are in
    pub russian: bool,
    /// Electronics skill from its actor file (out of 100, unscaled by difficulty, default 50)
    pub electronics: f32,
    /// Demolitions skill the same way, and the kits of those two skills its kit file names: what its work on a mission
    /// object takes goes by them
    pub demolitions: f32,
    pub demolitions_kit: bool,
    pub electronics_kit: bool,
    /// The motions its uniform has it play (`equipment::MotionClass`): a hostage's own set for a
    /// hostage, the terrorists' for a terrorist. Set where it is placed.
    /// What a standing terrorist fidgets with (`Sim::idle_voices`)
    pub air: super::idle::Air,
    pub class: crate::equipment::MotionClass,
    /// The alertness its mission file gives it; a hostage who looks round goes by it
    pub alertness: crate::mission::Alertness,
    /// A hostage in a panic, as of its last walk
    pub panicking: bool,
    /// Whether it may be taken along (a hostage file's `Is escortable`); true without the line
    pub escortable: bool,
    /// A hostage's file's `Is terrorist threat`: whether terrorists may count it an enemy (`Sim::hostage_enemy`); not set
    /// without the line or the file
    pub terrorist_threat: bool,
    /// Terrorists may fire on this hostage whatever their team does: it has panicked long enough (`Sim::hostage_fright`)
    pub fair_game: bool,
    /// A hostage whose plan holds it captive (`ROE HostageCaptive`)
    pub held_by_plan: bool,
    /// A hostage's Self-control and the wounds that put it down, as the difficulty leaves them (`Sim::hostage_fright`)
    pub hostage_by_level: Option<(f32, u32)>,
    /// The cover point a panicking hostage runs to or waits at
    pub cover_point: Option<super::original_ai::CoverId>,
    /// A hostage's Sex line is FEMALE (its voice files' second letter) and its Self-control, the fifth number of its file:
    /// which of its lines it says when it joins a team or is left
    pub female: bool,
    pub hostage_self_control: f32,
    /// The mission marks it a primary objective (its `Is Primary Objective` line): an Escort team holding such a
    /// hostage answers the status call with esc2
    pub primary: bool,
    /// For the dev dumps only (nothing in the game reads them): the mission's start point it was
    /// placed from, and the feet it was put at
    pub mission_start: Option<V3>,
    pub placed_at: Option<V3>,
    /// How this man passes other men (`Sim::human_collision`)
    pub people: super::people::Man,
    /// What it keeps for its team's pace (`Sim::team_pace`)
    pub pace: super::pace::TeamPace,
    /// The places noted of him for the way up (`movement::Climb`), and whether he stands on water
    pub climb: super::movement::Climb,
    pub wading: bool,
    /// Its actor file's Stealth: how seldom grass and brush are heard as it wades through (`gear_noise`)
    pub stealth: f32,
    /// A terrorist's cigarette and flask (`Sim::idle_life`)
    pub habits: super::idle_habits::Habits,
}

impl Npc {
    /// What it carries: what its kit weighed as it was dressed, 3 for each full magazine it has left (the drawn
    /// gun's and the sidearm's not yet drawn) and each grenade it has left
    pub fn load(&self) -> u32 {
        let thrown = self.mind.as_ref().map_or(0, |m| {
            3 * (m.magazines + m.sidearm.map_or(0, |s| s.3)) + self.frag_weight * m.frags + self.flash_weight * m.flashes
        });
        self.gear_load + thrown
    }
}

impl Npc {
    /// How it is placed for a hit to pick its flinch or fall: resting in its stance unless it
    /// is aiming or walking
    pub fn posture(&self) -> crate::combat::Posture {
        crate::combat::Posture { stance: self.stance, resting: !self.aiming && !self.walking, dying: None }
    }

    /// Whether it is drawn, solid, seen, heard and run: every man but one of a team not yet woken
    pub fn in_play(&self) -> bool {
        !self.inactive
    }

    /// How wide its body is from its middle: a woken man is slimmer than one in play from the start
    pub fn radius(&self) -> f32 {
        if self.woken { super::people::WOKEN_RADIUS } else { super::sweep::RADIUS }
    }

    /// A terrorist that has given up (`terrorist::Spent::Surrendered`): no one but a player aims
    /// at it, and it counts as down
    pub fn surrendered(&self) -> bool {
        self.gave_up || self.mind.as_ref().is_some_and(|m| m.surrendered())
    }

    /// A terrorist still to be dealt with: neither down nor given up
    pub fn still_up(&self) -> bool {
        self.terrorist && self.health.hp > 0.0 && !self.surrendered()
    }
}

impl Npc {
    /// Whether the terrorists' pace rule (`Sim::terrorist_pace`) is for this man: a terrorist whose kit uses the terrorist motions and
    /// whose legs are whole
    pub fn is_paced(&self) -> bool {
        self.has_terrorist_motions() && self.health.leg_wounds == 0
    }

    /// Whether it is a terrorist whose kit uses the terrorist motions
    pub fn has_terrorist_motions(&self) -> bool {
        self.terrorist && matches!(self.class, crate::equipment::MotionClass::Terrorist | crate::equipment::MotionClass::Terrorist2)
    }
}

impl Default for Npc {
    fn default() -> Npc {
        Npc {
            fire_team: None, start_sight: None, habits: Default::default(),
            health: Health::new(), pos: [0.0; 3], floor: 0.0, yaw: 0.0, scale: [1.0; 3], eye_drop: 0.0, stagger: 0.0,
            body: None, stance: None, weapon: None, aiming: false, last_shot: f32::NEG_INFINITY, aim_since: 0.0, walking: false, gait: Gait::Walk, legs: None, mind: None,
            name: String::new(), reload: None, reload_shell: false, felled_by_enemy: false, rested: false, terrorist: false, fall: FallHold::Head, walk_rooms: super::WalkRooms::default(), ladder: None, drop: None, plunge: Default::default(), stamina: None,
            armor: crate::gfcm::BodyArmor::LIGHT, gear_load: 0, frag_weight: 0, flash_weight: 0, carried: None, removed: false, gesture: None, stunned_until: 0.0, dazed_until: 0.0, seated: false, hands_up: false, gave_up: false, stock_pose: false, team_off: None, inactive: false, panicking: false, woken: false, woken_at: 0.0, touched_vehicle: None, voice: crate::voice::TerroristVoice::Usual, russian: false,
            electronics: crate::actor::DEFAULT_SKILL, demolitions: crate::actor::DEFAULT_SKILL, demolitions_kit: false, electronics_kit: false, class: crate::equipment::MotionClass::Team, alertness: Default::default(), air: Default::default(), radio_arm: None, escortable: true, terrorist_threat: false, fair_game: false, held_by_plan: false, hostage_by_level: None, cover_point: None, female: false, hostage_self_control: crate::actor::DEFAULT_SKILL, primary: false,
            mission_start: None, placed_at: None, people: super::people::Man::default(), pace: Default::default(), stealth: crate::actor::DEFAULT_SKILL, climb: Default::default(), wading: false,
        }
    }
}

/// The arms a wounded man walks firing with
pub fn wounded_aim_arms(legs: &str, gait: Gait, hold: &str) -> Option<&'static str> {
    let set = match (legs, gait) {
        ("rmu_wrn", _) => 0,
        ("rmu_wwk1", _) => 1,
        ("rmu_wwk2", _) => 2,
        ("rmu_wbk2", Gait::Walk) => 3,
        ("rmu_wbk2", Gait::Run) => 4,
        _ => return None,
    };
    Some(WALKING_AIM_ARMS[set][aim_column(hold)?])
}

/// The column of `WALKING_AIM_ARMS` for a gun held so: a pistol, a long arm and a submachine gun have arms of their
/// own there; any other hold word is a submachine gun's
fn aim_column(hold: &str) -> Option<usize> {
    match hold.to_ascii_lowercase().as_str() {
        "compact" | "sniper" | "none" => None,
        "pistol" => Some(0),
        "long arm" => Some(2),
        _ => Some(1),
    }
}

/// The arms a terrorist walks firing with, by the way his legs take him and his gait. A hit leg shows in the name of the
/// legs he walks on, which is what a client is sent
pub fn walker_aim_arms(legs: &str, gait: Gait, hold: &str) -> Option<&'static str> {
    // A side step has no walking arms; backing shows in the legs' name, whatever else they are
    if legs.starts_with("tm") {
        return None;
    }
    let set = match (legs.contains("bk"), gait) {
        (false, Gait::Run) => 0,
        (false, Gait::Creep) => 1,
        (false, Gait::Walk) if legs.starts_with("rmu_wwk") => 2,
        (false, Gait::Walk) => 5,
        (true, Gait::Walk) => 3,
        (true, Gait::Run) => 4,
        (true, Gait::Creep) => return None,
    };
    Some(WALKING_AIM_ARMS[set][aim_column(hold)?])
}

/// The motions of the arms of one who walks firing: running, creeping, walking wounded, backing at a walk and at a run,
/// and walking, each for a pistol, a submachine gun and a long arm
const WALKING_AIM_ARMS: [[&str; 3]; 6] = [
    ["rmu_wk3_p9", "rmu_wk3_s9", "rmu_wk3_l9"],
    ["rmu_wk1_p9", "rmu_wk1_s9", "rmu_wk1_l9"],
    ["rmu_wwk1_p9", "rmu_wwk1_s9", "rmu_wwk1_l9"],
    ["rmu_wbk1_p9", "rmu_wbk1_s9", "rmu_wbk1_l9"],
    ["rmu_wbk2_p9", "rmu_wbk2_s9", "rmu_wbk2_l9"],
    ["rmu_wk2_p9", "rmu_wk2_s9", "rmu_wk2_l9"],
];

/// How many times as fast as its motion's own pace a dead character's fall plays: the setting
/// `speed` (`Sim::death_fall_speed`) for a terrorist, the motion's own pace for anyone else (a
/// hostage, an operative). Ours, a setting that is 1 (the original's pace) unless the host
/// changes it. Everything that follows the fall (the posed body, the weapon it drops, the pool
/// under it, the body settling) reads its clock through this, so all of them keep in step.
pub fn fall_rate(npc: &Npc, speed: f32) -> f32 {
    if npc.terrorist { speed } else { 1.0 }
}

/// Frames a second a motion played before the original's rate, ours: 30. Kept for recordings of
/// versions before 60, and for a bare speed given where a `FallClock` is wanted
pub const OLD_FALL_FPS: f32 = 30.0;

/// Frames a second a motion plays at in the original: one frame to each 0.03 s of game time
pub const FALL_FPS: f32 = 1.0 / 0.03;

/// What turns a fall's time into its motion's frames: the host's fall `speed` (`Sim::death_fall_speed`,
/// see `fall_rate`) and the frames a second a motion plays at, `FALL_FPS` as the original's (version
/// 60 and later, `recording::Rules::fall_pace`) or `OLD_FALL_FPS` before. A bare speed is a clock at the old rate
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallClock {
    pub speed: f32,
    pub fps: f32,
    /// `Sim::motion_clock`, for the motions a body plays besides a fall
    pub motion_clock: bool,
    /// `Sim::escort_follow`: a crouched hostage walks crouched
    pub crouched_hostages: bool,
    /// `Sim::yield_legs`: a terrorist who walks firing holds his gun by the arms of his gait and way
    pub walker_arms: bool,
    /// `Sim::gesture_arms`: a man who aims keeps his gun up through a gesture
    pub gesture_arms: bool,
}

impl From<f32> for FallClock {
    fn from(speed: f32) -> Self {
        FallClock { speed, fps: OLD_FALL_FPS, motion_clock: false, crouched_hostages: false, walker_arms: false, gesture_arms: false }
    }
}

/// The speeds a terrorist's fall may be set to (`Sim::death_fall_speed`), as the setting and the
/// server's flag write them
pub const DEATH_FALL_SPEEDS: [&str; 4] = ["1", "1.5", "2", "3"];

/// A skeleton and the skin that follows it
pub struct Rig {
    pub skeleton: Skeleton,
    pub skin: Skin,
}

/// A model a kit or a plan dresses a character in (each on its own skeleton, whose bones have the
/// team members' names, so it plays the same motions), and the textures an actor wears on it
pub struct Body {
    pub model: Crp,
    pub rig: Option<Rig>,
    /// The texture each part wears, the part's own or the actor's in its place, and the
    /// directory it is in
    pub textures: Vec<(PathBuf, String)>,
    /// The same body in less and less detail, as `Characters::bodies` has them (see `lod`)
    pub coarser: Vec<usize>,
    /// The model's file and the actor's, which make it this body
    key: (PathBuf, String),
}

/// The motions loaded for the work, by name
pub const WORK_MOTIONS: [&str; 15] = [
    "tau_pl", "2hand_loop", "h_w1_up", "h_w1_cr", "d_w1_up", "d_w1_cr", "rwtc_pr1", "rwtc_pr2", "gr_h_up", "gr_h_cr", "gr_rd_up", "gr_rd_cr", "tau_dr", "tac_dr", "tau_opn",
];

/// The motions of the radio at a man's ear, and after it
pub const RADIO_MOTIONS: [&str; 5] = ["rwro_ec", "rwro_eu", "rwro_pc", "rwro_pu", "rwtu_p16"];

/// What a man's upper body does with his radio: the motion, when it began, and whether he still
/// holds the key
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadioArm {
    pub motion: &'static str,
    pub since: f32,
    pub held: bool,
}

/// The models the characters wear, and the motions they play
pub struct Characters {
    /// The team members' model, which players and the characters without a body of their own wear
    pub model: Crp,
    /// Without a skeleton the model stays in its bind pose
    pub rig: Option<Rig>,
    pub bodies: Vec<Body>,
    /// The weapons characters carry: their files in `data/kit`, and what they say
    pub weapons: Vec<(String, crate::weapon::Weapon)>,
    /// By name: the idle motion, injury reactions and deaths
    pub motions: HashMap<String, Motion>,
    /// The name of the idle motion, which also stands in for any that is missing
    pub idle: String,
    /// The motions players' bodies play, for posing them to be shot at
    pub player: crate::body::PlayerMotions,
    /// Those terrorists play with each kind of arms their weapons give them, and which of
    /// them goes with each of `weapons`
    pub arm_sets: Vec<(super::terrorist::Arms, crate::body::PlayerMotions)>,
    pub weapon_arms: Vec<usize>,
    /// The body each player wears who is an operative of the mission's plan, by their slot: the
    /// plan's uniform with their actor's face (see `dress_operative`). The others wear `model`.
    pub worn: HashMap<usize, usize>,
}

/// The motions characters play besides idling: flinches from wounds and the falls they die with
pub const REACTION_MOTIONS: [&str; 66] = [
    "thwu_bf", "thwu_bl", "thwu_bb", "thwu_br", "thwu_la", "thwu_ra", "thwu_ll", "thwu_rl",
    "thdu_1", "thdu_2", "thdu_3", "thdu_4", "thdu_e1", "thdu_e2",
    "hw_fr_up2_g", "hw_lf_up2_g", "hw_bk_up2_g", "hw_bk_up2", "hw_rt_up2",
    "thiu_cf", "thiu_cl", "thiu_cb", "thiu_ab", "thiu_hf", "thiu_hb", "thiu_la", "thiu_ra", "thiu_ll", "thiu_rl",
    // From their stances: low, sitting, and resting in one
    "rhwc_bf", "rhwc_bl", "rhwc_bb", "rhwc_br", "thws_1",
    // The team's low flinches (`combat::stun_flinch`)
    "thwc_bf", "thwc_bl", "thwc_bb", "thwc_br",
    "thdc_1", "thdc_2", "thdc_e1", "thdc_e2", "hw_fr_cr2", "hw_lf_cr2", "hw_bk_cr2", "hw_rt_cr2", "thds_1", "thds_2",
    "rhd_cr1", "rhd_cr2", "rhd_ll1", "rhd_ll2", "rhd_vh3", "rhd_sl1", "thdh_1", "thdh_2",
    // Cramped, where a fall does not fit
    "thdu_c1", "thdu_c2", "thdc_c1", "thdc_c2",
    // Climbing a ladder, hand over hand, up and down
    "cl_up", "cl_dn",
    // Dead out of cowering
    "hhd_cw1", "hhd_cw2",
    // An operative stunned by a flash or a blast (`original_ai::OPERATIVE_STUN_MOTIONS`)
    "tmar_u", "tmar_c",
];

/// Getting on and off a ladder, and letting go of it. Apart from the list above, whose places a snapshot sends.
const LADDER_ENDS_MOTIONS: [&str; 5] = ["bg_cl_up", "bg_cl_dn", "ed_cl_up", "ed_cl_dn", "step_off"];

/// The standing and crouched room-clear look-around motions.
pub const CLEAR_LOOK_MOTIONS: [&str; 2] = ["tmib_1", "tmo_tw2"];

/// The motions of the ledge climb, one for each height of ledge (`ledge::Band`)
pub const LEDGE_MOTIONS: [&str; 5] = ["su_knee", "tmcl_9", "clam_low", "tmcl_15", "clam_hi"];

/// A motion from the game's data, by name
pub fn load_motion(name: &str) -> Option<Motion> {
    motion::read(&find_file(Path::new("data/motion"), name, "dam").or_else(|| { eprintln!("no motion named {name}"); None })?).ok()
}

/// Where the team members' faces are kept, which their actors put on a model's face patch
pub const FACES: &str = "data/texture/faces";

/// The file in `dir` that holds the texture a material names, whatever their case: for a
/// `.tga` material the `.tga`, else the game's own copy of it, `TGA<name>.rsb`; for any other
/// the `.rsb` of the same name, else a `TGA` one (the grey uniform's lens is `hrt_m_glass.BMP`
/// beside `TGAHRT_M_glass.rsb`)
pub fn texture_file(dir: &Path, material: &str) -> Option<PathBuf> {
    let t = Path::new(material);
    let stem = t.file_stem()?.to_string_lossy().to_string();
    let tga = format!("TGA{stem}");
    if t.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga")) {
        find_file(dir, &stem, "tga").or_else(|| find_file(dir, &tga, "rsb")).or_else(|| find_file(dir, &stem, "rsb"))
    } else {
        find_file(dir, &stem, "rsb").or_else(|| find_file(dir, &tga, "rsb"))
    }
}

/// Where a texture a model wears is: beside it, or else in another character's directory, as
/// an actor's sometimes are (the original finds textures by name wherever they are), or for
/// a team member's face, with the faces
pub fn texture_dir(beside: &Path, texture: &str) -> PathBuf {
    texture_dir_among(beside, by_name(crate::gamedata::list_every("data/character")), texture)
}

// The characters' directories in the order of their names, a mod's before the game's of the same
// name: neither hides the other, as a mod's holds only what the mod adds
fn by_name(mut folders: Vec<PathBuf>) -> Vec<PathBuf> {
    folders.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    folders
}

// As `texture_dir`, with the characters' directories
fn texture_dir_among(beside: &Path, others: Vec<PathBuf>, texture: &str) -> PathBuf {
    std::iter::once(beside.to_path_buf()).chain(others).chain([PathBuf::from(FACES)])
        .find(|d| texture_file(d, texture).is_some())
        .unwrap_or_else(|| beside.to_path_buf())
}

/// The texture each part of `model` wears with `actor` in it, as the original dresses a
/// character: the part's own, or the actor's in its place. A team member's
/// face goes on the face patch of the uniform it is for (`hrt_face`, `camo_head`, `des_head`,
/// `snow_head`); a terrorist's or hostage's eyes, lips, chest and hair on theirs. The arm patch
/// stays the uniform's own outside a multiplayer game. A texture the actor names that is in
/// no folder the textures are looked for in (`texture_dir`, from the model's folder `dir`) is
/// not put on: the part keeps the model's own, as the original does when it cannot load the
/// actor's (the airport's terrorists name TER_hz_v2_teyes.bmp, which the data lacks).
pub fn part_textures(model: &Crp, dir: &Path, actor: Option<&Actor>) -> Vec<String> {
    model.parts.iter().map(|p| {
        actor.and_then(|a| a.texture_for(&p.material))
            .filter(|t| texture_file(&texture_dir(dir, t), t).is_some())
            .unwrap_or(&p.material).to_string()
    }).collect()
}

/// A model and the skeleton beside it, skinned to it. None when the model cannot be read.
fn load_model(path: &Path) -> Option<(Crp, Option<Rig>)> {
    let model = match crp::read(path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("could not load {}: {e:#}", path.display());
            return None;
        }
    };
    let rig = (|| {
        let dir = path.parent()?;
        let stem = path.file_stem()?.to_string_lossy().to_string();
        let skeleton = skeleton::read(&find_file(dir, &stem, "skl").or_else(|| { eprintln!("no skeleton beside {}", path.display()); None })?).ok()?;
        let skin = model.skin(&skeleton).or_else(|| { eprintln!("{} does not match its skeleton", path.display()); None })?;
        Some(Rig { skeleton, skin })
    })();
    Some((model, rig))
}

impl Characters {
    /// Read the model, its skeleton and the motions from the game's data. None when the model
    /// cannot be read. `idle` names the motion characters idle with.
    pub fn load(model_path: &Path, idle: &str) -> Option<Characters> {
        let (model, rig) = load_model(model_path)?;
        println!("loaded {} ({} vertices, {} triangles)", model.name, model.vertices.len(),
            model.parts.iter().map(|p| p.triangles.len()).sum::<usize>());
        let mut motions = HashMap::new();
        let raises = super::terrorist::RAISE_MOTIONS;
        let gestures = super::original_ai::GESTURE_MOTIONS;
        let animations: Vec<&str> = super::original_ai::animation_motion_names().collect();
        for name in std::iter::once(idle).chain(REACTION_MOTIONS).chain(LADDER_ENDS_MOTIONS).chain(LEDGE_MOTIONS).chain(super::idle::motions()).chain(super::idle_life::motions()).chain(super::idle_habits::motions()).chain(super::hostage::MOTIONS).chain(super::terrorist::LEG_MOTIONS).chain(WALKING_AIM_ARMS.into_iter().flatten()).chain(raises).chain(gestures).chain(CLEAR_LOOK_MOTIONS).chain(super::airfall::FALL_MOTIONS).chain(WORK_MOTIONS).chain(RADIO_MOTIONS).chain(animations.iter().copied()) {
            if motions.contains_key(name) {
                continue;
            }
            if let Some(m) = load_motion(name) {
                motions.insert(name.to_string(), m);
            }
        }
        let player = crate::body::PlayerMotions::load(rig.as_ref().map(|r| &r.skeleton), |_, name| load_motion(name));
        Some(Characters { model, rig, bodies: Vec::new(), weapons: Vec::new(), motions, idle: idle.to_string(), player, arm_sets: Vec::new(), weapon_arms: Vec::new(), worn: HashMap::new() })
    }

    /// The body a model makes with an actor's textures on it, loaded the first time it is
    /// asked for. None when the model cannot be read.
    pub fn add_body(&mut self, model_path: &Path, actor: Option<&Actor>) -> Option<usize> {
        let key = (model_path.to_path_buf(), actor.map_or_else(String::new, |a| a.id.clone()));
        if let Some(i) = self.bodies.iter().position(|b| b.key == key) {
            return Some(i);
        }
        let (model, rig) = load_model(model_path)?;
        let dir = model_path.parent().unwrap_or(Path::new("."));
        let textures = part_textures(&model, dir, actor).into_iter().map(|t| (texture_dir(dir, &t), t)).collect();
        self.bodies.push(Body { model, rig, textures, coarser: Vec::new(), key });
        Some(self.bodies.len() - 1)
    }

    /// Give `body` its models of less detail, those of `paths` that can be read and posed, in their order. They have no
    /// skeleton of their own beside them: they are posed on `body`'s.
    pub fn add_coarser(&mut self, body: usize, paths: &[PathBuf], actor: Option<&Actor>) {
        let Some(skeleton) = self.bodies[body].rig.as_ref().filter(|_| self.bodies[body].coarser.is_empty()).map(|r| r.skeleton.clone()) else { return };
        for path in paths {
            let model = match crp::read(path) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("could not load {}: {e:#}", path.display());
                    continue;
                }
            };
            let Some(skin) = model.skin(&skeleton) else {
                eprintln!("{} does not match the skeleton of the finer model", path.display());
                continue;
            };
            let dir = path.parent().unwrap_or(Path::new("."));
            let textures = part_textures(&model, dir, actor).into_iter().map(|t| (texture_dir(dir, &t), t)).collect();
            let key = (path.clone(), actor.map_or_else(String::new, |a| a.id.clone()));
            self.bodies.push(Body { model, rig: Some(Rig { skeleton: skeleton.clone(), skin }), textures, coarser: Vec::new(), key });
            let coarser = self.bodies.len() - 1;
            self.bodies[body].coarser.push(coarser);
        }
    }

    /// The models of the body numbered `body`, the finest first
    pub fn models_of(&self, body: usize) -> impl Iterator<Item = &Crp> {
        let coarser = self.bodies.get(body).map_or(&[][..], |b| &b.coarser);
        std::iter::once(body).chain(coarser.iter().copied()).filter_map(|b| self.bodies.get(b)).map(|b| &b.model)
    }

    /// Dress the player in `slot` as the plan's operative `look`: their uniform with their face.
    /// Returns their actor, or None when the uniform is not in the game, so they keep `model`.
    pub fn dress_player(&mut self, slot: usize, look: &crate::plan::Look) -> Option<Actor> {
        let (model, actor) = dress_operative(look);
        let body = self.add_body(&model?, actor.as_ref())?;
        // A body that cannot be posed would stand in its bind pose
        self.bodies[body].rig.as_ref()?;
        let coarser: Vec<PathBuf> = look.models.iter().skip(1).filter_map(|m| crate::util::find_model(Path::new("data/character"), &look.uniform, m)).collect();
        self.add_coarser(body, &coarser, actor.as_ref());
        self.worn.insert(slot, body);
        actor
    }

    /// The body the player in `slot` wears, if the plan dresses them
    pub fn worn_by(&self, slot: usize) -> Option<&Body> {
        self.worn.get(&slot).and_then(|&b| self.bodies.get(b))
    }

    /// The weapon a file in `data/kit` describes, read the first time it is asked for
    pub fn add_weapon(&mut self, file: &str) -> Option<usize> {
        if let Some(i) = self.weapons.iter().position(|(f, _)| f.eq_ignore_ascii_case(file)) {
            return Some(i);
        }
        let path = find_file(Path::new("data/kit"), &Path::new(file).file_stem()?.to_string_lossy(), "wpn")?;
        match crate::weapon::read(&path) {
            Ok(w) => {
                let arms = super::terrorist::arms(&w);
                let set = self.arm_sets.iter().position(|(a, _)| *a == arms).unwrap_or_else(|| {
                    self.arm_sets.push((arms, self.load_arms(arms)));
                    self.arm_sets.len() - 1
                });
                self.weapons.push((file.to_string(), w));
                self.weapon_arms.push(set);
                Some(self.weapons.len() - 1)
            }
            Err(e) => {
                eprintln!("{e:#}");
                None
            }
        }
    }

    /// `add_weapon`, loaded with the round a kit names for it: an entry of its own beside the plain gun's
    pub fn add_weapon_loaded(&mut self, file: &str, round: Option<&str>) -> Option<usize> {
        let plain = self.add_weapon(file)?;
        let mut loaded = self.weapons[plain].1.clone();
        loaded.choose(round.unwrap_or(""));
        if loaded.chosen.is_none() {
            return Some(plain);
        }
        let same = |(f, w): &(String, crate::weapon::Weapon)| f.eq_ignore_ascii_case(file) && w.chosen == loaded.chosen;
        if let Some(at) = self.weapons.iter().position(same) {
            return Some(at);
        }
        self.weapons.push((file.to_string(), loaded));
        self.weapon_arms.push(self.weapon_arms[plain]);
        Some(self.weapons.len() - 1)
    }

    /// The players' motions with a terrorist's arms in place of theirs
    fn load_arms(&self, arms: super::terrorist::Arms) -> crate::body::PlayerMotions {
        let reload = arms.reload.unwrap_or(["", ""]);
        let skeleton = self.rig.as_ref().map(|r| &r.skeleton);
        let mut set = crate::body::PlayerMotions::load(skeleton, |slot, default| {
            let name = match slot {
                "idle" => arms.hold[0],
                "crouch_idle" => arms.hold[1],
                "fire" => arms.fire[0],
                "reload" | "reload_empty" => reload[0],
                "crouch_reload" | "crouch_reload_empty" => reload[1],
                _ => default,
            };
            (!name.is_empty()).then(|| load_motion(name)).flatten()
        });
        set.crouch_fire = load_motion(arms.fire[1]).map(|mut m| {
            if let Some(skel) = skeleton {
                skel.plant(&mut m, 0.0);
            }
            m
        });
        set
    }

    /// The motions a character's body plays: its weapon's arms, else the players'
    pub fn arms_of(&self, npc: &Npc) -> &crate::body::PlayerMotions {
        npc.weapon.and_then(|w| self.weapon_arms.get(w)).and_then(|&k| self.arm_sets.get(k)).map_or(&self.player, |(_, m)| m)
    }

    /// Seconds a character's reload takes with a weapon, standing or kneeling: its motion's
    /// length
    pub fn reload_seconds(&self, weapon: Option<usize>, kneeling: bool) -> Option<f32> {
        let m = weapon.and_then(|w| self.weapon_arms.get(w)).and_then(|&k| self.arm_sets.get(k))?.1.reload(crate::sim::movement::Reloading { progress: 0.0, empty: false, own_pace: false, shell: false }, kneeling)?;
        Some(m.frames.max(1) as f32 / 30.0)
    }

    /// Where a dead character's weapon lies in a game by the rules before `Sim::rainbow_deaths`, as a matrix in its model's
    /// space, once it has dropped it: `DROP_AFTER` into its fall (at its pace, `fall_rate` with `falls`), flat on its
    /// side on the floor under where its hand (bone `hand`, the weapon `off` it) was then,
    /// pointing as it pointed. None while it still holds it.
    pub fn dropped_weapon(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, hand: usize, off: &skeleton::Transform) -> Option<[f32; 16]> {
        let NpcState::Dead { start, .. } = npc.health.state else { return None };
        let falls = falls.into();
        let dropped = start + fall_after(npc, DROP_AFTER * falls.fps, falls);
        if now < dropped {
            return None;
        }
        let bones = self.bones(npc, dropped, falls, 0.0)?;
        let b = bones.get(hand)?;
        let at = [0, 1, 2].map(|k| b.pos[k] + motion::quat_rotate(b.rot, off.pos)[k]);
        // The weapon's barrel runs along its model's -y, as its muzzle shows
        let barrel = motion::quat_rotate(b.rot, [0.0, -1.0, 0.0]);
        let len = (barrel[0] * barrel[0] + barrel[2] * barrel[2]).sqrt();
        let flat = if len > 1e-3 { [barrel[0] / len, 0.0, barrel[2] / len] } else { [0.0, 0.0, 1.0] };
        // Its side down: its x up, its y back along the barrel, and z across
        let (x, y) = ([0.0, 1.0, 0.0], [-flat[0], 0.0, -flat[2]]);
        let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        Some([x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, at[0], LIE, at[2], 1.0])
    }

    /// The model a character wears and its rig
    pub fn body(&self, npc: &Npc) -> (&Crp, Option<&Rig>) {
        match npc.body.and_then(|b| self.bodies.get(b)) {
            Some(b) => (&b.model, b.rig.as_ref()),
            None => (&self.model, self.rig.as_ref()),
        }
    }

    /// How many frames a motion lasts, None if it is not loaded
    pub fn frames_of(&self, motion: &str) -> Option<f32> {
        self.motions.get(motion).map(|m| m.frames as f32)
    }

    /// How many frames a motion lasts, one if it is not loaded
    pub fn frames(&self, motion: &str) -> f32 {
        self.motions.get(motion).map_or(1, |m| m.frames) as f32
    }

    /// Where a character stands, for shots and blasts
    pub fn placement(&self, npc: &Npc) -> Placement {
        Placement {
            pos: [npc.pos[0], if self.body(npc).1.is_some() { npc.floor } else { npc.pos[1] }, npc.pos[2]],
            yaw_deg: npc.yaw,
            scale: npc.scale,
        }
    }

    /// The frame an idle character is on at `now`
    pub fn idle_frame(npc: &Npc, now: f32) -> f32 {
        now * 30.0 + npc.stagger * 9.0
    }

    /// The model's vertices posed for what the character is doing: waiting in its stance,
    /// idling at `idle_frame` without one, reacting to a hit or dead, a terrorist's fall at the
    /// speed `falls` (`Sim::death_fall_speed`, see `fall_rate`). Empty when there is no
    /// skeleton to pose it with.
    pub fn pose(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, idle_frame: f32) -> Vec<V3> {
        let (model, Some(rig)) = self.body(npc) else { return Vec::new() };
        match self.bones(npc, now, falls.into(), idle_frame) {
            Some(bones) => rig.skin.apply(&bones),
            None => model.vertices.clone(),
        }
    }

    /// The skeleton posed as `pose` poses the model, in the model's space. None without a
    /// skeleton, or a motion to play.
    pub fn bones(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, idle_frame: f32) -> Option<Vec<skeleton::Transform>> {
        self.bones_with_arms(npc, now, falls, idle_frame, None)
    }

    /// As `bones_with_arms`, as he is drawn: his radio's motion over his upper body too
    pub fn drawn_bones(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, idle_frame: f32, arms: Option<(&str, f32)>) -> Option<Vec<skeleton::Transform>> {
        let upper = npc.radio_arm.map(|r| (r.motion, (now - r.since) * 30.0));
        self.posed_over(npc, now, falls.into(), idle_frame, arms, upper)
    }

    /// As `bones`, with the arms playing `arms` (a motion and its frame) over whatever the rest does:
    /// for drawing a man at work
    pub fn bones_with_arms(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, idle_frame: f32, arms: Option<(&str, f32)>) -> Option<Vec<skeleton::Transform>> {
        self.posed_over(npc, now, falls.into(), idle_frame, arms, None)
    }

    /// The pose of `bones_with_arms`, with `upper` (a motion and its frame) over the upper body
    fn posed_over(&self, npc: &Npc, now: f32, falls: FallClock, idle_frame: f32, arms: Option<(&str, f32)>, upper: Option<(&str, f32)>) -> Option<Vec<skeleton::Transform>> {
        let skeleton = &self.body(npc).1?.skeleton;
        let standing = matches!(npc.health.state, NpcState::Idle);
        // A gesture playing where it stands, once through, over its aim or its wait
        let gesture = npc.gesture.and_then(|(m, start)| {
            let motion = self.motions.get(m)?;
            let frame = (now - start) * 30.0;
            (standing && !npc.walking && frame >= 0.0 && frame < motion.frames as f32).then_some((motion, frame))
        });
        // On a ladder, the men's climbing motion at the frame its feet's height gives
        let climb = npc.ladder.filter(|_| !npc.health.is_dead()).and_then(|on| {
            let (name, frame) = crate::ladder::pose_of(on, now, falls.motion_clock)?;
            let motion = self.motions.get(name)?;
            let frames = motion.frames.max(1) as f32;
            Some((motion, frame.map_or_else(|| crate::ladder::climb_frame(npc.floor, on.going_up, frames), |f| f.min(frames - 1.0))))
        });
        // In a fall from high, or landing from one (`airfall`): the air's motion runs round
        let fall = npc.plunge.motion(now, falls.motion_clock).filter(|_| !npc.health.is_dead()).and_then(|(name, frame)| {
            let motion = self.motions.get(name)?;
            Some((motion, frame % motion.frames.max(1) as f32))
        });
        let (root, rots) = if let Some((motion, frame)) = fall.or(climb) {
            let (root, rots) = motion.sample(frame);
            ([0.0, root[1], 0.0], rots)
        } else if let Some((motion, frame)) = gesture {
            let (root, mut rots) = motion.sample(frame);
            let climbing = npc.gesture.is_some_and(|(m, _)| LEDGE_MOTIONS.contains(&m));
            if falls.gesture_arms && npc.aiming && npc.reload.is_none() && !climbing && let Some((_, up)) = self.gun_up(npc, skeleton, now) {
                crate::body::take_arms(skeleton, &mut rots, &up);
            }
            ([0.0, root[1], 0.0], rots)
        } else if npc.walking && standing && npc.class == crate::equipment::MotionClass::Hostage {
            self.hostage_walking_pose(npc, now, crate::motion::pose_rate(falls.motion_clock), falls.crouched_hostages)?
        } else if npc.walking && standing {
            let (root, mut rots) = self.walking_pose(npc, skeleton, now, crate::motion::pose_rate(falls.motion_clock))?;
            if falls.walker_arms && npc.aiming && npc.has_terrorist_motions() {
                let gun = npc.weapon.and_then(|w| self.weapons.get(w)).map(|(_, w)| w.hold.as_str());
                let name = npc.legs.zip(gun).and_then(|(legs, hold)| walker_aim_arms(legs, npc.gait, hold));
                if let Some(m) = name.and_then(|n| self.motions.get(n)) {
                    let slow = npc.carried.map_or(1.0, |load| crate::sim::movement::slowdown(Some(load), npc.health.wounds));
                    crate::body::play_arms(skeleton, &mut rots, m, (now / super::terrorist::MOTION_FRAME_TIME * super::ANIM_PACE * slow * npc.pace.share()) % m.frames.max(1) as f32);
                }
            }
            (root, rots)
        } else if npc.aiming && standing {
            self.aiming_pose(npc, skeleton, now, idle_frame)?
        } else {
            self.waiting_pose(npc, now, falls, idle_frame)?
        };
        let mut rots = rots;
        // A shell into a shotgun goes on the arms, whatever the rest does
        if let Some((t, motion)) = npc.reload.filter(|_| npc.reload_shell && !npc.health.is_dead()).zip(self.arms_of(npc).reload_shell.as_ref()) {
            crate::body::play_shell(skeleton, &mut rots, motion, t);
        }
        if let Some((motion, frame)) = arms.and_then(|(name, frame)| Some((self.motions.get(name)?, frame))) {
            crate::body::play_arms(skeleton, &mut rots, motion, frame);
        }
        if let Some((motion, frame)) = upper.and_then(|(name, frame)| Some((self.motions.get(name)?, frame))) {
            crate::body::play_upper(skeleton, &mut rots, motion, frame);
        }
        Some(skeleton.pose_turned(root, &rots, &self.limb_turns(npc, skeleton, now, falls)))
    }

    /// The turns a dead body's fitted fall (`FallHold::Ease`) has laid over its joints at `now`, as
    /// `(bone, turn)`: how much of each has come in is `limb_blend` of the frame the fall was on
    /// one tick before, for the turns are laid on after a tick's pose is found and show from the
    /// next. They hold, whole, once the fall is over.
    fn limb_turns(&self, npc: &Npc, skeleton: &Skeleton, now: f32, falls: FallClock) -> Vec<(usize, [f32; 4])> {
        let (NpcState::Dead { motion, start }, FallHold::Ease { turns, .. }) = (npc.health.state, npc.fall) else { return Vec::new() };
        if turns == NO_TURNS {
            return Vec::new();
        }
        let before = fall_frame(npc, now - super::TICK, start, falls);
        let t = if before < 0.0 { 0.0 } else { limb_blend(before, self.frames(motion)) };
        LIMB_JOINTS.iter().zip(turns)
            .filter_map(|(joint, q)| Some((skeleton.bones.iter().position(|b| b.name == *joint)?, blend_turn(q, t))))
            .collect()
    }

    /// The gun up as a player's is when they fire, still between shots
    fn gun_up(&self, npc: &Npc, skeleton: &Skeleton, now: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        let firing = now - npc.last_shot < 0.15;
        let doing = crate::body::Doing {
            movement: crate::sim::movement::Movement::Fire,
            frame: 0.0, crouched: super::terrorist::kneels(npc.stance), limp: false, reloading: None, firing: true, flinch: None, peek: None,
            hip_turn: 0.0, changing: None, shuffle: None, clock: if firing { now } else { 0.0 }, launcher: false, throw: None,
        };
        let pose = crate::body::pose(self.arms_of(npc), skeleton, &doing)?;
        Some(([0.0, pose.root[1], 0.0], pose.rotations))
    }

    /// Aiming, the gun up as a player's is when they fire, still between shots; first raising
    /// it (see `terrorist::raise`), standing up with it or easing into aiming from waiting
    fn aiming_pose(&self, npc: &Npc, skeleton: &Skeleton, now: f32, idle_frame: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        let kneeling = super::terrorist::kneels(npc.stance);
        let arms = self.arms_of(npc);
        // Reloading, its weapon's reload plays through, whole
        let reload = npc.reload.filter(|_| !npc.reload_shell).and_then(|t| Some((t, arms.reload(crate::sim::movement::Reloading { progress: t, empty: false, own_pace: false, shell: false }, kneeling)?)));
        if let Some((t, m)) = reload {
            let (root, rots) = m.sample(t.clamp(0.0, 1.0) * (m.frames.max(1) - 1) as f32);
            return Some(([0.0, root[1], 0.0], rots));
        }
        let up = self.gun_up(npc, skeleton, now)?;
        let (motion, seconds) = super::terrorist::raise(npc.stance, |m| self.frames(m));
        let t = now - npc.aim_since;
        if t >= seconds {
            return Some(up);
        }
        match motion.and_then(|m| self.motions.get(m)) {
            Some(m) => {
                let (root, rots) = m.sample((t * 30.0).min(m.frames.max(1) as f32 - 1.0));
                Some(([0.0, root[1], 0.0], rots))
            }
            None => {
                let (mut root, mut rots) = self.waiting_pose(npc, now, FallClock::from(1.0), idle_frame)?;
                let w = t / seconds;
                for (q, a) in rots.iter_mut().zip(&up.1) {
                    *q = motion::slerp(*q, *a, w);
                }
                root[1] += (up.0[1] - root[1]) * w;
                Some(([0.0, root[1], 0.0], rots))
            }
        }
    }

    /// Walking or running as a player does, its weapon up if it is alert; creeping is a walk at
    /// half its pace
    fn walking_pose(&self, npc: &Npc, skeleton: &Skeleton, now: f32, fps: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        use crate::sim::movement::Movement;
        let (movement, pace) = match npc.gait {
            Gait::Creep => (Movement::Walk, 0.5),
            Gait::Walk => (Movement::Walk, 1.0),
            Gait::Run => (Movement::Run, 1.0),
        };
        // The motion loops, at the pace players' play at
        let arms = self.arms_of(npc);
        let frames = arms.get(movement, false, false).map_or(1, |m| m.frames.max(1)) as f32;
        // The whole motion runs slower for a load
        // and for a team's pace that holds him
        let pace = pace * npc.pace.share() * npc.carried.map_or(1.0, |load| crate::sim::movement::slowdown(Some(load), npc.health.wounds));
        let doing = crate::body::Doing {
            movement,
            frame: (now * fps * super::ANIM_PACE * pace) % frames, crouched: false, limp: false, reloading: None, firing: npc.aiming, flinch: None, peek: None,
            hip_turn: 0.0, changing: None, shuffle: None, clock: 0.0, launcher: false, throw: None,
        };
        let pose = crate::body::pose(arms, skeleton, &doing)?;
        let (mut root, mut rotations) = (pose.root[1], pose.rotations);
        // Under the pace rule the legs play the motion of the walk's pace (`Npc::legs`), the arms keeping their hold
        if let Some(m) = npc.legs.and_then(|n| self.motions.get(n)) {
            let slow = npc.carried.map_or(1.0, |load| crate::sim::movement::slowdown(Some(load), npc.health.wounds));
            let (legs_root, legs) = m.sample((now / super::terrorist::MOTION_FRAME_TIME * super::ANIM_PACE * slow * npc.pace.share()) % m.frames.max(1) as f32);
            for b in skeleton.bones.iter().filter(|b| !crate::body::is_upper_body(&b.name)) {
                if let (Some(r), Some(l)) = (rotations.get_mut(b.anim_index), legs.get(b.anim_index)) {
                    *r = *l;
                }
            }
            root = legs_root[1];
        }
        // A wounded man firing on the move holds the gun by his gait's own firing motion, which loops at its own length
        let gun = npc.weapon.and_then(|w| self.weapons.get(w)).map(|(_, w)| w.hold.as_str());
        if let Some(m) = npc.legs.filter(|_| npc.aiming).zip(gun).and_then(|(legs, hold)| wounded_aim_arms(legs, npc.gait, hold)).and_then(|n| self.motions.get(n)) {
            let slow = npc.carried.map_or(1.0, |load| crate::sim::movement::slowdown(Some(load), npc.health.wounds));
            crate::body::play_arms(skeleton, &mut rotations, m, (now / super::terrorist::MOTION_FRAME_TIME * super::ANIM_PACE * slow * npc.pace.share()) % m.frames.max(1) as f32);
        }
        Some(([0.0, root, 0.0], rotations))
    }

    /// A hostage walking: its legs' motion (the terrorists' column, the wounded set after a leg
    /// is hit) over the whole body, and no gun's carry over it, for it holds none.
    /// The motion loops at the pace players' play at, creeping at half of it, and slows with
    /// the wounds as every body's playback does.
    fn hostage_walking_pose(&self, npc: &Npc, now: f32, fps: f32, crouches: bool) -> Option<(V3, Vec<[f32; 4]>)> {
        let motion = self.motions.get(super::hostage::legs(npc.gait, npc.health.leg_wounds, crouches && npc.stance == Some(crate::mission::Stance::Squat)))?;
        let pace = if npc.gait == Gait::Creep { 0.5 } else { 1.0 };
        let slow = crate::sim::movement::slowdown(npc.carried, npc.health.wounds);
        let mut frame = now * fps * super::ANIM_PACE * pace * slow * npc.pace.share();
        // A motion named for his legs (`Npc::legs`) plays at its own pace, as a terrorist's does
        let motion = match npc.legs.and_then(|n| self.motions.get(n)) {
            Some(own) => {
                frame = now / super::terrorist::MOTION_FRAME_TIME * super::ANIM_PACE * slow * npc.pace.share();
                own
            }
            None => motion,
        };
        let (root, mut rots) = motion.sample(frame % motion.frames.max(1) as f32);
        let raised = npc.stance.filter(|_| npc.hands_up).and_then(super::idle::hands_up_arms).and_then(|m| self.motions.get(m));
        if let (Some(arms), Some(rig)) = (raised, self.body(npc).1) {
            self.hold_arms(&rig.skeleton, &mut rots, arms, now);
        }
        Some(([0.0, root[1], 0.0], rots))
    }

    /// The arms of `arms` as they stand now, over `rots`
    fn hold_arms(&self, skeleton: &Skeleton, rots: &mut [[f32; 4]], arms: &motion::Motion, now: f32) {
        let (_, held) = arms.sample((now * 30.0) % arms.frames.max(1) as f32);
        for b in skeleton.bones.iter().filter(|b| crate::body::is_arm(&b.name)) {
            if let (Some(r), Some(h)) = (rots.get_mut(b.anim_index), held.get(b.anim_index)) {
                *r = *h;
            }
        }
    }

    /// What a character in `stance` waits through, a hostage's as `Sim::stock_ai_rest` has it (`Npc::stock_pose`)
    fn waits_in(&self, npc: &Npc, stance: crate::mission::Stance, now: f32) -> (super::idle::Playing<'static>, Option<(super::idle::Playing<'static>, f32)>) {
        let (seed, frames) = (npc.stagger.to_bits() as u64, |m: &str| self.frames(m));
        if npc.stock_pose {
            super::idle::at(stance, npc.class, npc.air, seed, now, frames)
        } else {
            super::idle::at_before(stance, npc.class, npc.air, seed, now, frames)
        }
    }

    /// Waiting in its stance or idling, reacting to a hit or dead (a terrorist's fall at the speed
    /// `falls`): where the root goes and how each bone turns
    fn waiting_pose(&self, npc: &Npc, now: f32, falls: FallClock, idle_frame: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        let playing = |motion, frame, looping| super::idle::Playing { motion, frame, looping };
        let (now_playing, from) = match (npc.health.state, npc.stance) {
            (NpcState::Idle, Some(stance)) => npc.habits.shown().map(|h| (playing(h.motion, h.frame, h.looping), h.from.map(|(m, f, l, w)| (playing(m, f, l), w)))).unwrap_or_else(|| self.waits_in(npc, stance, now)),
            (NpcState::Idle, None) => (playing(self.idle.as_str(), idle_frame, true), None),
            (NpcState::Reacting { motion, start }, _) => (playing(motion, (now - start) * crate::motion::pose_rate(falls.motion_clock), false), None),
            (NpcState::Dead { motion, start }, _) => (playing(motion, fall_frame(npc, now, start, falls), false), None),
        };
        let sample = |p: super::idle::Playing| {
            let mot = self.motions.get(p.motion).or_else(|| self.motions.get(self.idle.as_str()))?;
            let frames = mot.frames.max(1) as f32;
            let f = if p.looping { p.frame % frames } else { p.frame.min(frames - 1.0) };
            let (root, rots) = mot.sample(f);
            Some((root, rots, mot.keys[0].root))
        };
        let (mut root, mut rots, k0) = sample(now_playing)?;
        let hostage = npc.class == crate::equipment::MotionClass::Hostage;
        // The hostage's yawn moves its chest alone; the rest of it rests
        if hostage && now_playing.motion == super::idle::CHEST_FIDGET && matches!(npc.health.state, NpcState::Idle) {
            let (rest_root, mut rest, _) = sample(playing(super::idle::at(crate::mission::Stance::Stand, npc.class, npc.air, 0, 0.0, |m| self.frames(m)).0.motion, now * 30.0, true))?;
            if let Some((_, rig)) = Some(self.body(npc)).map(|b| (b.0, b.1)) {
                if let Some(b) = rig.and_then(|r| r.skeleton.bones.iter().find(|b| b.name == "Chest")) {
                    if let (Some(to), Some(from)) = (rest.get_mut(b.anim_index), rots.get(b.anim_index)) {
                        *to = *from;
                    }
                }
            }
            (root, rots) = (rest_root, rest);
        }
        // Waiting, one motion blends in from the one before
        if let Some((before, weight)) = from.and_then(|(b, w)| Some((sample(b)?, w))) {
            for (q, b) in rots.iter_mut().zip(&before.1) {
                *q = motion::slerp(*q, *b, weight);
            }
            root[1] += (before.0[1] - root[1]) * weight;
        }
        let waiting = matches!(npc.health.state, NpcState::Idle);
        // A still hostage holds its arms as the carry pick gives them, over its rest
        // A captive's raised hands lie over its fidgets too
        let raised = npc.stance.filter(|_| npc.hands_up).and_then(super::idle::hands_up_arms);
        if waiting && hostage && (now_playing.looping || raised.is_some()) {
            let arms = raised.or_else(|| npc.stance.filter(|&s| npc.stock_pose || s != crate::mission::Stance::SitInChair).and_then(super::idle::hostage_arms)).and_then(|m| self.motions.get(m));
            if let (Some(arms), Some(rig)) = (arms, self.body(npc).1) {
                self.hold_arms(&rig.skeleton, &mut rots, arms, now);
            }
        }
        // Hit and death motions carry the body along with them; waiting stays in place
        let (dx, dz) = if now_playing.looping || waiting { (0.0, 0.0) } else { (root[0] - k0[0], root[2] - k0[2]) };
        Some(([dx, root[1], dz], rots))
    }

    /// Where a character is aimed at: its head, the bone's own place, and its chest, half way between the head and the bone
    /// `Chest`, as it is posed now. None without a skeleton to pose
    pub fn aim_points(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>) -> Option<(V3, V3)> {
        let skeleton = &self.body(npc).1?.skeleton;
        let bones = self.bones(npc, now, falls, Self::idle_frame(npc, now))?;
        let place = self.placement(npc);
        let at = |name: &str| Some(place.to_world(bones.get(skeleton.bones.iter().position(|b| b.name == name)?)?.pos));
        let (head, chest) = (at("Head")?, at("Chest")?);
        Some((head, [0, 1, 2].map(|k| (head[k] + chest[k]) / 2.0)))
    }

    /// How a line from `origin` along the unit vector `dir` goes by the character as he is posed now: how far off the
    /// nearest vertex of his model is, and how far along the line. None without a model to pose
    pub fn passes(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, origin: V3, dir: V3) -> Option<(f32, f32)> {
        let place = self.placement(npc);
        self.pose(npc, now, falls, Self::idle_frame(npc, now)).iter().map(|&v| {
            let p = place.to_world(v);
            let along = (0..3).map(|k| (p[k] - origin[k]) * dir[k]).sum::<f32>().max(0.0);
            (crate::sim::dist3(p, [0, 1, 2].map(|k| origin[k] + dir[k] * along)), along)
        }).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// What `npc` is playing now, for a developer's report
    pub(crate) fn motion_label(&self, npc: &Npc, now: f32) -> String {
        if npc.ladder.is_some() {
            return "ladder".to_string();
        }
        if let NpcState::Reacting { motion, .. } = npc.health.state {
            return motion.to_string();
        }
        if npc.walking {
            return format!("walking {:?}", npc.gait);
        }
        if npc.reload.is_some() && npc.aiming {
            return "reload".to_string();
        }
        if npc.aiming {
            return "aim".to_string();
        }
        match npc.stance {
            Some(stance) => npc.habits.shown().map(|h| h.motion.to_string()).unwrap_or_else(|| self.waits_in(npc, stance, now).0.motion.to_string()),
            None => self.idle.clone(),
        }
    }

    /// The hit reaction or gesture that plays over the character's pose, if one does (`posed_over`)
    pub fn playing_over(npc: &Npc) -> Option<&'static str> {
        match npc.health.state {
            NpcState::Reacting { motion, .. } => Some(motion),
            NpcState::Idle if !npc.walking => npc.gesture.map(|g| g.0),
            _ => None,
        }
    }

    /// Where a shot from `origin` along the unit vector `dir` strikes the character, if it does
    pub fn raycast(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, origin: V3, dir: V3) -> Option<combat::Hit> {
        let (model, rig) = self.body(npc);
        let rig = rig?;
        let verts = self.pose(npc, now, falls, Self::idle_frame(npc, now));
        combat::raycast_character(model, &rig.skeleton, &rig.skin, &verts, &self.placement(npc), origin, dir)
    }

    /// As `raycast`, the first hit that `counts`, given his body (`clearance::body_of`) and the point
    /// struck: he is posed once for both
    pub(crate) fn raycast_where(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, origin: V3, dir: V3, mut counts: impl FnMut(&super::clearance::Body, V3) -> bool) -> Option<combat::Hit> {
        let (model, rig) = self.body(npc);
        let rig = rig?;
        let bones = self.bones(npc, now, falls.into(), Self::idle_frame(npc, now));
        let verts = bones.as_ref().map_or_else(|| model.vertices.clone(), |b| rig.skin.apply(b));
        let place = self.placement(npc);
        let feet = [npc.pos[0], npc.floor, npc.pos[2]];
        let body = bones.map(|b| super::clearance::body_of(&rig.skeleton, &b, &place, feet));
        combat::raycast_character_where(model, &rig.skeleton, &rig.skin, &verts, &place, origin, dir, |p| body.as_ref().is_none_or(|body| counts(body, p)))
    }

    /// How far along `dir` from `origin` the posed character's surface is struck, and the struck face's normal
    pub fn face(&self, npc: &Npc, now: f32, falls: impl Into<FallClock>, origin: V3, dir: V3) -> Option<(f32, V3)> {
        let (model, rig) = self.body(npc);
        rig?;
        let verts = self.pose(npc, now, falls, Self::idle_frame(npc, now));
        combat::raycast_face(model, &verts, &self.placement(npc), origin, dir)
    }
}

/// How far apart the members of a team stand, side by side across where it starts
const TEAM_SPACING: f32 = 70.0;

/// Seconds into its fall a character drops its weapon, and how high it lies, on its side
pub const DROP_AFTER: f32 = 0.3;
const LIE: f32 = 3.0;

/// The kit file and the actor file a member names in the game's data, if it has them
pub fn member_files(member: &crate::mission::Member) -> (Option<PathBuf>, Option<PathBuf>) {
    let file = |dir: &str, name: &str| {
        let name = Path::new(name);
        find_file(Path::new(dir), &name.file_stem()?.to_string_lossy(), &name.extension()?.to_string_lossy())
    };
    (file("data/kit", &member.kit), file("data/actor", &member.actor))
}

/// The kit a member wears, and their actor, if the game has them
pub fn dress(member: &crate::mission::Member) -> (crate::kit::Kit, Option<Actor>) {
    let (kit, actor) = member_files(member);
    let kit = kit.and_then(|k| crate::kit::read(&k).ok()).unwrap_or_default();
    let actor = actor.and_then(|a| actor::read(&a).ok());
    if kit.model.is_none() {
        eprintln!("{} wears the team members' model: no model for the kit {}", member.name, member.kit);
    }
    (kit, actor)
}

/// The uniform an operative of a plan wears, its most detailed model (the first of the plan's
/// list: the others are the same body in less detail, for afar), and their actor
pub fn dress_operative(look: &crate::plan::Look) -> (Option<PathBuf>, Option<Actor>) {
    let model = look.models.first().and_then(|m| crate::util::find_model(Path::new("data/character"), &look.uniform, m));
    // An operative's actor is a `.act`, a reserve's a `.rsv`
    let actor = crate::util::find_named(Path::new("data/actor"), &look.actor).and_then(|a| actor::read(&a).ok());
    if model.is_none() && !look.uniform.is_empty() {
        eprintln!("no model {:?} in {}: the team members' model instead", look.models.first(), look.uniform);
    }
    (model, actor)
}

/// Ours: how far above a walking-graph start's own height a floor still counts as the one it
/// stands on (`Setting::node_height_starts`)
pub const NODE_FLOOR_REACH: f32 = 10.0;

/// The floor a start at `p` stands on. A start a mission names carries a placeholder height, so it
/// takes the highest floor within 100 units above it. A walking-graph point (`node`, see
/// `Team::at_node`) is already at its floor's height, so it takes the floor within
/// `NODE_FLOOR_REACH` of it, which keeps a point under a table or a bunk from being lifted onto it.
pub fn start_floor(world: &CollisionWorld, p: V3, node: bool) -> f32 {
    let reach = if node { NODE_FLOOR_REACH } else { 100.0 };
    world.ground_at(p[0], p[2], p[1] + reach).unwrap_or(p[1])
}

/// How a game played alone starts a mission's terrorists (`start_terrorists`): the difficulty it is
/// played at, and the rules that shape where they start and how skilled they are, as the live
/// rules have them or a replay recorded them
#[derive(Clone, Debug, PartialEq)]
pub struct TerroristStarts {
    pub difficulty: crate::mission::Difficulty,
    /// `recording::Rules::difficulty_skills`
    pub scaled_skills: bool,
    /// `recording::Rules::node_height_starts`
    pub node_height_starts: bool,
    /// A hunt's spacing (`recording::Rules::spaced_starts`, `scaled_starts`)
    pub spacing: crate::mission::Spacing,
    /// A hunt's terrorists face away from the insertion zones (`recording::Rules::insertion_facing`)
    pub insertion_facing: bool,
    /// A hunt's terrorists keep out of the insertion zones' boxes (`recording::Rules::zone_box`)
    pub zone_box: bool,
    /// Our hunt settings
    pub hunt: crate::mission::HuntOptions,
    /// How many terrorists a hunt is asked for (`--terrorists`), else the game's count
    pub asked: Option<usize>,
    /// A hunt's terrorists run the rules of engagement drawn for their teams (`recording::Rules::hunt_roe`)
    pub hunt_roe: bool,
    /// A team's men start in file (`recording::Rules::file_starts`)
    pub file_starts: bool,
    /// A hunt's terrorists start in fire teams (`hunt_spawn`, the setting `hunt_teams`); `spacing`,
    /// `insertion_facing` and `zone_box` then shape nothing
    pub hunt_teams: bool,
    /// Those fire teams take the points nobody sees first (`recording::Rules::hunt_hidden`)
    pub hunt_hidden: bool,
}

impl TerroristStarts {
    /// A live game's alone at `difficulty`, a test card's `rules_off` turned off, our hunt
    /// settings off and the game's count of a hunt's terrorists
    pub fn live(difficulty: crate::mission::Difficulty, rules_off: &[String]) -> TerroristStarts {
        use crate::recording as r;
        TerroristStarts {
            difficulty,
            scaled_skills: r::live_difficulty_skills(rules_off),
            node_height_starts: r::live_node_height_starts(rules_off),
            spacing: crate::mission::Spacing::of(r::live_spaced_starts(rules_off), r::live_scaled_starts(rules_off)),
            insertion_facing: r::live_insertion_facing(rules_off),
            zone_box: r::live_zone_box(rules_off),
            hunt: Default::default(),
            asked: None,
            hunt_roe: r::live_hunt_roe(rules_off),
            file_starts: r::live_file_starts(rules_off),
            hunt_teams: false,
            hunt_hidden: false,
        }
    }
}

/// The mission `path`'s terrorists and hostages as a game played alone starts them, with their roles
/// in its rules: a hunt's random lines placed on `level`'s walking graph by `starts`' rules, all drawn from `seed`, then each stood at its place
/// (`place_terrorists`). `away_from` gives where the team starts, asked only for a safe distance.
/// A hunt whose starts cannot be placed has none, as the game has it.
#[allow(clippy::too_many_arguments)]
pub fn start_terrorists(path: &Path, level: &dyn crate::level::Level, seed: u64, starts: &TerroristStarts, away_from: impl FnOnce() -> Vec<[f32; 3]>, world: &CollisionWorld, characters: &mut Characters) -> anyhow::Result<(Vec<Npc>, Vec<crate::sim::rules::Role>)> {
    use crate::mission;
    let mut teams = mission::read(path)?;
    let setting = mission::Setting { difficulty: starts.difficulty, scaled_skills: starts.scaled_skills, node_height_starts: starts.node_height_starts, hunt_roe: starts.hunt_roe, file_starts: starts.file_starts, ..mission::setting(path) };
    if mission::kind_of(path).random_terrorists() {
        let insertions = if insertions_wanted(starts) { mission::layout(path).insertions } else { Vec::new() };
        let flags = if starts.zone_box { mission::room_flags(path) } else { Default::default() };
        place_hunt(&mut teams, level, seed, starts, away_from, &insertions, &flags, mission::kind_of(path).alone(), world);
    }
    let roles = crate::sim::rules::roles_of(&teams);
    let room_of = |p| crate::sim::room_with_floor(level, world, p);
    Ok((place_terrorists_in(&teams, seed, &setting, &room_of, world, characters), roles))
}

/// Whether placing a hunt's terrorists reads the mission's insertion zones
fn insertions_wanted(starts: &TerroristStarts) -> bool {
    starts.insertion_facing || starts.zone_box || starts.hunt_teams
}

/// A hunt's terrorists are the first of its roster's random lines, each started at a point of the level's walking
/// graph (its .sht), all drawn from `seed`. `insertions` are the mission's insertion zones and `flags` its
/// `RoomFlags`; `alone` for a Lone Wolf
#[allow(clippy::too_many_arguments)]
fn place_hunt(teams: &mut Vec<crate::mission::Team>, level: &dyn crate::level::Level, seed: u64, starts: &TerroristStarts, away_from: impl FnOnce() -> Vec<[f32; 3]>, insertions: &[crate::mission::Zone], flags: &std::collections::HashMap<u32, u32>, alone: bool, world: &CollisionWorld) {
    use crate::mission;
    let hunt = &starts.hunt;
    let count = starts.asked.unwrap_or(mission::HUNT_TERRORISTS).clamp(1, hunt.most());
    // Under `hunt_hidden` the team's places are looked from too, safe distance or none
    let hidden = starts.hunt_teams && starts.hunt_hidden;
    let away_from = if hunt.safe_metres > 0 || hidden { away_from() } else { Vec::new() };
    if hunt.safe_metres > 0 || hunt.uncapped {
        println!("hunt settings (ours): safe distance {} m from {} team places, uncapped {} (up to {})", hunt.safe_metres, away_from.len(), hunt.uncapped, hunt.most());
    }
    let zones: &[mission::Zone] = if starts.insertion_facing { insertions } else { &[] };
    let refused = (starts.zone_box && !insertions.is_empty()).then_some((insertions, flags));
    let placed = if starts.hunt_teams {
        let corners: Vec<([f32; 3], [f32; 3])> = insertions.iter().map(|z| (z.min, z.max)).collect();
        let seen = super::hunt_spawn::seen_from(world, &corners);
        let team_seen = super::hunt_spawn::seen_from_places(world, &away_from);
        mission::place_hunt_teams(teams, count, level, seed, hunt, &away_from, insertions, alone, &seen, hidden.then_some(&team_seen as &dyn Fn([f32; 3]) -> bool))
    } else {
        mission::place_hunt_with(teams, count, level, seed, hunt, &away_from, starts.spacing, zones, refused)
    };
    let placed = placed.unwrap_or_else(|e| {
        eprintln!("no terrorists can start: {e:#}");
        0
    });
    println!("hunting {placed} terrorists of {count} asked for");
}

/// A Terrorist Hunt on a level that has no mission file, a later game's: `roster`'s random lines placed as a
/// mission's hunt places them, with `insertion` the zone the team starts in
#[allow(clippy::too_many_arguments)]
pub fn start_later_hunt(roster: Vec<crate::mission::Team>, level: &dyn crate::level::Level, insertion: Option<&crate::mission::Zone>, seed: u64, starts: &TerroristStarts, away_from: impl FnOnce() -> Vec<[f32; 3]>, world: &CollisionWorld, characters: &mut Characters) -> (Vec<Npc>, Vec<crate::sim::rules::Role>) {
    let mut teams = roster;
    let setting = crate::mission::Setting { difficulty: starts.difficulty, scaled_skills: starts.scaled_skills, node_height_starts: starts.node_height_starts, hunt_roe: starts.hunt_roe, file_starts: starts.file_starts, ..Default::default() };
    place_hunt(&mut teams, level, seed, starts, away_from, insertion.map_or(&[], std::slice::from_ref), &Default::default(), false, world);
    let roles = crate::sim::rules::roles_of(&teams);
    let room_of = |p| crate::sim::room_with_floor(level, world, p);
    (place_terrorists_in(&teams, seed, &setting, &room_of, world, characters), roles)
}

/// Stand each of a mission's terrorists and hostages where their team starts: at one of its places, picked
/// with `seed`, facing its heading (256ths of a turn, 0 along +z, as examples/mission-headings.rs
/// finds), the members in file behind the place (`Setting::file_starts`, `place_terrorists_in`), else side by side where there is room. Each wears the model their kit names
/// with their actor's textures, which become `characters`' bodies, holds the kit's weapon, and
/// waits in their stance.
/// Armed terrorists see as far as the mission says, and patrol its zones. Hostages carry
/// nothing, so they only wait.
pub fn place_terrorists(teams: &[crate::mission::Team], seed: u64, setting: &crate::mission::Setting, world: &CollisionWorld, characters: &mut Characters) -> Vec<Npc> {
    place_terrorists_in(teams, seed, setting, &|_| None, world, characters)
}

/// `place_terrorists`, with `room_of` the room a spot is in: under `Setting::file_starts` one in another room than the
/// start's is passed over
pub fn place_terrorists_in(teams: &[crate::mission::Team], seed: u64, setting: &crate::mission::Setting, room_of: &dyn Fn(V3) -> Option<u32>, world: &CollisionWorld, characters: &mut Characters) -> Vec<Npc> {
    let sight = setting.sight;
    // Hostages pick their places apart, so terrorists start where they did before hostages
    let (mut rng, mut hostage_rng) = (seed | 1, seed.rotate_left(17) | 1);
    let mut npcs = Vec::new();
    for (team_index, team) in teams.iter().enumerate() {
        // A hunt's terrorist runs its team's drawn mode only under `Setting::hunt_roe`; without it, as every one
        // did before, the mode a plan naming none has
        let plan = if team.at_node && !setting.hunt_roe { crate::mission::Plan { mode: None, ..team.plan.clone() } } else { team.plan.clone() };
        let orders = std::rc::Rc::new(super::terrorist::Orders { plan, reactions: team.reactions.clone(), zones: setting.zones.clone(), objects: setting.objects.clone(), hunt: team.at_node, ..Default::default() });
        // A hunt's roster has no places of its own (see `mission::hunt`)
        if team.starts.is_empty() {
            continue;
        }
        let rng = if team.terrorists { &mut rng } else { &mut hostage_rng };
        let pick = (crate::util::next_rng(rng) >> 33) as usize % team.starts.len();
        let (at, heading) = team.starts[pick];
        let yaw = heading * 360.0 / 256.0;
        let (sin, cos) = yaw.to_radians().sin_cos();
        let n = team.members.len();
        // In file behind the place, as the player's teams stand, each on a spot of the same table. A hunt's men at
        // points of their own keep their places
        let file = (setting.file_starts && !team.at_node)
            .then(|| crate::plan::file_spots(at, heading as i32, &(0..n).collect::<Vec<_>>(), room_of));
        for (k, member) in team.members.iter().enumerate() {
            let node = team.at_node && setting.node_height_starts;
            let p = match &file {
                Some(spots) => spots[k],
                None => {
                    let across = (k as f32 - (n - 1) as f32 / 2.0) * TEAM_SPACING;
                    // Beside the place, unless a wall is there
                    let beside = [at[0] + cos * across, at[1], at[2] - sin * across];
                    let clear = |q: V3| world.wall_clearance(&crate::collision::Player::new([q[0], start_floor(world, q, node), q[2]])) >= 0.0;
                    if clear(beside) || !clear(at) { beside } else { at }
                }
            };
            let floor = start_floor(world, p, node);
            let (kit, actor) = dress(member);
            let body = kit.model.and_then(|m| characters.add_body(&m, actor.as_ref()));
            if let Some(b) = body {
                characters.add_coarser(b, &kit.coarser, actor.as_ref());
            }
            let [round, side_round] = &kit.rounds;
            let weapon = kit.weapon.as_ref().and_then(|(w, _)| characters.add_weapon_loaded(w, round.as_deref()));
            let guns = weapon.map_or(0, |w| characters.weapons[w].1.encumbrance)
                + kit.sidearm.as_ref().and_then(|(file, _)| characters.add_weapon_loaded(file, side_round.as_deref())).map_or(0, |w| characters.weapons[w].1.encumbrance);
            // Armed, they fight
            let mind = weapon.and_then(|w| {
                let (_, wpn) = &characters.weapons[w];
                let stats = actor.as_ref().map(|a| TerroristStats::of(a, setting.difficulty, setting.scaled_skills && team.terrorists));
                let (skill, self_control) = stats.map_or((0.5, 0.5), |s| (s.assault / 100.0, s.self_control / 100.0));
                let grenades = stats.map_or(crate::actor::DEFAULT_SKILL, |s| s.grenades) / 100.0;
                let magazines = kit.weapon.as_ref().map_or(1, |(_, n)| *n);
                let shotgun = wpn.reload_class == "shotgun";
                let sniper_gun = wpn.hold.eq_ignore_ascii_case("sniper");
                let mut mind = super::terrorist::Mind::new(member.alertness, skill, self_control, sight, wpn.gun?, wpn.magazine, magazines);
                if let Some((file, n)) = &kit.sidearm {
                    let side = characters.add_weapon_loaded(file, side_round.as_deref()).and_then(|s| Some((s, characters.weapons[s].1.gun?, characters.weapons[s].1.magazine)));
                    if let Some((s, gun, magazine)) = side {
                        mind = mind.with_sidearm(s, gun, magazine, *n);
                    }
                }
                mind.member = k;
                mind.shotgun = shotgun;
                // What a Snipe reads of him
                mind.sniper_gun = sniper_gun;
                mind.sniper_skill = actor.as_ref().map_or(crate::actor::DEFAULT_SKILL, |a| a.sniper);
                mind.grenades = grenades;
                // Its Aggression, which sets how long it holds after hearing a threat
                mind.aggression = stats.map_or(mind.aggression, |s| s.aggression);
                // What it carries to throw, and whether it can call on a radio
                (mind.frags, mind.flashes, mind.radio) = (kit.frags, kit.flashbangs, member.radio);
                mind.more.phone = member.phone;
                Some(mind.with_orders(team_index, orders.clone()))
            });
            let scale = actor.as_ref().map_or([1.0; 3], |a| a.scale);
            let mut npc = Npc {
                health: actor.as_ref().map_or_else(Health::new, |a| Health::with_limit(wound_limit(a.stamina, team.terrorists, setting.difficulty))),
                pos: p,
                floor,
                yaw,
                scale,
                stagger: npcs.len() as f32 * 0.73,
                fire_team: team.fire_team,
                start_sight: team.start_sight,
                body,
                stance: Some(member.stance),
                weapon,
                mind,
                name: member.name.clone(),
                terrorist: team.terrorists,
                stamina: actor.as_ref().map(|a| {
                    let read = a.stamina.round() as i32;
                    if team.terrorists { crate::gfcm::terrorist_skill(read, setting.difficulty) } else { read }
                }),
                armor: kit.armor,
                gear_load: guns + kit.weight,
                frag_weight: kit.frag_weight,
                flash_weight: kit.flash_weight,
                voice: crate::voice::TerroristVoice::of(actor.as_ref().is_some_and(|a| a.alternate_voice), setting.russian),
                russian: setting.russian,
                electronics: actor.as_ref().map_or(crate::actor::DEFAULT_SKILL, |a| a.electronics),
                demolitions: actor.as_ref().map_or(crate::actor::DEFAULT_SKILL, |a| a.demolitions),
                demolitions_kit: kit.demolitions_kit,
                electronics_kit: kit.electronics_kit,
                class: kit.motion,
                alertness: member.alertness,
                escortable: actor.as_ref().is_none_or(|a| a.escortable),
                terrorist_threat: actor.as_ref().is_some_and(|a| a.terrorist_threat),
                female: actor.as_ref().is_some_and(|a| a.sex == crate::actor::Sex::Female),
                stealth: actor.as_ref().map_or(crate::actor::DEFAULT_SKILL, |a| a.stealth),
                hostage_self_control: actor.as_ref().map_or(crate::actor::DEFAULT_SKILL, |a| a.self_control),
                held_by_plan: !team.terrorists && team.plan.mode == Some(HOSTAGE_CAPTIVE),
                hostage_by_level: (!team.terrorists).then(|| {
                    let by_level = |v: Option<f32>| super::hostage::skill(v.unwrap_or(crate::actor::DEFAULT_SKILL).round() as i32, setting.difficulty);
                    (by_level(actor.as_ref().map(|a| a.self_control)) as f32, crate::gfcm::wound_limit(by_level(actor.as_ref().map(|a| a.stamina)), false))
                }),
                primary: member.primary,
                team_off: (!team.active).then(|| team.name.clone()),
                ..Npc::default()
            };
            let feet_to_origin = -characters.body(&npc).0.bounds().0[1];
            npc.pos[1] = floor + feet_to_origin * scale[1];
            // A plan that has them take their own life (`KillSelf`) is how the data lays out its
            // corpses: they lie where they fell from the first moment
            if let Some(wound) = super::rules::kills_itself(team) {
                let (part, from) = wound_of(wound);
                let how = combat::Posture { stance: npc.stance, resting: false, dying: None };
                let motion = if wound.starts_with("Explosion") { combat::blast_death_motion(from, how) } else { combat::death_motion(part, from, npcs.len() as u32 * 10 + 1, how) };
                npc.health.hp = 0.0;
                npc.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                npc.mind = None;
                npc.removed = true;
            }
            step_off_walls(characters, world, &mut npc);
            npc.mission_start = Some(at);
            npc.placed_at = Some([npc.pos[0], npc.floor, npc.pos[2]]);
            npcs.push(npc);
        }
    }
    npcs
}

/// How far the posed body, and the gun it holds, reach into the walls round it: the deepest of
/// the points of the model (and of the gun's muzzle) that lie past a wall seen from the waist,
/// with the wall's normal, in map units. None when none does.
pub fn poke_into_walls(characters: &Characters, world: &CollisionWorld, npc: &Npc) -> Option<(f32, V3)> {
    let posed = characters.pose(npc, 0.0, 1.0, Characters::idle_frame(npc, 0.0));
    if posed.is_empty() {
        return None;
    }
    let place = characters.placement(npc);
    let mut points: Vec<V3> = posed.into_iter().map(|v| place.to_world(v)).collect();
    // The rifle held out in front, which the model does not carry
    if npc.weapon.is_some() {
        let f = place.forward();
        points.push([npc.pos[0] + f[0] * GUN_REACH, place.pos[1] + 110.0 * npc.scale[1], npc.pos[2] + f[2] * GUN_REACH]);
    }
    let waist = [npc.pos[0], place.pos[1] + 90.0 * npc.scale[1], npc.pos[2]];
    let mut worst: Option<(f32, V3)> = None;
    for p in points {
        let d = [p[0] - waist[0], p[1] - waist[1], p[2] - waist[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1.0 {
            continue;
        }
        let dir = [d[0] / len, d[1] / len, d[2] / len];
        if let Some(h) = world.raycast_hit(waist, dir, len) {
            let depth = len - h.dist;
            if depth > 0.5 && worst.is_none_or(|(w, _)| depth > w) {
                worst = Some((depth, h.normal));
            }
        }
    }
    worst
}

/// How far a body lying dead reaches through the walls round where it fell, with the wall's
/// normal: as `poke_into_walls`, every `stride`th point of the model, but looked for across the
/// floor at the height of the waist, as a wall stands between rooms. A body lies flat and
/// cannot follow the steps of a stair it falls on, which are not taken for walls.
pub fn corpse_through_walls(characters: &Characters, world: &CollisionWorld, npc: &Npc, stride: usize) -> Option<(f32, V3)> {
    let posed = characters.pose(npc, 0.0, 1.0, Characters::idle_frame(npc, 0.0));
    let points: Vec<V3> = posed.into_iter().step_by(stride.max(1)).collect();
    points_through_walls(world, &characters.placement(npc), npc, &points)
}

/// As `corpse_through_walls`, for points of the model already posed, placed by `place`
fn points_through_walls(world: &CollisionWorld, place: &Placement, npc: &Npc, points: &[V3]) -> Option<(f32, V3)> {
    let waist = [npc.pos[0], place.pos[1] + 90.0 * npc.scale[1], npc.pos[2]];
    let mut worst: Option<(f32, V3)> = None;
    for &v in points {
        let p = place.to_world(v);
        let (dx, dz) = (p[0] - waist[0], p[2] - waist[2]);
        let len = dx.hypot(dz);
        if len < 1.0 {
            continue;
        }
        if let Some(h) = world.raycast_hit(waist, [dx / len, 0.0, dz / len], len) {
            let depth = len - h.dist;
            if depth > 0.5 && worst.is_none_or(|(w, _)| depth > w) {
                worst = Some((depth, h.normal));
            }
        }
    }
    worst
}

/// Steps back from the walls a character's body or gun pokes through, until it clears them or
/// there is no better place within a few steps (the mission's places are the level's own and
/// sometimes put a body against a wall)
fn step_off_walls(characters: &Characters, world: &CollisionWorld, npc: &mut Npc) {
    step_off(world, npc, |n| poke_into_walls(characters, world, n));
}

/// Steps a character back along the normal of the wall `reach` finds it through, as
/// `step_off_walls` says
fn step_off(world: &CollisionWorld, npc: &mut Npc, reach: impl Fn(&Npc) -> Option<(f32, V3)>) {
    for _ in 0..6 {
        let Some((depth, n)) = reach(npc) else { return };
        let flat = n[0].hypot(n[2]);
        if flat < 0.3 {
            return;
        }
        let step = depth + 2.0;
        let (x, z) = (npc.pos[0] + n[0] / flat * step, npc.pos[2] + n[2] / flat * step);
        let Some(floor) = world.ground_at(x, z, npc.floor + 20.0) else { return };
        if (floor - npc.floor).abs() > 20.0 || world.wall_clearance(&crate::collision::Player::new([x, floor, z])) < 0.0 {
            return;
        }
        npc.pos = [x, npc.pos[1] + floor - npc.floor, z];
        npc.floor = floor;
    }
}

/// The falls a character standing dies with (see `combat::death_motion`)
pub const STANDING_FALLS: [&str; 21] = [
    "thiu_cf", "thiu_cl", "thiu_cb", "thiu_ab", "thiu_hf", "thiu_hb", "thiu_la", "thiu_ra", "thiu_ll", "thiu_rl",
    "hw_fr_up2_g", "hw_lf_up2_g", "hw_bk_up2_g", "hw_bk_up2", "hw_rt_up2", "thdu_1", "thdu_2", "thdu_3", "thdu_4", "thdu_e1", "thdu_e2",
];
/// The falls a character kneeling or crouched dies with
pub const LOW_FALLS: [&str; 8] = ["thdc_1", "thdc_2", "thdc_e1", "thdc_e2", "hw_fr_cr2", "hw_lf_cr2", "hw_bk_cr2", "hw_rt_cr2"];

/// How far a corpse's body may reach into a wall before it is laid down another way
pub const CORPSE_POKE: f32 = 5.0;
/// Turns tried, in order, for a corpse whose fall takes it through a wall
const CORPSE_TURNS: [f32; 16] = [0.0, 22.5, -22.5, 45.0, -45.0, 67.5, -67.5, 90.0, -90.0, 112.5, -112.5, 135.0, -135.0, 157.5, -157.5, 180.0];
/// How many bearings round the waist (every 2 degrees) a body's points and the walls are
/// looked at by
const BEARINGS: usize = 180;

/// The bearing, in steps of `360 / BEARINGS` degrees round from +x toward +z, of an offset
/// across the floor
fn bearing(dx: f32, dz: f32) -> usize {
    (dz.atan2(dx).to_degrees().rem_euclid(360.0) * BEARINGS as f32 / 360.0) as usize % BEARINGS
}

/// Of the points of a posed body (in the model's space, the waist over its origin), the farthest
/// across the floor at each bearing: the ones a ray from the waist meets a wall for
/// first. A body's 339 points come down to a few dozen.
pub(super) fn farthest_by_bearing(points: &[V3], scale: V3) -> Vec<V3> {
    let mut far: Vec<Option<(f32, V3)>> = vec![None; BEARINGS];
    for &p in points {
        let (x, z) = (p[0] * scale[0], p[2] * scale[2]);
        let r = x.hypot(z);
        if r < 1.0 {
            continue;
        }
        let b = bearing(x, z);
        if far[b].is_none_or(|(f, _)| r > f) {
            far[b] = Some((r, p));
        }
    }
    far.into_iter().flatten().map(|(_, p)| p).collect()
}

/// How far the walls are from `waist` across the floor at each bearing, up to `reach`
fn walls_round(world: &CollisionWorld, waist: V3, reach: f32) -> Vec<f32> {
    (0..BEARINGS).map(|b| {
        let a = (b as f32 * 360.0 / BEARINGS as f32).to_radians();
        world.raycast_hit(waist, [a.cos(), 0.0, a.sin()], reach).map_or(f32::INFINITY, |h| h.dist)
    }).collect()
}

/// How far the points, placed by `place`, reach past the walls that `walls` (see `walls_round`)
/// says are round the waist over the place: the nearer wall of the two bearings each lies between
fn reach_past(walls: &[f32], place: &Placement, points: &[V3]) -> f32 {
    let mut worst = 0.0f32;
    for &v in points {
        let p = place.to_world(v);
        let (dx, dz) = (p[0] - place.pos[0], p[2] - place.pos[2]);
        let r = dx.hypot(dz);
        if r < 1.0 {
            continue;
        }
        let b = bearing(dx, dz);
        let wall = walls[b].min(walls[(b + 1) % BEARINGS]);
        worst = worst.max(r - wall);
    }
    worst
}

/// Lays a character that has just been killed down clear of the walls. Its fall carries the
/// body along and leaves it lying flat, which in a narrow place (a stairwell) put the head and
/// body through a wall into the next room. When the fall it was given ends in a wall, another
/// fall of its stance, or the body turned a little more each time, that lies clear is taken;
/// with none, the one that reaches least into the walls, stepped off them. Each fall is posed
/// once, cut down to its farthest points by bearing, and tried turned against the walls round
/// the waist, found once: a few hundred rays in all, a few milliseconds at worst.
/// Ours, not the original's rule, and not part of play: the original holds the head off the
/// walls through the fall instead (`hold_off_walls`). Kept for a setting that may turn it on.
pub fn lay_down(characters: &Characters, world: &CollisionWorld, npc: &mut Npc) {
    let NpcState::Dead { motion, start } = npc.health.state else { return };
    // The body lying at the end of a fall, without the weapon it drops
    let lying = |m: &'static str, yaw: f32| {
        let mut body = Npc { pos: npc.pos, floor: npc.floor, yaw, scale: npc.scale, body: npc.body, stance: npc.stance, ..Npc::default() };
        body.health.state = NpcState::Dead { motion: m, start: LONG_DEAD };
        body
    };
    let posed = |m: &'static str| farthest_by_bearing(&characters.pose(&lying(m, 0.0), 0.0, 1.0, 0.0), npc.scale);
    let through = |points: &[V3], body: &Npc| points_through_walls(world, &characters.placement(body), body, points);
    let given = posed(motion);
    let given_depth = through(&given, &lying(motion, npc.yaw)).map_or(0.0, |(d, _)| d);
    if given.is_empty() || given_depth <= CORPSE_POKE {
        return;
    }
    // A cramped fall is only turned: swapping it for another of its stance left more through walls
    let falls: &[&'static str] = if STANDING_FALLS.contains(&motion) {
        &STANDING_FALLS
    } else if LOW_FALLS.contains(&motion) {
        &LOW_FALLS
    } else {
        &[]
    };
    // Each fall, posed once
    let mut tries: Vec<(&'static str, Vec<V3>)> = Vec::new();
    for &m in std::iter::once(&motion).chain(falls) {
        if tries.iter().all(|t| t.0 != m) {
            tries.push((m, if m == motion { given.clone() } else { posed(m) }));
        }
    }
    // The walls round the waist, as far as any fall reaches
    let place = characters.placement(&lying(motion, npc.yaw));
    let reach = tries.iter().flat_map(|t| &t.1).map(|p| (p[0] * npc.scale[0]).hypot(p[2] * npc.scale[2])).fold(0.0, f32::max) + 10.0;
    let walls = walls_round(world, [npc.pos[0], place.pos[1] + 90.0 * npc.scale[1], npc.pos[2]], reach);
    let mut best = (f32::INFINITY, 0, npc.yaw);
    'search: for turn in CORPSE_TURNS {
        for (k, (_, points)) in tries.iter().enumerate() {
            let yaw = npc.yaw + turn;
            let d = reach_past(&walls, &Placement { yaw_deg: yaw, ..place }, points);
            if d < best.0 {
                best = (d, k, yaw);
            }
            if d <= CORPSE_POKE {
                break 'search;
            }
        }
    }
    let (depth, k, yaw) = best;
    let (motion, points) = (tries[k].0, &tries[k].1);
    let mut body = lying(motion, yaw);
    if depth > CORPSE_POKE {
        step_off(world, &mut body, |b| through(points, b));
        // Nowhere clear: the fall it was given, unless this one reaches less far in
        if through(points, &body).map_or(0.0, |(d, _)| d) >= given_depth {
            return;
        }
    }
    (npc.pos, npc.floor, npc.yaw) = (body.pos, body.floor, yaw);
    npc.health.state = NpcState::Dead { motion, start };
}

/// Where a character walking a step of (`dx`, `dz`) from where it stands comes to: kept out of the
/// walls and the doors' leaves by the original's walking radius (`FALL_RADIUS`), sliding along them.
/// The original walks every person through its own walking test; ours is the players' body solver
/// (`CollisionWorld::step_body`), a known difference. Its height is left to the caller, who keeps it
/// on the floor as before.
pub fn walk_body(world: &CollisionWorld, npc: &Npc, d: [f32; 2], dt: f32) -> (V3, Option<usize>) {
    let mut body = crate::collision::Player { on_ground: true, ..crate::collision::Player::new([npc.pos[0], npc.floor, npc.pos[2]]) };
    let touched = world.step_body(&mut body, d, dt, npc.radius());
    (body.pos, touched)
}

/// How far a person keeps the walls off as they walk, across the floor, and a fall keeps its head
/// off them: the original's
pub const FALL_RADIUS: f32 = 36.25;
/// How far above the feet a wall still stands in a person's way as they walk: the original's
const FALL_HEIGHT: f32 = 158.0;
/// A fall's last frames, in which the walls no longer hold the head back
const FALL_HELD_TILL_END: f32 = 5.0;

/// The frame of its motion `npc`'s fall, begun at `start`, is on at `now`, at the host's fall
/// speed `falls` (see `fall_rate`): the one place a fall's time is turned into its motion's frames
pub fn fall_frame(npc: &Npc, now: f32, start: f32, falls: impl Into<FallClock>) -> f32 {
    let falls = falls.into();
    (now - start) * falls.fps * fall_rate(npc, falls.speed)
}

/// How long after it began `npc`'s fall reaches frame `frame` of its motion, at the host's fall
/// speed `falls`: `fall_frame` the other way round
pub fn fall_after(npc: &Npc, frame: f32, falls: impl Into<FallClock>) -> f32 {
    let falls = falls.into();
    frame / (falls.fps * fall_rate(npc, falls.speed))
}

/// How a fall is kept off the walls while it plays, as chosen when it began (`choose_fall`)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FallHold {
    /// Each tick the head is held off the walls and the body goes back with it
    #[default]
    Head,
    /// The fall fits but for a little: the body is eased back by what is `left` of that over the
    /// fall (x, the height of its feet, z), and the limbs that end over another floor than the
    /// hips are turned to it (`turns`, see `LimbTurns`)
    Ease { left: [f32; 3], turns: LimbTurns },
}

/// The turns a fitted fall lays over seven joints of the body, in the order of `LIMB_JOINTS`: the
/// full turn, in the model's frame, that each joint ends with (a unit quaternion x, y, z, w; the
/// identity for a joint left alone)
pub type LimbTurns = [[f32; 4]; 7];

/// No joint turned
pub const NO_TURNS: LimbTurns = [[0.0, 0.0, 0.0, 1.0]; 7];

/// The joints a fitted fall turns, each the parent of the bone it was fitted for: the chest for
/// the head, the upper legs for the feet, the upper arms for the elbows, the lower arms for the hands
pub const LIMB_JOINTS: [&str; 7] = ["Chest", "RightUpLeg", "LeftUpLeg", "RightUpArm", "LeftUpArm", "RightLowArm", "LeftLowArm"];

/// How much of its turns a fitted fall has laid on by `frame` of its `frames`: they come in over
/// the first two thirds of the fall, none for a fall of 15 frames or fewer
pub fn limb_blend(frame: f32, frames: f32) -> f32 {
    if frames <= 15.0 { 0.0 } else { ((frame + 1.0) / frames * 1.5).min(1.0) }
}

/// The turn a joint has when `t` of its full turn `q` is laid on: from none to `q` by a straight
/// blend of the four numbers (from the nearer of the two signs of none), kept a unit turn
pub fn blend_turn(q: [f32; 4], t: f32) -> [f32; 4] {
    let a = if q[3] < 0.0 { [0.0, 0.0, 0.0, -1.0] } else { [0.0, 0.0, 0.0, 1.0] };
    motion::normalize([a[0] + t * (q[0] - a[0]), a[1] + t * (q[1] - a[1]), a[2] + t * (q[2] - a[2]), a[3] + t * (q[3] - a[3])])
}

/// What the floor round a body is, for choosing how it falls
pub struct FallGround<'a> {
    pub world: &'a CollisionWorld,
    /// Whether a point is inside one of the level's rooms
    pub in_room: &'a dyn Fn(V3) -> bool,
    /// The names of the floor sections holding a point (the second), for a body whose feet are at
    /// the first (`map::Rooms::section_names`, or `Sim::fall_floor_names`)
    pub floor_names: &'a dyn Fn(V3, V3) -> Vec<String>,
    /// The walls' push on a move from the first point to the second (feet), for a body of the
    /// radius and height given (`WallPush`)
    pub push: WallPush<'a>,
    /// Whether the fit is walked as the original walks it: the head's walk ends where the fall
    /// leaves the head after the body is moved back by what the walls took from the hips, each
    /// walk is as tall as its bone stands over the feet plus one and a half times the bone's reach
    /// (`Crp::bone_reach`), and the body is raised or lowered until its hips lie that reach and a
    /// half over the floor under them. Else (older recordings) the hips' and the head's shortfalls
    /// are both taken in full, each walk is a standing person's height, and the height is left as
    /// it is.
    pub as_original: bool,
    /// Whether the whole choice runs (`Sim::rainbow_deaths`): the floor named a landing has its own fall, a fall that does
    /// not fit on a stair is tried a second time, a cramped fall is fitted as well, and a man who sat or rested falls as he is
    pub whole: bool,
    /// What the fit reads to probe the floor under each end bone as the original does (with
    /// `as_original`): None for the older floor probe
    pub rooms: Option<FallRooms<'a>>,
}

/// The rooms a fit looks for the floor under a bone in, as the original probes it
pub struct FallRooms<'a> {
    /// The room a point is in (at most one: its index in the level's `.sht`)
    pub rooms_at: &'a dyn Fn(V3) -> Vec<u32>,
    /// The room or rooms the body stands in (the floor under its feet is theirs)
    pub own: Vec<u32>,
    /// The height of the highest floor of room `room` below a point, over the point's x and z
    pub floor_in: &'a dyn Fn(u32, V3) -> Option<f32>,
    /// The body was in the air when it was killed: it is not raised or lowered to the floor
    pub airborne: bool,
    /// How high the feet stand, where the fall may not leave the storey (`Sim::falls_keep_storey`)
    pub storey: Option<f32>,
}

/// The walls' push on a body's move from `from` to `to` (feet) for its radius and height: None
/// when no wall stops the end point, else where it ends (`CollisionWorld::mover_push` on the
/// level's faces, or `sweep::push` on the level's wall strips)
pub type WallPush<'a> = &'a dyn Fn(V3, V3, f32, f32) -> Option<V3>;

/// Grid of the floor probes round a body, in steps of `FALL_RADIUS * 3.5`
const FALL_PROBES: [(f32, f32); 8] = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (1.0, -1.0), (0.0, -1.0), (-1.0, -1.0), (-1.0, 0.0), (-1.0, 1.0)];
/// Whether the floor the sections named `names` hold is named with one of `words`: each name, in
/// lower case, holds one of them anywhere. When the sections holding the point (overlapping volumes)
/// do not agree, or none does, it is not: which one the original would read there is not known.
pub fn floor_named(names: &[String], words: &[&str]) -> bool {
    !names.is_empty() && names.iter().all(|n| {
        let n = n.to_lowercase();
        words.iter().any(|w| n.contains(w))
    })
}

/// The falls a body on a stair takes instead of the one it was given
const STAIR_FALLS: [&str; 3] = ["hw_fr_up2_g", "hw_bk_up2_g", "hw_bk_up2"];
/// The one tried on a stair when that does not fit
const STAIR_SECOND: &str = "hw_bk_up2";
/// The fall of a body on a landing
const LANDING_FALL: &str = "hw_fr_up2_g";
/// The fall of one put down on a ladder, whatever the side
pub const LADDER_FALL: &str = "hw_fr_up2_g";
/// The falls out of a rest, which play as they are off a stair: no floor is probed for them and no wall holds them off
const UNFITTED_FALLS: [&str; 7] = ["thds_1", "thds_2", "rhd_vh3", "rhd_sl1", "rhd_ll1", "rhd_ll2", "tmf_ded"];
/// The falls out of a low stance besides `LOW_FALLS`: cramped, they too give way to the low ones
const LOW_REST_FALLS: [&str; 8] = ["thds_1", "thds_2", "hhd_cw1", "hhd_cw2", "thdh_1", "thdh_2", "rhd_cr1", "rhd_cr2"];

/// Where bone `name` of `npc` falling with `motion` is at `frame` of it: in the world, or over
/// the floor it stood on (at its feet's height) when `flat`
fn fall_bone(characters: &Characters, npc: &Npc, motion: &'static str, frame: f32, name: &str, flat: bool) -> Option<V3> {
    let mut body = npc.clone();
    body.health.state = NpcState::Dead { motion, start: 0.0 };
    let k = characters.body(&body).1?.skeleton.bones.iter().position(|b| b.name == name)?;
    let bone = characters.bones(&body, frame / 30.0, 1.0, 0.0)?.get(k)?.pos;
    let place = characters.placement(&body);
    let p = place.to_world(bone);
    Some(if flat { [p[0], place.pos[1], p[2]] } else { p })
}

/// The motions in which a fall's right arm is left as the motion has it, its elbow and hand neither
/// probed nor turned to the floor
const RIGHT_ARM_LEFT: [&str; 4] = ["hw_bk_up2", "rhd_cr2", "thiu_hb", "thdu_4"];
/// The same for the left arm
const LEFT_ARM_LEFT: [&str; 5] = ["thiu_ll", "rhd_ll2", "thds_2", "thdu_c1", "hhd_cw2"];

fn sub3(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add3(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The unit turn that takes direction `a` to direction `b`, about the axis across the two: none
/// when they are within 1e-4 radians of each other. Opposite directions turn about an axis
/// across `a` (which one the original takes is not known).
pub fn turn_between(a: V3, b: V3) -> [f32; 4] {
    const NONE: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    let unit = |v: V3| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        (l > 1e-9).then(|| [v[0] / l, v[1] / l, v[2] / l])
    };
    let (Some(a), Some(b)) = (unit(a), unit(b)) else { return NONE };
    let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = cross(a, b);
    let s = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    let d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let angle = if d < 0.0 { std::f32::consts::PI - s.min(1.0).asin() } else { s.min(1.0).asin() };
    if angle < 1e-4 {
        return NONE;
    }
    let axis = if std::f32::consts::PI - angle < 1e-4 || s < 1e-6 {
        let across = if a[0].abs() < 0.9 { cross(a, [1.0, 0.0, 0.0]) } else { cross(a, [0.0, 1.0, 0.0]) };
        let l = (across[0] * across[0] + across[1] * across[1] + across[2] * across[2]).sqrt();
        [across[0] / l, across[1] / l, across[2] / l]
    } else {
        [c[0] / s, c[1] / s, c[2] / s]
    };
    let (sin, cos) = (angle * 0.5).sin_cos();
    [axis[0] * sin, axis[1] * sin, axis[2] * sin, cos]
}

/// The height of the floor under a bone that ends at `at` (in the world), as the original
/// probes it: looked for below 175 over the point, in the room the point 275 over it is in (the
/// room the body stands in when it is in none), else in the room the last bone's probe found,
/// else in the room the probe point itself is in. None when no floor is found: no room, or no
/// floor in it. A point's room is the one whose floor under it reaches highest (`Sim::sht_room_at`),
/// not a room whose volume holds it: the volumes of a big room round a stair hold the point too.
/// With `rooms.storey`, a floor further below the feet than a ledge gives way to the floor of the room the body stands in:
/// under a low ceiling the point over the bone is in no room of that storey, but in one round the whole building (rm05's
/// hull), and the body went down to that one's floor through its own.
fn probe_floor(rooms: &FallRooms, carried: &mut Vec<u32>, at: V3) -> Option<f32> {
    let from = [at[0], at[1] + super::sweep::LEDGE, at[2]];
    let highest = |set: &[u32]| set.iter().filter_map(|&r| (rooms.floor_in)(r, from)).reduce(f32::max);
    let mut first = (rooms.rooms_at)([at[0], at[1] + 275.0, at[2]]);
    if first.is_empty() {
        first = rooms.own.clone();
    }
    if let Some(h) = highest(&first).or_else(|| highest(carried)) {
        let lost = rooms.storey.is_some_and(|feet| h < feet - super::sweep::LEDGE);
        return Some(if lost { highest(&rooms.own).map_or(h, |own| own.max(h)) } else { h });
    }
    let here = (rooms.rooms_at)(from);
    if here.is_empty() {
        return None;
    }
    let h = highest(&here);
    *carried = here;
    h
}

/// Fits the end of a fall (`motion`, at its frame `last`, the body moved back by `short` across the
/// floor) to the floor, as the original does. The floor under the hips, head, feet, elbows and
/// hands is probed in that order (`probe_floor`; an elbow is probed at the height of its collar, the
/// elbow's own heading and length; the hands after the chest and the upper arms are turned). Any
/// bone over no floor fails the fit (None). Else the body is raised or lowered until its hips lie
/// their reach and a half over the floor under them (the lift, 0 for a body killed in the air),
/// and each other end bone whose floor is not exactly the hips' has the joint over it turned to
/// point at its floor plus its reach times 2.2 (head), 2 (feet), 4.5 and 4 (elbows) or 2.5 and 2
/// (hands): the head turns the chest, a foot the upper leg, an elbow the upper arm, a hand the
/// lower arm. A bone's reach is `reach(name)`.
fn fit_to_floor(characters: &Characters, rooms: &FallRooms, npc: &Npc, motion: &'static str, last: f32, short: [f32; 2], reach: &dyn Fn(&str) -> f32) -> Option<(f32, LimbTurns)> {
    let mut body = npc.clone();
    body.health.state = NpcState::Dead { motion, start: 0.0 };
    let Some(skeleton) = characters.body(&body).1.map(|r| &r.skeleton) else { return Some((0.0, NO_TURNS)) };
    let Some(pose) = characters.bones(&body, last / 30.0, 1.0, 0.0) else { return Some((0.0, NO_TURNS)) };
    let place = characters.placement(&body);
    let shift = place.dir_to_local([short[0], 0.0, short[1]]);
    // A bone's point in the model's frame, the body moved back by what the walls took
    let point = |n: &str| -> Option<V3> { Some(add3(pose[skeleton.bones.iter().position(|b| b.name == n)?].pos, shift)) };
    let (mut carried, mut turns) = (Vec::new(), NO_TURNS);
    let hips = point("Hips")?;
    let hips_at = place.to_world(hips);
    let floor = probe_floor(rooms, &mut carried, hips_at)?;
    let target_hips = floor + 1.5 * reach("Hips");
    let lift = target_hips - hips_at[1];
    // Where the hips end, once lifted, and how far each joint's floor point is to be moved down
    // for the body not yet lifted
    let hips_to = place.to_local([hips_at[0], target_hips, hips_at[2]]);
    let down = place.dir_to_local([0.0, lift, 0.0]);
    // The floor point a bone is turned towards, in the model's frame
    let toward = |at: V3, h: f32, k: f32, bone: &str| place.to_local([at[0], h + k * reach(bone), at[2]]);
    for (slot, bone, k) in [(0, "Head", 2.2), (1, "RightFoot", 2.0), (2, "LeftFoot", 2.0)] {
        let p = point(bone)?;
        let at = place.to_world(p);
        let h = probe_floor(rooms, &mut carried, at)?;
        if h != floor {
            turns[slot] = turn_between(sub3(p, hips), sub3(toward(at, h, k, bone), hips_to));
        }
    }
    let about = |q: [f32; 4], p: V3, pivot: V3| add3(pivot, motion::quat_rotate(q, sub3(p, pivot)));
    for (side, skipped, slot, elbow_k, hand_k) in [("Right", RIGHT_ARM_LEFT.contains(&motion), 3, 4.5, 2.5), ("Left", LEFT_ARM_LEFT.contains(&motion), 4, 4.0, 2.0)] {
        if skipped {
            continue;
        }
        let (collar, low, hand) = (format!("{side}Collar"), format!("{side}LowArm"), format!("{side}Hand"));
        // The chest's turn carries the collar, the elbow and the hand
        let chest = turns[0];
        let c1 = about(chest, point(&collar)?, hips);
        let e1 = about(chest, point(&low)?, hips);
        // The elbow is probed at the collar's height, out the way it points
        let (cw, ew) = (place.to_world(c1), place.to_world(e1));
        let v = sub3(ew, cw);
        let flat = v[0].hypot(v[2]);
        let spot = if flat > 1e-6 {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            [cw[0] + v[0] / flat * len, cw[1], cw[2] + v[2] / flat * len]
        } else {
            cw
        };
        let h = probe_floor(rooms, &mut carried, spot)?;
        if h != floor {
            turns[slot] = turn_between(sub3(e1, c1), sub3(sub3(toward(spot, h, elbow_k, &low), c1), down));
        }
        // The upper arm's turn carries the elbow and the hand on
        let e2 = about(turns[slot], e1, c1);
        let h2 = about(turns[slot], about(chest, point(&hand)?, hips), c1);
        let hand_at = place.to_world(h2);
        let h = probe_floor(rooms, &mut carried, hand_at)?;
        if h != floor {
            turns[slot + 2] = turn_between(sub3(h2, e2), sub3(sub3(toward(hand_at, h, hand_k, &hand), e2), down));
        }
    }
    Some((if rooms.airborne { 0.0 } else { lift }, turns))
}

/// How `npc`'s body is eased through its fall so that it ends clear of the walls and on the floor, none where the fall does not
/// fit where it stands (on a stair, `stairs`, the walls may take any amount)
fn fit_fall(characters: &Characters, ground: &FallGround, npc: &Npc, motion: &'static str, stairs: bool) -> Option<FallHold> {
    let world = ground.world;
    let feet = characters.placement(npc).pos[1];
    // Walk the hips, then the head, to where the fall leaves them
    let last = characters.frames(motion) - 1.0;
    let (model, rig) = characters.body(npc);
    let reach = |bone: &str| rig.and_then(|r| {
        r.skeleton.bones.iter().position(|b| b.name == bone).map(|k| model.bone_reach(&r.skeleton, k))
    }).unwrap_or(0.0);
    let mut short = [0.0f32; 2];
    let mut fits = true;
    for (bone, stride) in [("Hips", 1.9), ("Head", 1.5)] {
        let (Some(now), Some(end)) = (fall_bone(characters, npc, motion, 0.0, bone, true), fall_bone(characters, npc, motion, last, bone, true)) else { continue };
        // The head's end is where the fall leaves it once the body is moved back by what the walls
        // took from the hips: its walk adds only what is left
        let end = if ground.as_original { [end[0] + short[0], end[1], end[2] + short[1]] } else { end };
        // The walk is as tall as the bone stands over the feet, and its reach and a half
        let height = match fall_bone(characters, npc, motion, 0.0, bone, false) {
            Some(p) if ground.as_original => p[1] - feet + 1.5 * reach(bone),
            _ => FALL_HEIGHT,
        };
        let (dx, dz) = (end[0] - now[0], end[2] - now[2]);
        let len = dx.hypot(dz);
        let mut stopped = end;
        if len > 1e-3 {
            let (ux, uz) = (dx / len, dz / len);
            let (mut at, mut gone) = (now, 0.0);
            while gone < len {
                let d = (FALL_RADIUS * stride).min(len - gone);
                let next = [at[0] + ux * d, feet, at[2] + uz * d];
                if let Some(out) = (ground.push)(at, next, FALL_RADIUS, height) {
                    stopped = out;
                    break;
                }
                at = next;
                gone += d;
            }
        }
        short[0] += stopped[0] - end[0];
        short[1] += stopped[2] - end[2];
        if !stairs && (short[0].abs() > 5.0 || short[1].abs() > 5.0) {
            fits = false;
            break;
        }
    }
    // The body as the walls leave it at the end of its fall
    let moved = |p: V3| if ground.as_original { [p[0] + short[0], p[1], p[2] + short[1]] } else { p };
    let mut lift = 0.0;
    let mut turns = NO_TURNS;
    match ground.rooms.as_ref().filter(|_| fits && ground.as_original) {
        // As the original fits it: the floor under each end bone is probed in the rooms it
        // looks in; a bone over none fails the fit, else the body is raised or lowered until
        // its hips lie their reach and a half over the floor under them, and the limbs whose
        // floor is another are turned to theirs
        Some(rooms) => match fit_to_floor(characters, rooms, npc, motion, last, short, &reach) {
            Some((l, t)) => (lift, turns) = (l, t),
            None => fits = false,
        },
        // Where its hips, head, hands and feet end has to be over a floor, in a room: the floor
        // found from 275 over each, in a room holding that point
        None if fits => {
            for bone in ["Hips", "Head", "LeftHand", "RightHand", "LeftFoot", "RightFoot"] {
                let Some(p) = fall_bone(characters, npc, motion, last, bone, false).map(moved) else { continue };
                let off = if ground.as_original {
                    let from = [p[0], p[1] + super::sweep::LEDGE, p[2]];
                    world.ground_at(from[0], from[2], from[1]).is_none()
                        || !((ground.in_room)(from) || (ground.in_room)([from[0], from[1] + 100.0, from[2]]))
                } else {
                    world.ground_at(p[0], p[2], p[1] + 275.0).is_none() || !(ground.in_room)(p)
                };
                if off {
                    fits = false;
                    break;
                }
            }
            // Raised or lowered until its hips lie their reach and a half over the floor under them
            if fits && ground.as_original {
                if let Some(hips) = fall_bone(characters, npc, motion, last, "Hips", false).map(moved) {
                    match world.ground_at(hips[0], hips[2], hips[1] + super::sweep::LEDGE) {
                        Some(floor) => lift = floor + 1.5 * reach("Hips") - hips[1],
                        None => fits = false,
                    }
                }
            }
        }
        None => {}
    }
    fits.then_some(FallHold::Ease { left: [short[0], lift, short[1]], turns })
}

/// Chooses how a character just killed falls, as the original does, and how the fall is kept off
/// the walls (`npc.fall`). Its fall (`NpcState::Dead`) is the one its hit picked, shot from `from`:
/// - on a stair (the floor under its hips named a stair or a landing) it falls with one of
///   `STAIR_FALLS` instead, by `roll`, eased back by all the walls take from it;
/// - on flat floor all round (nine floor probes 127 apart within 2 units of each other, the outer
///   eight in a room) the fall plays as given, its head held off the walls;
/// - at a drop of more than 100 beside it, a cramped fall by the side of the drop;
/// - else the hips and head are walked to where the fall leaves them: if the walls take no more
///   than 5 units from that, the fall plays and the body is eased back by it; if more, a cramped
///   fall (thdu_c1 or thdu_c2, low thdc_c1 or thdc_c2) plays, its head held off the walls.
///   With `ground.as_original` an eased body is also raised or lowered until its hips lie their
///   reach and a half over the floor under them, its limbs that end over another floor than the
///   hips are turned to it (`fit_to_floor`, `FallHold::Ease::turns`), and a fall with a bone over
///   no floor is cramped.
/// With `ground.whole` a floor named a landing has one fall whatever the roll, the flat-floor test comes first on a stair too, a
/// fall that does not fit on a stair gives way to `STAIR_SECOND` and that to a cramped one, a cramped fall is eased where it
/// fits, and one who sat or rested in his stance falls as he is (`UNFITTED_FALLS`).
/// A floor is a stair when its section's name, in lower case, holds "stair" or "land" anywhere (every
/// section `ground.floor_names` gives for the point, where they overlap; see `floor_named`): the
/// sim gives those of the body's own room (`sim::fall_floor_names`), older recordings every room's. `roll` is asked for a roll of the
/// game's dice only on a stair.
/// Not settled: which side each cramped fall is for is read from the motions' names; where the
/// bones start is the fall's first frame (the original's is the pose the body had when shot).
pub fn choose_fall(characters: &Characters, ground: &FallGround, npc: &mut Npc, from: combat::Facing, roll: &mut dyn FnMut() -> u32) {
    let NpcState::Dead { motion, start } = npc.health.state else { return };
    npc.fall = FallHold::Head;
    let world = ground.world;
    let place = characters.placement(npc);
    let feet = place.pos[1];
    let at = [npc.pos[0], feet, npc.pos[2]];
    let named = |p: V3, words: &[&str]| floor_named(&(ground.floor_names)(at, p), words);
    let set = |npc: &mut Npc, motion: &'static str| npc.health.state = NpcState::Dead { motion, start };
    let f = place.forward();
    let right = [f[2], 0.0, -f[0]];
    let Some(hips) = fall_bone(characters, npc, motion, 0.0, "Hips", true) else { return };
    let stairs = named([hips[0], feet + 10.0, hips[2]], &["stair", "land"]);
    let picked = motion;
    let mut motion = motion;
    if ground.whole {
        if named([hips[0], feet + 10.0, hips[2]], &["land"]) {
            motion = LANDING_FALL;
            set(npc, motion);
        } else if !stairs && UNFITTED_FALLS.contains(&motion) {
            npc.fall = FallHold::Ease { left: [0.0; 3], turns: NO_TURNS };
            return;
        }
    }
    if stairs && motion == picked {
        // A third each, as the original splits its roll (under 0.33, under 0.66, the rest); `roll` is 31 bits
        let r = (roll() & 0x7fff_ffff) as f32 / 2_147_483_648.0;
        motion = STAIR_FALLS[if r < 0.33 { 0 } else if r < 0.66 { 1 } else { 2 }];
        set(npc, motion);
    }
    if !stairs || ground.whole {
        // The floor under its feet and on a grid round them, each probed from 100 over the feet
        let step = FALL_RADIUS * 3.5;
        let probe = |dx: f32, dz: f32| {
            let p = [npc.pos[0] + dx * step, feet + 100.0, npc.pos[2] + dz * step];
            (p, world.ground_at(p[0], p[2], p[1]))
        };
        let centre = probe(0.0, 0.0);
        let round: Vec<(V3, Option<f32>)> = FALL_PROBES.iter().map(|&(dx, dz)| probe(dx, dz)).collect();
        let all: Vec<(V3, Option<f32>)> = std::iter::once(centre).chain(round.iter().copied()).collect();
        let heights: Vec<f32> = all.iter().filter_map(|a| a.1).collect();
        let (lo, hi) = heights.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &h| (lo.min(h), hi.max(h)));
        let flat = heights.len() == all.len()
            && round.iter().all(|(p, _)| (ground.in_room)(*p))
            // The name of the floor under the hips only (a stair or a landing went the stair way above)
            && !named([hips[0], feet + 10.0, hips[2]], &["spiral"])
            && hi - lo <= 2.0;
        if flat {
            return;
        }
        // A drop of more than 100 beside it: a cramped fall by the side it is on
        if let Some(h0) = centre.1.filter(|_| !stairs) {
            if let Some((p, _)) = round.iter().find(|(_, h)| h.is_some_and(|h| h0 - h > 100.0)) {
                let side = (p[0] - npc.pos[0]) * right[0] + (p[2] - npc.pos[2]) * right[2];
                set(npc, if side >= 0.0 { "thdu_c1" } else { "thdu_c2" });
                return;
            }
        }
    }
    if let Some(hold) = fit_fall(characters, ground, npc, motion, stairs) {
        npc.fall = hold;
        return;
    }
    // On a stair a second fall is tried, eased where it fits
    if stairs && ground.whole {
        set(npc, STAIR_SECOND);
        if let Some(hold) = fit_fall(characters, ground, npc, STAIR_SECOND, true) {
            npc.fall = hold;
            return;
        }
    }
    // Cramped: low by the side the shot came from; on its feet by the nearer wall to a side
    let was_low = if ground.whole { LOW_FALLS.contains(&picked) || LOW_REST_FALLS.contains(&picked) } else { LOW_FALLS.contains(&motion) };
    let cramped = if stairs && ground.whole {
        if was_low { "thdc_c1" } else { "thdu_c1" }
    } else if was_low {
        if matches!(from, combat::Facing::Front | combat::Facing::Left) { "thdc_c1" } else { "thdc_c2" }
    } else {
        let o = [npc.pos[0], feet + 1.0, npc.pos[2]];
        let a = world.raycast_hit(o, right, 400.0).map(|h| h.dist);
        let b = world.raycast_hit(o, [-right[0], 0.0, -right[2]], 400.0).map(|h| h.dist);
        match (a, b) {
            (Some(a), Some(b)) if a <= b => "thdu_c1",
            _ => "thdu_c2",
        }
    };
    set(npc, cramped);
    // Fitted as well for its easing; where even it does not fit it plays with the head held off the walls
    if ground.whole {
        if let Some(hold) = fit_fall(characters, ground, npc, cramped, stairs) {
            npc.fall = hold;
        }
    }
}

/// Keeps a falling body off the walls through its fall, as `choose_fall` chose: the head held off
/// them each tick until the fall's last few frames (the head, over the feet at their height, is
/// walked to from where the body is with the original's walking test, `push` (see `WallPush`);
/// when a wall stops it, the whole body moves by as much as the head was pushed back), or the body
/// eased back by what the walls took, the faster the further the fall has gone. Returns whether
/// it moved the body.
pub fn hold_off_walls(characters: &Characters, push: WallPush, npc: &mut Npc, now: f32, falls: impl Into<FallClock>) -> bool {
    let falls = falls.into();
    let NpcState::Dead { motion, start } = npc.health.state else { return false };
    let frame = fall_frame(npc, now, start, falls);
    let frames = characters.frames(motion);
    if let FallHold::Ease { left, turns } = npc.fall {
        if frame < 0.0 || left == [0.0; 3] {
            return false;
        }
        // A short fall is not eased
        let t = if frames <= 15.0 { 0.0 } else { ((frame + 1.0) / frames * 1.5).min(1.0) };
        let step = left.map(|l| l * t);
        npc.pos[0] += step[0];
        npc.pos[1] += step[1];
        npc.floor += step[1];
        npc.pos[2] += step[2];
        let left = [left[0] - step[0], left[1] - step[1], left[2] - step[2]];
        npc.fall = FallHold::Ease { left: if left.iter().all(|l| l.abs() < 0.01) { [0.0; 3] } else { left }, turns };
        return step != [0.0; 3];
    }
    if frame < 0.0 || frame > frames - FALL_HELD_TILL_END {
        return false;
    }
    let Some(rig) = characters.body(npc).1 else { return false };
    let Some(k) = rig.skeleton.bones.iter().position(|b| b.name == "Head") else { return false };
    let Some(head) = characters.bones(npc, now, falls, 0.0).and_then(|b| b.get(k).map(|b| b.pos)) else { return false };
    let place = characters.placement(npc);
    let head = place.to_world(head);
    let feet = place.pos[1];
    let (from, to) = ([npc.pos[0], feet, npc.pos[2]], [head[0], feet, head[2]]);
    let Some(end) = push(from, to, FALL_RADIUS, FALL_HEIGHT) else { return false };
    npc.pos[0] += end[0] - to[0];
    npc.pos[2] += end[2] - to[2];
    true
}

/// How far above each point of a body lying dead the floor under it is looked for, so that a
/// point sunk into a step finds the step's top (ours)
const REST_PROBE: f32 = 30.0;
/// A body floating less than this over the floor is left as it lies (ours)
const REST_SLACK: f32 = 1.0;
/// A body is lowered at most this far, so that one lying over a stairwell or a drop does not
/// fall to the floor below (ours)
const REST_MOST: f32 = 120.0;

/// How far the body of a character lying dead floats over what is under it: the least, over
/// its points, of the height of each over the floor under it. None when no point is over a floor.
pub fn float_over_floor(characters: &Characters, world: &CollisionWorld, npc: &Npc) -> Option<f32> {
    let NpcState::Dead { motion, .. } = npc.health.state else { return None };
    // The body as it lies at the end of its fall
    let mut lying = Npc { pos: npc.pos, floor: npc.floor, yaw: npc.yaw, scale: npc.scale, body: npc.body, stance: npc.stance, ..Npc::default() };
    lying.health.state = NpcState::Dead { motion, start: LONG_DEAD };
    let place = characters.placement(&lying);
    characters.pose(&lying, 0.0, 1.0, 0.0).into_iter().map(|v| place.to_world(v))
        .filter_map(|p| Some(p[1] - world.ground_at(p[0], p[2], p[1] + REST_PROBE)?))
        .reduce(f32::min)
}

/// Rests a body whose fall is over on what is under it. How the original lays a body on uneven
/// ground is not known: the body keeps the height of the floor it stood on while its fall
/// carries it along, so on a stair it floated over the steps below. Ours lowers it as it lies
/// until the point of it nearest the floor under that point touches it: never raised, never
/// into a step, and not when it floats more than `REST_MOST` (over a drop). An addition, only
/// with the host's `corpse_settle` (`Sim::corpse_settle`), off by default.
pub fn rest_on_floor(characters: &Characters, world: &CollisionWorld, npc: &mut Npc) {
    let Some(gap) = float_over_floor(characters, world, npc) else { return };
    if gap > REST_SLACK && gap <= REST_MOST {
        npc.pos[1] -= gap;
        npc.floor -= gap;
    }
}

/// The skills of a mission's terrorist that the fight reads, out of 100: its actor file's, or what
/// the difficulty leaves of them (`gfcm::terrorist_skill`) when the rule is on. Aggression is never
/// scaled. Its Stamina is scaled by `wound_limit`, always; its Grenades says how wide its throws
/// spread; its Sniper is read by nothing yet (a terrorist throws what its plan says, and aims by its Assault).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerroristStats {
    pub assault: f32,
    pub self_control: f32,
    pub aggression: f32,
    pub grenades: f32,
}

impl TerroristStats {
    pub fn of(actor: &Actor, difficulty: crate::mission::Difficulty, scaled: bool) -> TerroristStats {
        let skill = |v: f32| if scaled { crate::gfcm::terrorist_skill(v.round() as i32, difficulty) as f32 } else { v };
        TerroristStats {
            assault: skill(actor.assault),
            self_control: skill(actor.self_control),
            aggression: actor.aggression,
            grenades: skill(actor.grenades),
        }
    }
}

/// The number of the mode word `HostageCaptive` (`mission::MODE_WORDS`)
const HOSTAGE_CAPTIVE: u8 = 9;

/// How many wounds put down a mission's character of Stamina `stamina` (its actor file's): a
/// terrorist's Stamina as the difficulty leaves it, a hostage's as it is; neither is an operative
fn wound_limit(stamina: f32, terrorist: bool, difficulty: crate::mission::Difficulty) -> u32 {
    let stamina = stamina.round() as i32;
    let stamina = if terrorist { crate::gfcm::terrorist_skill(stamina, difficulty) } else { stamina };
    crate::gfcm::wound_limit(stamina, false)
}

/// How far a held gun's muzzle is in front of the body, in map units
const GUN_REACH: f32 = 70.0;


/// The start time of a corpse that was there before the mission began: its fall is long over
pub const LONG_DEAD: f32 = -1000.0;

/// The body part and the side the shot came from in a plan's wound (`BulletToHeadLeftSide`)
pub(crate) fn wound_of(wound: &str) -> (combat::BodyPart, combat::Facing) {
    let part = if wound.contains("Head") { combat::BodyPart::Head } else { combat::BodyPart::Torso };
    let from = if wound.ends_with("Back") {
        combat::Facing::Back
    } else if wound.ends_with("LeftSide") {
        combat::Facing::Left
    } else if wound.ends_with("RightSide") {
        combat::Facing::Right
    } else {
        combat::Facing::Front
    };
    (part, from)
}

/// The team number a character set down by a test scene has, which no mission team has
pub const SCENE_TEAM: usize = 1000;

/// One character of a mission's own, set down at `at` (a point at or a little above the floor)
/// facing `yaw` degrees: an armed terrorist, or an unarmed hostage when `armed` is false, in the
/// first of the mission's teams of that kind with a member who has what it takes. It is built as
/// `place_terrorists` builds them, standing, with the given alertness, on a team of its own that
/// follows no plan. None when the mission has no such character.
pub fn place_scene_character(teams: &[crate::mission::Team], armed: bool, seed: u64, setting: &crate::mission::Setting, world: &CollisionWorld, characters: &mut Characters,
                             at: V3, yaw: f32, alertness: crate::mission::Alertness, roe: Option<crate::mission::Roe>) -> Option<Npc> {
    for team in teams.iter().filter(|t| t.terrorists == armed) {
        for member in &team.members {
            let member = crate::mission::Member { alertness, stance: Stance::Stand, ..member.clone() };
            let one = crate::mission::Team {
                name: "scene".to_string(),
                terrorists: armed,
                location_known: false,
                icon_shown: false,
                active: true,
                first_member_terrorist: armed,
                members: vec![member],
                starts: vec![(at, yaw * 256.0 / 360.0)],
                plan: crate::mission::Plan { roe: roe.unwrap_or_default(), ..Default::default() },
                reactions: Vec::new(),
                at_node: false,
                fire_team: None,
                start_sight: None,
            };
            let mut placed = place_terrorists(&[one], seed, setting, world, characters);
            if let Some(mut npc) = placed.pop().filter(|n| n.mind.is_some() == armed) {
                if let Some(mind) = npc.mind.as_mut() {
                    mind.team = SCENE_TEAM;
                }
                // Where it was put, whatever the starting place's tidying did
                npc.yaw = yaw.rem_euclid(360.0);
                return Some(npc);
            }
        }
    }
    None
}

/// Stand a character at each spawn point (a point on the map's floor) but those in `skip`,
/// at most `max` of them, dealing the team members' faces out in turn. `yaw` says which way the character at a
/// spawn point faces, given its index and position. Also returns which team member each one is.
pub fn place_npcs(
    spawns: &[V3],
    skip: &[usize],
    max: usize,
    world: &CollisionWorld,
    model: &Crp,
    actors: &[Actor],
    yaw: &dyn Fn(usize, V3) -> f32,
) -> (Vec<Npc>, Vec<Option<usize>>) {
    let feet_to_origin = -model.bounds().0[1];
    let (mut npcs, mut faces) = (Vec::new(), Vec::new());
    for (n, (i, p)) in spawns.iter().enumerate().filter(|(i, _)| !skip.contains(i)).take(max).enumerate() {
        let floor = world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
        let actor = (!actors.is_empty()).then(|| n % actors.len());
        let scale_y = actor.map_or(1.0, |a| actors[a].scale[1]);
        npcs.push(Npc {
            health: Health::new(),
            pos: [p[0], floor + feet_to_origin * scale_y, p[2]],
            floor,
            yaw: yaw(i, *p),
            scale: actor.map_or([1.0; 3], |a| actors[a].scale),
            stagger: i as f32 * 0.73,
            ..Npc::default()
        });
        faces.push(actor);
    }
    (npcs, faces)
}

/// The `--npcs` limit as version 5 recordings meant it: the first `cap` spawn points held the
/// player's too. Returns how many of those are not the player's.
pub fn v5_npc_limit(cap: usize, points: usize, own_spawn: Option<usize>) -> usize {
    let n = cap.min(points);
    n - own_spawn.filter(|&i| i < n).map_or(0, |_| 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor_of(text: &str) -> Actor {
        actor::parse("t", &format!("{text}\n"))
    }

    /// A body on cl08's stairs, killed 18 units from the stairwell's wall, was eased back by the whole length of its stair fall and more: the
    /// first step of each sweep was pushed off that wall whichever way it fell, and the hips' and
    /// the head's shortfalls were both taken in full, so that the body lay up to 100 units under
    /// the steps, out of sight. As the original sweeps them (its wall strips, the head's walk ending
    /// where the hips' shortfall leaves it, and the body raised until its hips lie over the floor
    /// under them), every stair fall there ends with its hips over the steps.
    #[test]
    fn a_hunt_reads_the_missions_zones_only_for_a_rule_that_needs_them() {
        let none = TerroristStarts { insertion_facing: false, zone_box: false, hunt_teams: false, ..TerroristStarts::live(crate::mission::Difficulty::Medium, &[]) };
        assert!(!insertions_wanted(&none));
        for one in [TerroristStarts { insertion_facing: true, ..none.clone() }, TerroristStarts { zone_box: true, ..none.clone() }, TerroristStarts { hunt_teams: true, ..none }] {
            assert!(insertions_wanted(&one), "{one:?}");
        }
    }

    #[test]
    fn a_radio_at_the_ear_is_drawn_and_never_moves_what_is_hit() {
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let plain = Npc { stance: Some(Stance::Stand), class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let keyed = Npc { radio_arm: Some(RadioArm { motion: "rwro_eu", since: 0.0, held: true }), ..plain.clone() };
        let turns = |b: Option<Vec<skeleton::Transform>>| format!("{:?}", b.unwrap());
        let idle = turns(characters.bones(&plain, 3.0, 1.0, 0.0));
        assert_eq!(turns(characters.bones(&keyed, 3.0, 1.0, 0.0)), idle);
        assert_eq!(turns(characters.drawn_bones(&plain, 3.0, 1.0, 0.0, None)), idle);
        assert_ne!(turns(characters.drawn_bones(&keyed, 3.0, 1.0, 0.0, None)), idle);
        for m in RADIO_MOTIONS {
            assert!(characters.motions.contains_key(m), "no motion {m}");
        }
    }

    #[test]
    fn a_stair_fall_beside_the_stairwells_wall_does_not_end_under_the_steps() {
        let map = Path::new("data/map/CL08/CL08.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let Ok(sht) = crate::sht::read_with_planes(map, &level) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let own = |feet: V3, p: V3| crate::sim::fall_floor_names(&level, &world, feet, p);
        let faces = |a: V3, b: V3, r: f32, h: f32| world.mover_push(a, b, r, h);
        let strips = |a: V3, b: V3, r: f32, h: f32| crate::sim::sweep::push(&sht, a, b, r, h);
        let (x, z) = (48033.0, 39995.0);
        let floor = world.ground_at(x, z, 32877.0 + 20.0).unwrap();
        // How far the hips of the deepest-lying of the stair falls there end under the floor under them
        let deepest = |original: bool| {
            let push: WallPush = if original { &strips } else { &faces };
            let rooms_at = |p: V3| crate::sim::sht_room_at(&sht, p).into_iter().collect::<Vec<u32>>();
            let floor_in = |room: u32, p: V3| crate::sim::sht_floor_in(&sht, room, p);
            let rooms = original.then(|| FallRooms { rooms_at: &rooms_at, own: crate::sim::sht_room_at(&sht, [x, floor, z]).into_iter().collect(), floor_in: &floor_in, airborne: false, storey: None });
            let ground = FallGround { world: &world, in_room: &in_room, floor_names: &own, push, as_original: original, whole: false, rooms };
            let mut deepest = f32::NEG_INFINITY;
            for (k, roll) in [0u32, 0x5000_0000, 0x7000_0000].into_iter().enumerate() {
                for t in 0..8 {
                    let mut npc = Npc { pos: [x, floor, z], floor, yaw: 45.0 * t as f32, stance: Some(Stance::Stand), ..Npc::default() };
                    npc.health.state = NpcState::Dead { motion: "thdu_1", start: 0.0 };
                    choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || roll);
                    let NpcState::Dead { motion, .. } = npc.health.state else { unreachable!() };
                    assert_eq!(motion, STAIR_FALLS[k]);
                    let FallHold::Ease { left, .. } = npc.fall else { panic!("{motion}: {:?}", npc.fall) };
                    // Where it lies once eased back in full
                    npc.pos[0] += left[0];
                    npc.floor += left[1];
                    npc.pos[2] += left[2];
                    let hips = fall_bone(&characters, &npc, motion, characters.frames(motion) - 1.0, "Hips", false).unwrap();
                    let under = world.ground_at(hips[0], hips[2], hips[1] + 200.0).unwrap_or(hips[1]);
                    deepest = deepest.max(under - hips[1]);
                }
            }
            deepest
        };
        let (before, now) = (deepest(false), deepest(true));
        assert!(before > 100.0, "the old sweep shows nothing here: {before}");
        // Raised onto the floor under its hips' end, they lie over it
        assert!(now < 0.0, "a body's hips end {now} under the floor under them");
    }

    /// A body on cl08's stairs reads its floor among its own room's sections, as the original does:
    /// room 7 owns the steps, so the stair section names it a stair and it takes a stair fall.
    /// Every room's sections there include room 1's, whose volume spans the whole house: they did
    /// not agree, the stairs read as no stair, and the body fell flat across the steps and through
    /// the stairwell's wall into the hall beside it.
    #[test]
    fn a_body_on_a_stair_inside_another_rooms_volume_takes_a_stair_fall() {
        let map = Path::new("data/map/CL08/CL08.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let own = |feet: V3, p: V3| crate::sim::fall_floor_names(&level, &world, feet, p);
        let every = |_: V3, p: V3| level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>();
        let (x, z) = (48033.0, 39995.0);
        let floor = world.ground_at(x, z, 32877.0 + 20.0).unwrap();
        let feet = [x, floor, z];
        let step = [x, floor + 10.0, z];
        assert!(!own(feet, step).is_empty() && own(feet, step).iter().all(|n| n.to_lowercase().contains("stair")), "{:?}", own(feet, step));
        assert!(!floor_named(&every(feet, step), &["stair", "land"]), "room 1's volume no longer holds the step: {:?}", every(feet, step));
        for (names, stair) in [(&own as &dyn Fn(V3, V3) -> Vec<String>, true), (&every, false)] {
            let ground = FallGround { world: &world, in_room: &in_room, floor_names: names, push: &|a, b, r, h| world.mover_push(a, b, r, h), as_original: false, whole: false, rooms: None };
            for k in 0..8 {
                let mut npc = Npc { pos: feet, floor, yaw: 45.0 * k as f32, stance: Some(Stance::Stand), ..Npc::default() };
                npc.health.state = NpcState::Dead { motion: "thdu_1", start: 0.0 };
                choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || 7);
                let NpcState::Dead { motion, .. } = npc.health.state else { unreachable!() };
                assert_eq!(STAIR_FALLS.contains(&motion), stair, "{motion} facing {}", 45 * k);
            }
        }
    }

    const SKILLS: &str = "20\t// Agression\n30\t// Self-control\n30\t// Stamina\n50\t// Sniper\n25\t// Assault\n40\t// Grenades\n";

    #[test]
    fn a_recruit_terrorist_has_four_fifths_of_its_assault_and_self_control_and_an_elite_a_fifth_more() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        let a = actor_of(SKILLS);
        let at = |d| { let s = TerroristStats::of(&a, d, true); (s.assault, s.self_control) };
        assert_eq!(at(Easy), (20.0, 24.0));
        assert_eq!(at(Medium), (25.0, 30.0));
        assert_eq!(at(Hard), (40.0, 44.0));
    }

    #[test]
    fn aggression_is_never_scaled() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        let a = actor_of(SKILLS);
        for d in [Easy, Medium, Hard] {
            assert_eq!(TerroristStats::of(&a, d, true).aggression, 20.0);
        }
    }

    #[test]
    fn with_the_rule_off_a_terrorist_has_its_files_stats() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        let a = actor_of(SKILLS);
        for d in [Easy, Medium, Hard] {
            let s = TerroristStats::of(&a, d, false);
            assert_eq!((s.assault, s.self_control, s.aggression), (25.0, 30.0, 20.0), "{d:?}");
        }
    }

    #[test]
    fn a_terrorists_wounds_follow_its_stamina_as_the_difficulty_leaves_it() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        assert_eq!([Easy, Medium, Hard].map(|d| wound_limit(30.0, true, d)), [1, 1, 2]);
        assert_eq!([Easy, Medium, Hard].map(|d| wound_limit(30.0, false, d)), [1, 1, 1], "a hostage's is as it is");
    }

    #[test]
    fn recruit_terrorists_scale_as_measured() {
        use crate::mission::Difficulty::Easy;
        let read = |name: &str| crate::util::find_named(Path::new("data/actor"), name).and_then(|p| actor::read(&p).ok());
        let (Some(a), Some(b)) = (read("TER_CL_euro_1.ter"), read("TER_arab1_02.ter")) else { return };
        let at = |a: &Actor| { let s = TerroristStats::of(a, Easy, true); (s.self_control, s.assault, s.aggression) };
        assert_eq!(at(&a), (24.0, 20.0, 20.0));
        assert_eq!(at(&b), (48.0, 32.0, 50.0));
    }

    #[test]
    fn no_shipped_terrorist_reaches_self_control_0_at_any_difficulty() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        let Ok(dir) = std::fs::read_dir("data/actor") else { return };
        for entry in dir.flatten() {
            let path = entry.path();
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ter")) {
                continue;
            }
            let Ok(a) = actor::read(&path) else { continue };
            for d in [Easy, Medium, Hard] {
                assert!(TerroristStats::of(&a, d, true).self_control > 0.0, "{} at {d:?}", path.display());
            }
        }
    }

    /// A fall that fits but for a little is eased back by all of it over the fall, faster as the fall
    /// goes on (at (frame + 1) / frames x 1.5 of what is left each tick), at any fall speed; a fall
    /// of 15 frames or less is not eased
    #[test]
    fn an_eased_fall_takes_back_all_of_its_shortfall() {
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        for (falls, terrorist) in [(1.0, false), (2.0, true)] {
            let mut npc = Npc { terrorist, fall: FallHold::Ease { left: [4.0, 6.0, -3.0], turns: NO_TURNS }, ..Npc::default() };
            npc.health.state = NpcState::Dead { motion: "thdu_1", start: 0.0 };
            let (mut now, mut moves) = (0.0, Vec::new());
            while now < characters.frames("thdu_1") / 30.0 + 0.5 {
                now += crate::sim::TICK;
                let before = npc.pos;
                hold_off_walls(&characters, &|a, b, r, h| world.mover_push(a, b, r, h), &mut npc, now, falls);
                moves.push((npc.pos[0] - before[0]).hypot(npc.pos[2] - before[2]));
            }
            assert!((npc.pos[0] - 4.0).abs() < 0.02 && (npc.pos[2] + 3.0).abs() < 0.02, "at {falls}x: {:?}", npc.pos);
            // Raised with it, its feet and all
            assert!((npc.floor - 6.0).abs() < 0.02 && (npc.pos[1] - 6.0).abs() < 0.02, "at {falls}x: {} {:?}", npc.floor, npc.pos);
            assert_eq!(npc.fall, FallHold::Ease { left: [0.0; 3], turns: NO_TURNS });
            assert!(moves[0] > 0.0 && moves[0] < moves[1], "it starts slow and speeds up: {:?}", &moves[..3]);
        }
    }

    /// An operative shot facing cl01's garden wall: the game's own body (`Sim::fallen`, which the
    /// drawn corpse and the death view are made from) moves as the fall is held off the wall, and
    /// its head ends off the wall
    #[test]
    fn a_fallen_operatives_body_is_held_off_the_wall_where_it_is_drawn() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(std::rc::Rc::new(level), world, config, Some(characters), Vec::new());
        sim.respawn = false;
        let floor = sim.world.ground_at(23890.0, 33108.0, 32668.0 + 20.0).unwrap();
        let slot = sim.add_player([23890.0, floor, 33108.0]).unwrap();
        // The body faces -x, the wall
        sim.players[slot].look.0 = crate::sim::quantize(-270.0);
        sim.strike_dead(slot);
        let start = sim.fallen(slot).unwrap().pos;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            sim.tick(&[crate::sim::Input::default()], crate::sim::TICK);
        }
        let body = sim.fallen(slot).unwrap();
        assert_eq!(body.pos, sim.players[slot].player.pos);
        let chars = sim.characters.as_ref().unwrap();
        let k = chars.body(&body).1.unwrap().skeleton.bones.iter().position(|b| b.name == "Head").unwrap();
        let head = chars.placement(&body).to_world(chars.bones(&body, sim.time, 1.0, 0.0).unwrap()[k].pos);
        let NpcState::Dead { motion, .. } = body.health.state else { unreachable!() };
        assert!(head[0] - 23817.0 >= FALL_RADIUS - 6.0, "{motion} {:?}: the head is {:.1} off the wall; the body went from {start:?} to {:?}", body.fall, head[0] - 23817.0, body.pos);
    }

    /// On a floor section named as a stair (cl01's room 109 stairs), a body whose fall fits there
    /// falls with one of the stair falls, picked by the roll a third each, and is eased back by what
    /// the walls take; one whose fall does not fit (its hands or feet off the floor) falls cramped
    #[test]
    fn a_body_on_a_stair_falls_with_a_stair_fall() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let floor_names = |p: V3| level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>();
        let by_point = |_: V3, p: V3| floor_names(p);
        let ground = FallGround { world: &world, in_room: &in_room, floor_names: &by_point, push: &|a, b, r, h| world.mover_push(a, b, r, h), as_original: false, whole: false, rooms: None };
        let stair = |p: V3| floor_named(&floor_names([p[0], p[1] + 10.0, p[2]]), &["stair"]);
        let fall = |at: V3, yaw: f32, roll: u32| {
            let mut npc = Npc { pos: at, floor: at[1], yaw, ..Npc::default() };
            npc.health.state = NpcState::Dead { motion: "thiu_cf", start: 0.0 };
            choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || roll);
            let NpcState::Dead { motion, .. } = npc.health.state else { unreachable!() };
            (motion, npc.fall)
        };
        // Spots of the stairs, and the facings a fall fits at there
        let spots: Vec<V3> = (0..40).flat_map(|i| (0..40).map(move |j| (25300.0 + 20.0 * i as f32, 32750.0 + 20.0 * j as f32)))
            .filter_map(|(x, z)| Some([x, world.ground_at(x, z, 33400.0)?, z])).filter(|p| stair(*p)).collect();
        assert!(!spots.is_empty(), "no floor section named a stair in cl01's room 109");
        // Each third of the roll picks its own stair fall, wherever it fits
        for (k, roll) in [0u32, 0x3000_0000, 0x6000_0000].into_iter().enumerate() {
            let mut found = false;
            for &at in &spots {
                for t in 0..8 {
                    let (motion, hold) = fall(at, 45.0 * t as f32, roll);
                    assert!(motion == STAIR_FALLS[k] || matches!(motion, "thdu_c1" | "thdu_c2"), "roll {k}: {motion} at {at:?}");
                    if motion == STAIR_FALLS[k] {
                        assert!(matches!(hold, FallHold::Ease { .. }), "{motion} {hold:?}");
                        found = true;
                    }
                }
            }
            assert!(found, "{} never fits on {} spots", STAIR_FALLS[k], spots.len());
        }
    }

    /// The whole choice (`FallGround::whole`): a floor named a landing has one fall and asks no dice; a stair's own fall plays
    /// where the floor is flat; one that does not fit there gives way to a second, then to a cramped one; and a cramped
    /// fall is eased where it fits
    #[test]
    fn the_whole_choice_of_a_fall_goes_by_the_floors_name_and_tries_again() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let own_names = |_: V3, p: V3| level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>();
        let land = |_: V3, _: V3| vec!["x_1.0landing_stairs".to_string()];
        let stair_name = |_: V3, _: V3| vec!["x_1.0stairs".to_string()];
        let none = |_: V3, _: V3| vec!["x_1.0".to_string()];
        let fall = |names: &dyn Fn(V3, V3) -> Vec<String>, picked: &'static str, at: V3, yaw: f32, roll: Option<u32>| {
            let ground = FallGround { world: &world, in_room: &in_room, floor_names: names, push: &|a, b, r, h| world.mover_push(a, b, r, h), as_original: true, whole: true, rooms: None };
            let mut npc = Npc { pos: at, floor: at[1], yaw, ..Npc::default() };
            npc.health.state = NpcState::Dead { motion: picked, start: 0.0 };
            choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || roll.expect("no dice here"));
            let NpcState::Dead { motion, .. } = npc.health.state else { unreachable!() };
            (motion, npc.fall)
        };
        let spots = |x0: f32, z0: f32, top: f32| -> Vec<V3> {
            (0..40).flat_map(|i| (0..40).map(move |j| (x0 + 20.0 * i as f32, z0 + 20.0 * j as f32))).filter_map(|(x, z)| Some([x, world.ground_at(x, z, top)?, z])).collect()
        };
        // The stairs of room 109, by the level's own names
        let stairs: Vec<V3> = spots(25300.0, 32750.0, 33400.0).into_iter().filter(|p| floor_named(&own_names(*p, [p[0], p[1] + 10.0, p[2]]), &["stair"])).collect();
        assert!(!stairs.is_empty());
        let mut seen: HashMap<(&str, bool), u32> = HashMap::new();
        for &at in &stairs {
            for t in 0..8 {
                let (motion, hold) = fall(&own_names, "thdu_3", at, 45.0 * t as f32, Some(0));
                assert!(["hw_fr_up2_g", "hw_bk_up2", "thdu_c1"].contains(&motion), "{motion} at {at:?}");
                *seen.entry((motion, matches!(hold, FallHold::Ease { .. }))).or_default() += 1;
            }
        }
        println!("STAIR {seen:?}");
        for motion in ["hw_fr_up2_g", "hw_bk_up2", "thdu_c1"] {
            assert!(seen.contains_key(&(motion, true)), "{motion} never fits: {seen:?}");
        }
        assert!(!seen.contains_key(&("hw_bk_up2", false)), "the second fall plays only where it fits: {seen:?}");
        // A man who was low is cramped low there
        assert!(stairs.iter().any(|&at| fall(&own_names, "thdh_1", at, 0.0, Some(0)).0 == "thdc_c1"));
        assert!(stairs.iter().all(|&at| !fall(&own_names, "rhd_cr1", at, 0.0, Some(0)).0.starts_with("thdu_c")));
        // Anywhere else: flat floor first
        let floor: Vec<V3> = spots(23890.0, 33108.0, 32668.0 + 20.0);
        let flat = floor.iter().copied().find(|&at| fall(&none, "thdu_3", at, 0.0, None) == ("thdu_3", FallHold::Head)).expect("a flat spot");
        assert_eq!(fall(&land, "hw_bk_cr2", flat, 0.0, None), ("hw_fr_up2_g", FallHold::Head));
        for (k, roll) in [0u32, 0x3000_0000, 0x6000_0000].into_iter().enumerate() {
            assert_eq!(fall(&stair_name, "thdu_3", flat, 0.0, Some(roll)), (STAIR_FALLS[k], FallHold::Head));
        }
        // One who sat or rested falls as he is, with nothing done about the walls; on a stair he does not
        for rest in ["thds_1", "thds_2", "rhd_vh3", "rhd_sl1", "rhd_ll1", "rhd_ll2"] {
            for at in [flat, stairs[0]] {
                assert_eq!(fall(&none, rest, at, 0.0, None), (rest, FallHold::Ease { left: [0.0; 3], turns: NO_TURNS }));
            }
            assert_eq!(fall(&land, rest, flat, 0.0, None).0, "hw_fr_up2_g");
        }
    }

    /// Where two floor sections overlap and only one is named a stair (cl01's room 109, where a flight
    /// meets the level above), the floor is not taken for a stair: which the original would read there
    /// is not known, so the fall is chosen as on any other floor
    #[test]
    fn a_floor_two_sections_disagree_on_is_not_a_stair() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(floor_named(&names(&["shermanlevel109_1.5stairs"]), &["stair", "land"]));
        assert!(!floor_named(&names(&["shermanlevel109_1.5stairs", "shermanlevel109_2.0"]), &["stair", "land"]));
        assert!(floor_named(&names(&["shermanlevel109_1.5stairs", "shermanlevel109_2.5stairs"]), &["stair", "land"]));
        assert!(!floor_named(&[], &["stair"]));
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let floor_names = |p: V3| level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>();
        let by_point = |_: V3, p: V3| floor_names(p);
        let ground = FallGround { world: &world, in_room: &in_room, floor_names: &by_point, push: &|a, b, r, h| world.mover_push(a, b, r, h), as_original: false, whole: false, rooms: None };
        let mixed = |p: V3| {
            let n = floor_names([p[0], p[1] + 10.0, p[2]]);
            n.iter().any(|s| s.contains("stair")) && n.iter().any(|s| !s.contains("stair"))
        };
        let spots: Vec<V3> = (0..40).flat_map(|i| (0..40).map(move |j| (25300.0 + 20.0 * i as f32, 32750.0 + 20.0 * j as f32)))
            .filter_map(|(x, z)| Some([x, world.ground_at(x, z, 33400.0)?, z])).filter(|p| mixed(*p)).collect();
        assert!(!spots.is_empty(), "no point of room 109 inside two sections, a stair's and another's");
        for at in spots {
            for k in 0..8 {
                let mut npc = Npc { pos: at, floor: at[1], yaw: 45.0 * k as f32, ..Npc::default() };
                npc.health.state = NpcState::Dead { motion: "thiu_cf", start: 0.0 };
                let mut asked = false;
                choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || { asked = true; 0 });
                let NpcState::Dead { motion, .. } = npc.health.state else { unreachable!() };
                // Its hips are over the spot (where this fall begins): not a stair, and no dice drawn
                assert!(!STAIR_FALLS.contains(&motion) && !asked, "{motion} at {at:?}, dice asked {asked}");
            }
        }
    }

    /// With KEEP BODIES OUT OF WALLS on, a body laid down another way than the fall chosen for it is
    /// no longer eased back by what the walls took from that fall: it keeps only the head hold
    #[test]
    fn a_body_laid_clear_is_not_eased_back_for_the_fall_it_did_not_take() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = crate::sim::Sim::new(std::rc::Rc::new(level), world, config, Some(characters), Vec::new());
        let (mut changed, mut eased) = (0, 0);
        for (x, z) in [(24896.0, 32004.0), (24880.0, 31990.0), (23890.0, 33108.0)] {
            let floor = sim.world.ground_at(x, z, 33497.0 + 20.0).unwrap();
            for motion in STANDING_FALLS {
                for k in 0..8 {
                    let mut npc = Npc { pos: [x, floor, z], floor, yaw: 45.0 * k as f32, stance: Some(Stance::Stand), ..Npc::default() };
                    npc.health.state = NpcState::Dead { motion, start: 0.0 };
                    let (mut chosen, mut laid) = (npc.clone(), npc);
                    sim.corpse_clear = false;
                    sim.choose_fall(&mut chosen, combat::Facing::Back, false, &mut || 7);
                    sim.corpse_clear = true;
                    sim.choose_fall(&mut laid, combat::Facing::Back, false, &mut || 7);
                    eased += matches!(chosen.fall, FallHold::Ease { .. }) as u32;
                    if (laid.health.state, laid.pos, laid.yaw) != (chosen.health.state, chosen.pos, chosen.yaw) {
                        changed += 1;
                        assert_eq!(laid.fall, FallHold::Head, "{motion} facing {}", 45.0 * k as f32);
                    } else {
                        assert_eq!(laid.fall, chosen.fall);
                    }
                }
            }
        }
        assert!(changed > 0 && eased > 0, "shows nothing: {changed} laid another way, {eased} eased");
    }

    /// How a body falls, chosen by the floor round it as the original chooses: in the open hall of
    /// cl01's embassy the fall plays as given, held by the head; against the garden wall a fall that
    /// would put the body through it does not play as given there, and what does play ends clear
    #[test]
    fn a_fall_is_chosen_by_the_floor_round_the_body() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Ok(level) = crate::map::read(map) else { return };
        let world = CollisionWorld::from_map(&level, Params::default());
        let in_room = |p: V3| !level.rooms.containing(p).is_empty();
        let floor_names = |p: V3| level.rooms.section_names(p).into_iter().map(str::to_string).collect::<Vec<_>>();
        let by_point = |_: V3, p: V3| floor_names(p);
        let ground = FallGround { world: &world, in_room: &in_room, floor_names: &by_point, push: &|a, b, r, h| world.mover_push(a, b, r, h), as_original: false, whole: false, rooms: None };
        let fall = |pos: V3, yaw: f32, motion: &'static str| {
            let mut npc = Npc { pos, floor: pos[1], yaw, ..Npc::default() };
            npc.health.state = NpcState::Dead { motion, start: 0.0 };
            choose_fall(&characters, &ground, &mut npc, combat::Facing::Back, &mut || 0);
            npc
        };
        let hall = fall([25860.0, 32767.0, 32316.7], 194.0, "thdu_1");
        // Flat round it, or fitting with nothing to take back
        assert_eq!(hall.health.state, NpcState::Dead { motion: "thdu_1", start: 0.0 });
        assert!(matches!(hall.fall, FallHold::Head | FallHold::Ease { left: [0.0, _, 0.0], .. }), "{:?}", hall.fall);
        let floor = world.ground_at(23890.0, 33108.0, 32668.0 + 20.0).unwrap();
        let mut by_wall = fall([23890.0, floor, 33108.0], 270.0, "hw_bk_up2_g");
        let NpcState::Dead { motion, .. } = by_wall.health.state else { unreachable!() };
        // Facing the wall 73 away the fall does not fit there: a cramped fall instead
        assert!(matches!(motion, "thdu_c1" | "thdu_c2"), "{motion}, {:?}", by_wall.fall);
        let mut now = 0.0;
        while now < characters.frames(motion) / 30.0 + 0.5 {
            now += crate::sim::TICK;
            hold_off_walls(&characters, &|a, b, r, h| world.mover_push(a, b, r, h), &mut by_wall, now, 1.0);
        }
        let k = characters.body(&by_wall).1.unwrap().skeleton.bones.iter().position(|b| b.name == "Head").unwrap();
        let head = characters.placement(&by_wall).to_world(characters.bones(&by_wall, now, 1.0, 0.0).unwrap()[k].pos);
        assert!(head[0] - 23817.0 >= FALL_RADIUS - 1.0, "{motion}: the head is {:.1} off the wall", head[0] - 23817.0);
    }

    /// The owner's cl01 case: an operative 73 units off the garden's brick wall (its face at
    /// x = 23817, facing +x), shot from behind and falling forward with hw_bk_up2_g toward the
    /// wall, put his head and arm through it. Held off the walls through its fall, as the original
    /// does it, the head ends at least the walking radius from the wall; left alone it goes through.
    #[test]
    fn a_fall_toward_the_cl01_garden_wall_keeps_the_head_off_it() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        if !map.exists() {
            return;
        }
        let world = CollisionWorld::from_map(&crate::map::read(map).unwrap(), Params::default());
        let floor = world.ground_at(23890.0, 33108.0, 32668.0 + 20.0).unwrap();
        let head = |n: &Npc, now: f32| {
            let skeleton = &characters.body(n).1.unwrap().skeleton;
            let k = skeleton.bones.iter().position(|b| b.name == "Head").unwrap();
            characters.placement(n).to_world(characters.bones(n, now, 1.0, 0.0).unwrap()[k].pos)
        };
        // Facing the wall (-x), and turned 30 degrees either way
        for yaw in [270.0, 240.0, 300.0] {
            let mut npc = Npc { pos: [23890.0, floor, 33108.0], floor, yaw, ..Npc::default() };
            npc.health.state = NpcState::Dead { motion: "hw_bk_up2_g", start: 0.0 };
            let left = npc.clone();
            let end = characters.frames("hw_bk_up2_g") / 30.0 + 0.5;
            let mut now = 0.0;
            while now < end {
                now += crate::sim::TICK;
                hold_off_walls(&characters, &|a, b, r, h| world.mover_push(a, b, r, h), &mut npc, now, 1.0);
            }
            assert!(head(&left, end)[0] < 23817.0, "facing {yaw}, left alone the head is not through the wall: {:?}", head(&left, end));
            let gap = head(&npc, end)[0] - 23817.0;
            assert!(gap >= FALL_RADIUS - 1.0, "facing {yaw}: the head is {gap:.1} off the wall");
            assert_eq!((npc.pos[1], npc.floor), (floor, floor));
        }
    }

    // A mod's suit finds a texture that only the game's folder holds, though both folders have one name
    #[test]
    fn a_mods_suit_finds_a_texture_in_the_games_folder_of_the_same_name() {
        let top = std::env::temp_dir().join(format!("rr-texture-dir-{}", std::process::id()));
        let (m, base) = (top.join("mod"), top.join("base"));
        for d in [&m, &base] {
            std::fs::create_dir_all(d.join("character/team_a")).unwrap();
        }
        std::fs::write(base.join("character/team_a/belt.rsb"), b"").unwrap();
        let beside = m.join("character/team_a");
        assert_eq!(texture_dir_among(&beside, by_name(crate::gamedata::list_every_from(&[m.clone(), base.clone()], "data/character")), "belt.bmp"), base.join("character/team_a"));
        std::fs::remove_dir_all(&top).unwrap();
    }

    // Chavez in the grey HRT uniform and in the woodland camo one: his face goes on each
    // uniform's own face patch, found among the faces, and every other part keeps its own
    // texture, the arm patch and the goggles' lens among them, each with a file to load
    #[test]
    fn an_operatives_face_goes_on_the_uniforms_face_patch() {
        let (Some(chavez), Some(grey), Some(euro)) = (
            find_file(Path::new("data/actor"), "chavez", "act").and_then(|p| actor::read(&p).ok()),
            crate::util::find_model(Path::new("data/character"), "team_hrt", "grey_M_a").and_then(|p| crp::read(&p).ok().map(|c| (p, c))),
            crate::util::find_model(Path::new("data/character"), "team_camo", "euro1_M_a").and_then(|p| crp::read(&p).ok().map(|c| (p, c))),
        ) else {
            eprintln!("skipping: no game data");
            return;
        };
        for ((path, model), face) in [(grey, "chavez_hrt_face.bmp"), (euro, "chavez_camo_head.bmp")] {
            let textures = part_textures(&model, path.parent().unwrap(), Some(&chavez));
            let dir = path.parent().unwrap();
            for (part, texture) in model.parts.iter().zip(&textures) {
                match actor::face_slot(&part.material) {
                    Some(_) => assert_eq!(texture, face, "{}", path.display()),
                    None => assert_eq!(texture, &part.material),
                }
                assert!(texture_file(&texture_dir(dir, texture), texture).is_some(), "{}: no file for {texture}", path.display());
            }
            assert!(textures.iter().any(|t| t == face), "{}: a face patch", path.display());
            assert!(textures.iter().any(|t| t.to_ascii_lowercase().contains("_armpatch")), "{}: an arm patch", path.display());
        }
        // The face is among the faces
        assert_eq!(texture_dir(Path::new("data/character/team_hrt"), "chavez_hrt_face.bmp"), PathBuf::from(FACES));
    }

    // The airport's terrorists (TER_hz_v2_03) name eye, lip and hair textures the data does not
    // have (TER_hz_v2_*; the files are ter_hz_2_*), and the construction worker hostages
    // (HOS_hsm_construction_v2) eyes and lips (hsm_plant_2_*). A texture an actor names that
    // is not found is not put on: the part keeps the model's own. The ones the data has
    // (the terrorist's chest, the worker's chest and hair) still go on.
    #[test]
    fn an_actor_texture_that_is_not_found_leaves_the_models_own() {
        let cases = [
            ("Ter", "TER_hz_a", "TER_hz_v2_03", "ter", &[("ter_hz_teyes.bmp", "ter_hz_teyes.bmp"), ("sam_elite_tlips_1.bmp", "sam_elite_tlips_1.bmp"), ("sam_elite_thair_1.bmp", "sam_elite_thair_1.bmp"), ("ter_hz_tchest_.bmp", "TER_hz_tchest_.bmp")][..]),
            ("HOS", "HOS_hsm_construction_a", "HOS_hsm_construction_v2", "hst", &[("hsm_plant_heyes.BMP", "hsm_plant_heyes.BMP"), ("hsm_plant_hlips.BMP", "hsm_plant_hlips.BMP"), ("hsm_plant_hhair.BMP", "hsm_plant_hhair.bmp")][..]),
        ];
        for (folder, model_name, actor_name, ext, expected) in cases {
            let (Some(path), Some(actor)) = (
                find_file(&Path::new("data/character").join(folder), model_name, "crp"),
                find_file(Path::new("data/actor"), actor_name, ext).and_then(|p| actor::read(&p).ok()),
            ) else {
                eprintln!("skipping: no game data");
                return;
            };
            let model = crp::read(&path).unwrap();
            let dir = path.parent().unwrap();
            let textures = part_textures(&model, dir, Some(&actor));
            for (part, texture) in model.parts.iter().zip(&textures) {
                // Every part wears a texture that is in the data
                assert!(texture_file(&texture_dir(dir, texture), texture).is_some(), "{model_name} with {actor_name}: no file for {texture} on {}", part.material);
                let own = Path::new(&part.material).file_name().unwrap().to_string_lossy().to_string();
                if let Some(&(_, wears)) = expected.iter().find(|(o, _)| o.eq_ignore_ascii_case(&own)) {
                    assert!(texture.eq_ignore_ascii_case(wears) || Path::new(texture).file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(wears)), "{model_name} with {actor_name}: {own} wears {texture}, not {wears}");
                }
            }
        }
    }

    // Every operative of every plan wears a uniform the game has, the most detailed of its
    // models, which fits a skeleton, and shows their own face on its face patch
    #[test]
    fn every_plan_operative_resolves_its_uniform_and_face() {
        let Ok(dir) = std::fs::read_dir("data/plan") else {
            eprintln!("skipping: data/plan not found");
            return;
        };
        let mut plans: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pln"))).collect();
        // The folder holds case-variant links of the same files
        plans.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        plans.dedup_by_key(|p| p.to_string_lossy().to_lowercase());
        let (mut checked, mut bad, mut absent) = (0, Vec::new(), Vec::new());
        let mut models: HashMap<PathBuf, Option<Crp>> = HashMap::new();
        for path in &plans {
            let Ok(plan) = crate::plan::read(path) else { continue };
            for m in &plan.members {
                checked += 1;
                let look = m.look();
                let (model, actor) = dress_operative(&look);
                let who = format!("{} {} ({} {:?})", path.file_name().unwrap().to_string_lossy(), m.name, look.uniform, look.models.first());
                // Black Thorn's urban uniform (team_hrt/urban_*) and the mod-only John Clark are
                // named by plans but not in the game's data at all: those are listed, not failed
                let Some(model) = model else { absent.push(format!("model {}/{}", look.uniform, look.models.first().map_or("", |m| m.as_str()))); continue };
                let Some(actor) = actor else { absent.push(format!("actor {}", look.actor)); continue };
                let crp = models.entry(model.clone()).or_insert_with(|| load_model(&model).filter(|(_, r)| r.is_some()).map(|(c, _)| c));
                let Some(crp) = crp else { bad.push(format!("{who}: {} does not load with its skeleton", model.display())); continue };
                let faces: Vec<String> = part_textures(crp, model.parent().unwrap_or(Path::new(".")), Some(&actor)).into_iter().zip(&crp.parts)
                    .filter(|(_, p)| actor::face_slot(&p.material).is_some()).map(|(t, _)| t).collect();
                if faces.is_empty() {
                    bad.push(format!("{who}: no face patch"));
                }
                for f in faces {
                    if actor::find_face_textures(Path::new(FACES), &f).is_none() {
                        bad.push(format!("{who}: face {f} not found"));
                    }
                }
            }
        }
        eprintln!("{checked} operatives of {} plans, {} wrong, {} wearing what the data lacks", plans.len(), bad.len(), absent.len());
        absent.sort();
        absent.dedup();
        for a in &absent {
            eprintln!("  lacking {a}");
        }
        assert!(absent.len() <= 4, "{} kinds of uniform or actor lacking", absent.len());
        for b in bad.iter().take(20) {
            eprintln!("  {b}");
        }
        assert!(checked > 2000, "only {checked} operatives");
        assert!(bad.is_empty(), "{} operatives wrong", bad.len());
    }

    // The lens of the grey uniform's goggles is "hrt_m_glass.BMP"; the older uniforms name it
    // "hrt_m_glass.tga", which the game keeps as TGAHRT_M_glass.rsb
    #[test]
    fn a_lens_finds_its_texture_under_either_name() {
        let dir = Path::new("data/character/team_hrt");
        if !dir.exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let bmp = texture_file(dir, "hrt_m_glass.BMP").expect("the .BMP lens");
        assert!(bmp.file_stem().unwrap().to_string_lossy().eq_ignore_ascii_case("hrt_m_glass"));
        let tga = texture_file(dir, "hrt_m_glass.tga").expect("the .tga lens");
        assert!(tga.file_stem().unwrap().to_string_lossy().eq_ignore_ascii_case("tgahrt_m_glass"));
    }

    #[test]
    fn a_terrorists_wounds_follow_the_difficulty_and_a_hostages_do_not() {
        use crate::mission::Difficulty::{Easy, Hard, Medium};
        assert_eq!([Easy, Medium, Hard].map(|d| wound_limit(30.0, true, d)), [1, 1, 2]);
        assert_eq!([Easy, Medium, Hard].map(|d| wound_limit(70.0, true, d)), [2, 3, 3]);
        assert_eq!([Easy, Medium, Hard].map(|d| wound_limit(35.0, false, d)), [2, 2, 2]);
        assert_eq!(wound_limit(35.0, true, Easy), 1);
    }

    #[test]
    fn a_version_5_cap_counts_the_players_point() {
        assert_eq!(v5_npc_limit(2, 3, Some(0)), 1);
        assert_eq!(v5_npc_limit(3, 3, Some(5)), 3);
        assert_eq!(v5_npc_limit(0, 3, Some(0)), 0);
        assert_eq!(v5_npc_limit(5, 3, None), 3);
    }
    use crate::collision::{Params, Player};
    use crate::mission::{self, Difficulty};

    /// Six of a team at one start place on an open floor, heading 64 (facing +x), by `rule`, with rooms by `room_of`
    fn six_at_one_place(at_node: bool, rule: bool, room_of: &dyn Fn(V3) -> Option<u32>) -> Option<Vec<Npc>> {
        let mut characters = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
        let mut team = mission::teams(Path::new("data/map/rm01/rm01.map"), Difficulty::Medium)?.1.into_iter().find(|t| t.terrorists && !t.members.is_empty())?;
        team.members = vec![team.members[0].clone(); 6];
        team.starts = vec![([0.0; 3], 64.0)];
        team.at_node = at_node;
        let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, 2000.0], [50.0, 200.0, 2004.0]));
        let setting = mission::Setting { file_starts: rule, ..mission::Setting::default() };
        Some(place_terrorists_in(&[team], 7, &setting, room_of, &world, &mut characters))
    }

    /// Where each was placed and which way he faces
    fn stood(npcs: &[Npc]) -> Vec<(i32, i32, i32)> {
        npcs.iter().map(|n| (n.pos[0].round() as i32, n.pos[2].round() as i32, n.yaw.round() as i32)).collect()
    }

    // The original's file: the table of the player's teams, turned by the heading, each man facing it
    #[test]
    fn a_teams_terrorists_start_in_file_behind_their_place_facing_its_heading() {
        let Some(npcs) = six_at_one_place(false, true, &|_| None) else { return };
        let spots: Vec<(i32, i32, i32)> = (0..6).map(|c| {
            let p = crate::plan::file_point([0.0; 3], 64, c);
            (p[0].round() as i32, p[2].round() as i32, 90)
        }).collect();
        assert_eq!(stood(&npcs), spots);
        assert_eq!(spots[1], (-80, 0, 90), "behind a man facing +x");
        assert!(npcs.iter().all(|n| n.mission_start == Some([0.0; 3])));
    }

    // A spot in another room than the start's is passed over, its place used up
    #[test]
    fn a_terrorists_spot_in_another_room_is_passed_over() {
        let rooms = |p: V3| Some(if p[0] < -100.0 { 2 } else { 1 });
        let Some(npcs) = six_at_one_place(false, true, &rooms) else { return };
        let want: Vec<(i32, i32, i32)> = [0, 1, 4, 5, 10, 11].iter().map(|&c| {
            let p = crate::plan::file_point([0.0; 3], 64, c);
            (p[0].round() as i32, p[2].round() as i32, 90)
        }).collect();
        assert_eq!(stood(&npcs), want);
    }

    // With the rule off, and for a hunt's men at their own points, side by side as before
    #[test]
    fn without_the_rule_or_on_their_own_points_terrorists_stand_side_by_side() {
        let Some(off) = six_at_one_place(false, false, &|_| None) else { return };
        let across: Vec<(i32, i32, i32)> = (0..6).map(|k| (0, ((2.5 - k as f32) * 70.0).round() as i32, 90)).collect();
        assert_eq!(stood(&off), across);
        assert_eq!(stood(&six_at_one_place(true, true, &|_| None).unwrap()), across);
    }

    // The draws are as they were: the same place of a team's is picked with the rule and without
    #[test]
    fn the_file_takes_no_draw_from_the_choice_of_start_place() {
        let Some(mut characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Some((_, mut teams)) = mission::teams(Path::new("data/map/rm01/rm01.map"), Difficulty::Medium) else { return };
        for team in &mut teams {
            team.starts = (0..4).map(|k| ([k as f32 * 500.0, 0.0, 0.0], 0.0)).collect();
        }
        let world = CollisionWorld::floor_with_door(0.0, 9000.0, &[], ([-50.0, 0.0, 8000.0], [50.0, 200.0, 8004.0]));
        let mut picked = |rule| {
            let setting = mission::Setting { file_starts: rule, ..mission::Setting::default() };
            place_terrorists_in(&teams, 11, &setting, &|_| None, &world, &mut characters).iter().map(|n| n.mission_start).collect::<Vec<_>>()
        };
        assert_eq!(picked(true), picked(false));
    }

    #[test]
    fn every_missions_terrorists_stand_on_a_floor_clear_of_the_walls_dressed_by_their_kit() {
        let Some(mut characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let (mut placed, mut in_walls, mut sidearms) = (0, Vec::new(), 0);
        for level in 1..=19 {
            let map_path = format!("data/map/rm{level:02}/rm{level:02}.map");
            let Some((_, teams)) = mission::teams(Path::new(&map_path), Difficulty::Medium) else { continue };
            let level_map = crate::map::read(Path::new(&map_path)).unwrap();
            let world = CollisionWorld::from_map(&level_map, Params::default());
            let npcs = place_terrorists(&teams, 7, &mission::Setting::default(), &world, &mut characters);
            let members: Vec<_> = teams.iter().flat_map(|t| &t.members).collect();
            assert_eq!(npcs.len(), members.len());
            for (n, m) in npcs.iter().zip(&members) {
                assert_eq!(n.stance, Some(m.stance));
                // Some carry nothing, as a security guard lying dead on rm01
                assert_eq!(n.weapon.is_some(), dress(m).0.weapon.is_some(), "rm{level:02}: {}", m.name);
                if let (Some(side), Some(mind)) = (dress(m).0.sidearm, &n.mind) {
                    assert!(mind.sidearm.is_some(), "rm{level:02}: {} has no {}", m.name, side.0);
                    sidearms += 1;
                }
                let body = &characters.bodies[n.body.unwrap_or_else(|| panic!("rm{level:02}: {} wears no model of their own", m.name))];
                assert!(body.rig.is_some(), "{}", m.kit);
                for (dir, t) in &body.textures {
                    let t = Path::new(t);
                    let ext = if t.extension().is_some_and(|e| e.eq_ignore_ascii_case("tga")) { "tga" } else { "rsb" };
                    assert!(find_file(dir, &t.file_stem().unwrap().to_string_lossy(), ext).is_some(), "{} has no {}", dir.display(), t.display());
                }
            }
            for n in &npcs {
                let floor = world.ground_at(n.pos[0], n.pos[2], n.floor + 1.0);
                assert!(floor.is_some_and(|f| (f - n.floor).abs() < 1.0), "rm{level:02}: no floor under {:?}", n.pos);
                let feet = Player::new([n.pos[0], n.floor, n.pos[2]]);
                if world.wall_clearance(&feet) < -5.0 {
                    in_walls.push(format!("rm{level:02} {:?}", n.pos));
                }
                placed += 1;
            }
        }
        assert!(placed == 0 || in_walls.len() * 50 < placed, "{} of {placed} in walls: {in_walls:?}", in_walls.len());
        assert!(placed == 0 || sidearms > 0, "no one carries a sidearm");
    }

    /// A double killhouse: a squatting terrorist stood 49 units off a wall, and his legs
    /// and rifle came out of it into the next room, where bullets hit them
    #[test]
    fn no_terrorist_of_the_double_killhouse_has_his_body_or_gun_through_a_wall() {
        let map = Path::new("data/map/m00/killhouse_multiple.MAP");
        let mission = Path::new("data/mission/m00_rc_double_room_2.mis");
        let Some(mut characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        if !map.exists() || !mission.exists() {
            return;
        }
        let teams = mission::read(mission).unwrap();
        let setting = mission::setting(mission);
        let world = CollisionWorld::from_map(&crate::map::read(map).unwrap(), Params::default());
        let mut through = Vec::new();
        for seed in 0..40 {
            for n in place_terrorists(&teams, seed, &setting, &world, &mut characters) {
                if let Some((depth, _)) = poke_into_walls(&characters, &world, &n).filter(|(d, _)| *d > 5.0) {
                    through.push(format!("seed {seed}: {} at {:?} by {depth:.0}", n.name, n.pos));
                }
            }
        }
        assert!(through.is_empty(), "{through:?}");
    }

    /// A Terrorist Hunt on cl01: a terrorist shot on the stairs fell with his head and
    /// body through the stairwell's wall, into the corridor on the other side. However he falls,
    /// and whichever way he faces, his body comes to lie clear of the walls.
    #[test]
    fn a_terrorist_killed_on_the_cl01_stairs_lies_clear_of_the_walls() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        if !map.exists() {
            return;
        }
        let world = CollisionWorld::from_map(&crate::map::read(map).unwrap(), Params::default());
        let (x, z) = (24896.0, 32004.0);
        let floor = world.ground_at(x, z, 33497.0 + 20.0).unwrap();
        let mut through = Vec::new();
        for motion in STANDING_FALLS {
            for k in 0..8 {
                let yaw = 276.0 + 45.0 * k as f32;
                let mut npc = Npc { pos: [x, floor, z], floor, yaw, stance: Some(Stance::Stand), ..Npc::default() };
                npc.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                lay_down(&characters, &world, &mut npc);
                if let Some((depth, _)) = corpse_through_walls(&characters, &world, &npc, 1).filter(|(d, _)| *d > CORPSE_POKE) {
                    let NpcState::Dead { motion: fell, .. } = npc.health.state else { unreachable!() };
                    through.push(format!("{motion} facing {yaw}: {fell} facing {} at {:?}, {depth:.0} through", npc.yaw, npc.pos));
                }
            }
        }
        assert!(through.is_empty(), "{} of {}: {through:#?}", through.len(), STANDING_FALLS.len() * 8);
        // In the open, in the embassy's hall, a fall is left as it was
        let at = [25860.0, 32767.0, 32316.7];
        let mut npc = Npc { pos: at, floor: at[1], yaw: 194.0, stance: Some(Stance::Stand), ..Npc::default() };
        npc.health.state = NpcState::Dead { motion: "thdu_1", start: 3.0 };
        lay_down(&characters, &world, &mut npc);
        assert_eq!((npc.pos, npc.yaw, npc.health.state), (at, 194.0, NpcState::Dead { motion: "thdu_1", start: 3.0 }));
    }

    #[test]
    fn a_terrorist_killed_on_the_cl11_stairs_rests_on_the_steps() {
        let map = Path::new("data/map/cl11/cl11.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        if !map.exists() {
            return;
        }
        let world = CollisionWorld::from_map(&crate::map::read(map).unwrap(), Params::default());
        // A spot on the stair between two floors, where a body falling down the steps floated
        let (x, z) = (31217.0, 31395.0);
        let floor = world.ground_at(x, z, 33047.0 + 20.0).unwrap();
        let (mut floated, mut wrong) = (0, Vec::new());
        for motion in STANDING_FALLS {
            for k in 0..8 {
                let yaw = 45.0 * k as f32;
                let mut npc = Npc { pos: [x, floor, z], floor, yaw, stance: Some(Stance::Stand), ..Npc::default() };
                npc.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                let Some(before) = float_over_floor(&characters, &world, &npc) else { continue };
                rest_on_floor(&characters, &world, &mut npc);
                let after = float_over_floor(&characters, &world, &npc).unwrap();
                if before > REST_SLACK && before <= REST_MOST {
                    floated += 1;
                    if after.abs() > 0.05 || npc.floor != floor - before {
                        wrong.push(format!("{motion} facing {yaw}: {before:.1} over, {after:.1} after"));
                    }
                } else if npc.floor != floor {
                    wrong.push(format!("{motion} facing {yaw}: {before:.1} over, moved to {}", npc.floor));
                }
            }
        }
        assert!(floated > 0, "no fall floats here");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Milliseconds of this thread's own time: what it has cost, whatever else the machine runs
    /// (the suite runs its tests side by side)
    #[cfg(target_os = "linux")]
    fn thread_ms() -> f32 {
        #[repr(C)]
        struct Timespec {
            sec: i64,
            nsec: i64,
        }
        unsafe extern "C" {
            fn clock_gettime(clock: i32, at: *mut Timespec) -> i32;
        }
        const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
        let mut t = Timespec { sec: 0, nsec: 0 };
        unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut t) };
        t.sec as f32 * 1000.0 + t.nsec as f32 / 1e6
    }

    #[cfg(not(target_os = "linux"))]
    fn thread_ms() -> f32 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32() * 1000.0
    }

    /// Laying a body down is done in the tick it dies in: in the cl01 stairwell, where nearly
    /// every fall has to be tried, it costs no more than 8 ms of the build machine's time,
    /// whichever fall and facing (each case timed in its thread's own time, at its best of five
    /// runs, so the tests running beside it do not count)
    #[test]
    fn laying_a_terrorist_down_in_the_cl01_stairwell_takes_at_most_8_ms() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(characters) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        if !map.exists() {
            return;
        }
        let world = CollisionWorld::from_map(&crate::map::read(map).unwrap(), Params::default());
        let mut times: Vec<(f32, String)> = Vec::new();
        // At (24880, 31990), 48 units off the stairwell's wall, no fall of the 21 lies clear
        // every way: there a body only has to lie no deeper than the fall it was given
        let (mut through, mut cramped) = (Vec::new(), Vec::new());
        for (x, z) in [(24896.0, 32004.0), (24880.0, 31990.0), (24910.0, 32030.0)] {
            let floor = world.ground_at(x, z, 33497.0 + 20.0).unwrap();
            for motion in STANDING_FALLS {
                for k in 0..8 {
                    let yaw = 276.0 + 45.0 * k as f32;
                    let mut npc = Npc { pos: [x, floor, z], floor, yaw, stance: Some(Stance::Stand), ..Npc::default() };
                    npc.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                    let mut fastest = f32::MAX;
                    let mut laid = npc.clone();
                    for _ in 0..5 {
                        laid = npc.clone();
                        let t = thread_ms();
                        lay_down(&characters, &world, &mut laid);
                        fastest = fastest.min(thread_ms() - t);
                    }
                    times.push((fastest, format!("({x}, {z}) {motion} facing {yaw}")));
                    // Never deeper than the fall it was given; clear where any fall is
                    let depth = |n: &Npc| corpse_through_walls(&characters, &world, n, 1).map_or(0.0, |(d, _)| d);
                    let (given, now) = (depth(&npc), depth(&laid));
                    let NpcState::Dead { motion: fell, .. } = laid.health.state else { unreachable!() };
                    let case = format!("({x}, {z}) {motion} facing {yaw}: {fell} facing {} at {:?}, {now:.0} through, given {given:.0}", laid.yaw, laid.pos);
                    if now > CORPSE_POKE {
                        cramped.push(case.clone());
                    }
                    if now > CORPSE_POKE && (now > given || x != 24880.0) {
                        through.push(case);
                    }
                }
            }
        }
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (median, worst) = (times[times.len() / 2].0, times.last().unwrap());
        println!("lay_down over {} stairwell cases: median {median:.2} ms, worst {:.2} ms ({}); {} still through a wall: {:?}", times.len(), worst.0, worst.1, cramped.len(), cramped.first());
        assert!(through.is_empty(), "{through:#?}");
        assert!(worst.0 <= 8.0, "worst {:.2} ms ({}), median {median:.2} ms", worst.0, worst.1);
    }

    #[test]
    fn a_terrorist_holds_fires_and_reloads_as_its_weapon_has_it() {
        use super::super::terrorist::arms;
        let read = |f: &str| crate::weapon::read(&Path::new("data/kit").join(f)).ok();
        let Some(ak) = read("tw_ak47.wpn") else { return };
        assert_eq!((arms(&ak).hold, arms(&ak).fire, arms(&ak).reload), (["rwru_l1", "rwrc_l1"], ["rwru_l9", "rwrc_l9"], Some(["ter_mag_change", "twm_mp3"])));
        // An Uzi is held and reloaded as a pistol is
        let uzi = read("tw_uzi.wpn").unwrap();
        assert_eq!((arms(&uzi).hold, arms(&uzi).fire, arms(&uzi).reload), (["rwru_p1", "rwrc_p1"], ["rwru_p9", "rwrc_p9"], Some(["ter_pis_mag_change", "mg_w1_cr"])));
        assert_eq!(arms(&read("sw_de357.wpn").unwrap()), arms(&uzi));
        assert_eq!(arms(&read("tw_dragunov.wpn").unwrap()), arms(&ak));

        // In the game: the weapons that are held alike share their motions, all of them there
        let Some(mut chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let [ak, ak74, pistol] = ["tw_ak47.wpn", "tw_ak74.wpn", "sw_de357.wpn"].map(|w| chars.add_weapon(w));
        assert_eq!(chars.weapon_arms[ak.unwrap()], chars.weapon_arms[ak74.unwrap()]);
        assert_ne!(chars.weapon_arms[ak.unwrap()], chars.weapon_arms[pistol.unwrap()]);
        for (_, set) in &chars.arm_sets {
            assert!(set.idle.is_some() && set.crouch_idle.is_some() && set.fire.is_some() && set.crouch_fire.is_some() && set.reload.is_some() && set.crouch_reload.is_some());
        }
        // A reload takes as long as its motion
        let pistol_reload = chars.reload_seconds(pistol, false).unwrap();
        assert_eq!(pistol_reload, load_motion("ter_pis_mag_change").unwrap().frames as f32 / 30.0);
        assert!(chars.reload_seconds(None, false).is_none());

        // Aiming with a pistol is not aiming with a rifle, and reloading is neither
        let npc = |weapon: Option<usize>, reload: Option<f32>| Npc { weapon, reload, aiming: true, stance: Some(crate::mission::Stance::Stand), ..Npc::default() };
        let bones = |n: &Npc| chars.bones(n, 10.0, 1.0, 0.0).unwrap();
        let hand = |b: &Vec<crate::skeleton::Transform>| format!("{:?}", b[b.len() / 2]);
        let (rifle, handgun, reloading) = (bones(&npc(ak, None)), bones(&npc(pistol, None)), bones(&npc(ak, Some(0.5))));
        assert_ne!(hand(&rifle), hand(&handgun));
        assert_ne!(hand(&rifle), hand(&reloading));
    }

    #[test]
    fn a_shell_goes_on_a_characters_arms_alone_standing_and_walking() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Some(skel) = chars.rig.as_ref().map(|r| &r.skeleton) else { return };
        for (walking, crouched) in [(false, false), (false, true), (true, false)] {
            let stance = Some(if crouched { crate::mission::Stance::Squat } else { crate::mission::Stance::Stand });
            let npc = |reload: Option<f32>| Npc { reload, reload_shell: true, aiming: true, walking, stance, ..Npc::default() };
            let (plain, loading) = (chars.bones(&npc(None), 10.0, 1.0, 0.0).unwrap(), chars.bones(&npc(Some(0.5)), 10.0, 1.0, 0.0).unwrap());
            let at = |name: &str| skel.bones.iter().position(|b| b.name == name).unwrap();
            for name in ["Hips", "Chest", "Head", "LeftFoot", "RightFoot"] {
                assert_eq!(format!("{:?}", plain[at(name)]), format!("{:?}", loading[at(name)]), "walking {walking} crouched {crouched}: {name}");
            }
            for name in ["LeftHand", "RightHand"] {
                assert_ne!(format!("{:?}", plain[at(name)]), format!("{:?}", loading[at(name)]), "walking {walking} crouched {crouched}: {name}");
            }
        }
    }

    #[test]
    fn a_dead_terrorist_drops_its_weapon_flat_on_the_floor_by_its_hand() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Some(hand) = chars.rig.as_ref().and_then(|r| r.skeleton.bones.iter().position(|b| b.name == "RightHand")) else { return };
        let off = skeleton::Transform { rot: [0.0, 0.0, 0.0, 1.0], pos: [0.0; 3] };
        let mut npc = Npc::default();
        // Alive, and a moment into its fall, it holds it
        assert!(chars.dropped_weapon(&npc, 5.0, 1.0, hand, &off).is_none());
        npc.health.state = NpcState::Dead { motion: "thdu_1", start: 2.0 };
        assert!(chars.dropped_weapon(&npc, 2.0 + DROP_AFTER / 2.0, 1.0, hand, &off).is_none());
        // Then it lies on its side, level, where the hand was, and stays there
        let m = chars.dropped_weapon(&npc, 2.0 + DROP_AFTER, 1.0, hand, &off).unwrap();
        assert_eq!(chars.dropped_weapon(&npc, 30.0, 1.0, hand, &off), Some(m));
        let hand_at = chars.bones(&npc, 2.0 + DROP_AFTER, 1.0, 0.0).unwrap()[hand].pos;
        assert_eq!(([m[0], m[1], m[2]], m[13]), ([0.0, 1.0, 0.0], LIE));
        assert!(m[5].abs() < 1e-6 && (m[4] * m[4] + m[6] * m[6] - 1.0).abs() < 1e-4, "the barrel is not level: {m:?}");
        assert_eq!((m[12], m[14]), (hand_at[0], hand_at[2]));
    }

    #[test]
    fn a_fall_lasts_its_frames_at_a_frame_to_each_003_seconds_and_half_that_at_double_speed() {
        let terrorist = Npc { terrorist: true, ..Npc::default() };
        let rule = FallClock { speed: 1.0, fps: FALL_FPS, motion_clock: false, crouched_hostages: false, walker_arms: false, gesture_arms: false };
        let frames = 60.0;
        // Frames x 0.03 s at 1x, half of it at 2x
        assert!((fall_after(&terrorist, frames, rule) - frames * 0.03).abs() < 1e-4);
        assert!((fall_after(&terrorist, frames, FallClock { speed: 2.0, ..rule }) - frames * 0.015).abs() < 1e-4);
        assert!((fall_frame(&terrorist, 1.0 + frames * 0.03, 1.0, rule) - frames).abs() < 1e-3);
        // Before version 60 (a bare speed): 30 frames a second, a tenth slower
        assert!((fall_after(&terrorist, frames, 1.0) - 2.0).abs() < 1e-4);
        assert!((fall_after(&terrorist, frames, 2.0) - 1.0).abs() < 1e-4);
        // A hostage keeps the motion's pace whatever the setting
        let hostage = Npc { terrorist: false, ..terrorist };
        assert!((fall_after(&hostage, frames, FallClock { speed: 2.0, ..rule }) - frames * 0.03).abs() < 1e-4);
    }

    #[test]
    fn fall_rate_is_one_for_hostages_and_operatives_and_the_setting_for_terrorists() {
        let hostage = Npc { terrorist: false, ..Npc::default() };
        let terrorist = Npc { terrorist: true, ..Npc::default() };
        assert_eq!(fall_rate(&hostage, 2.0), 1.0);
        assert_eq!(fall_rate(&terrorist, 2.0), 2.0);
        assert_eq!(fall_rate(&terrorist, 1.0), 1.0);
        // A character placed from a terrorists' team is one, armed or not, and a hostage is not
        assert!(!Npc::default().terrorist);
    }

    #[test]
    fn a_terrorists_fall_ends_sooner_at_double_speed() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let motion = "thdu_1";
        let n = chars.frames(motion);
        assert!(n > 10.0, "{motion} is {n} frames");
        let start = 2.0;
        let mut npc = Npc { stance: Some(Stance::Stand), terrorist: true, ..Npc::default() };
        npc.health.state = NpcState::Dead { motion, start };
        let posed = |n: &Npc, t: f32, falls: f32| format!("{:?}", chars.bones(n, t, falls, 0.0).unwrap());
        // The last frame of the fall: the body as it lies once it is over
        let mut over = npc.clone();
        over.health.state = NpcState::Dead { motion, start: LONG_DEAD };
        let last = posed(&over, 0.0, 1.0);
        // At twice the motion's pace it lies still at start + N/60, half the fall's own time
        assert_eq!(posed(&npc, start + n / 60.0, 2.0), last);
        // At the motion's own pace it is then halfway down, and lies still at start + N/30
        assert_ne!(posed(&npc, start + n / 60.0, 1.0), last);
        assert_eq!(posed(&npc, start + n / 30.0, 1.0), last);
        // A hostage falls at the motion's own pace, whatever the setting
        let hostage = Npc { terrorist: false, ..npc.clone() };
        assert_ne!(posed(&hostage, start + n / 60.0, 2.0), last);
        assert_eq!(posed(&hostage, start + n / 60.0, 2.0), posed(&npc, start + n / 60.0, 1.0));
        // The weapon drops at the same point of the fall, so half as soon
        let Some(hand) = chars.rig.as_ref().and_then(|r| r.skeleton.bones.iter().position(|b| b.name == "RightHand")) else { return };
        let off = skeleton::Transform { rot: [0.0, 0.0, 0.0, 1.0], pos: [0.0; 3] };
        assert!(chars.dropped_weapon(&npc, start + DROP_AFTER / 2.0 - 0.01, 2.0, hand, &off).is_none());
        let fast = chars.dropped_weapon(&npc, start + DROP_AFTER / 2.0, 2.0, hand, &off).unwrap();
        let slow = chars.dropped_weapon(&npc, start + DROP_AFTER, 1.0, hand, &off).unwrap();
        assert!(fast.iter().zip(&slow).all(|(a, b)| (a - b).abs() < 1e-3), "{fast:?} is not {slow:?}");
    }

    /// The pool under a terrorist who fell twice as fast starts two frames before the end of his
    /// sped-up fall, and the body settles (with `corpse_settle`) in the tick that reaches its end:
    /// both by the same clock as the drawn body (`a_terrorists_fall_ends_sooner_at_double_speed`)
    #[test]
    fn the_pool_and_the_settle_start_at_the_scaled_fall_end() {
        use crate::collision::{CollisionWorld, Params};
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let motion = "thdu_1";
        let n = chars.frames(motion);
        let level = std::rc::Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = Npc { pos: [0.0, 0.0, 300.0], stance: Some(Stance::Stand), terrorist: true, ..Npc::default() };
        let mut sim = crate::sim::Sim::new(level, world, config, Some(chars), vec![npc]);
        sim.corpse_settle = true;
        sim.death_fall_speed = 2.0;
        let start = sim.time;
        let body = &mut sim.npcs[0];
        body.health.hp = 0.0;
        body.health.zone = 1;
        body.health.state = NpcState::Dead { motion, start };
        let end = start + n / 60.0;
        {
            let chars = sim.characters.as_ref().unwrap();
            let mut pools = crate::blood::Pools::default();
            let pool_at = start + (n - crate::blood::FRAMES_BEFORE_END) / 60.0;
            pools.update(&sim.npcs, pool_at - 0.001, true, sim.death_fall_speed, &|m| chars.frames_of(m), &|_, _, _| None, &|at, _| vec![vec![at]]);
            assert!(pools.pools.is_empty(), "a pool before the fall is nearly over");
            pools.update(&sim.npcs, pool_at, true, sim.death_fall_speed, &|m| chars.frames_of(m), &|_, _, _| None, &|at, _| vec![vec![at]]);
            assert_eq!(pools.pools.len(), 1);
            assert!((pools.pools[0].born - pool_at).abs() < 1e-4, "born at {}, not {pool_at}", pools.pools[0].born);
        }
        while !sim.npcs[0].rested {
            assert!(sim.time < end, "the body settled only at {}, after its fall ended at {end}", sim.time);
            sim.tick(&[], crate::sim::TICK);
        }
        assert!(sim.time >= end - 1e-4, "the body settled at {}, before its fall ended at {end}", sim.time);
    }

    // Each placed character keeps its mission start point and the feet it was put at, so a
    // dump can say how far it has gone from either (a terrorist found inside a prop)
    #[test]
    fn placed_characters_keep_their_start_point_and_where_they_were_put() {
        let Some(mut characters) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let map_path = "data/map/rm01/rm01.map";
        let Some((_, teams)) = crate::mission::teams(std::path::Path::new(map_path), crate::mission::Difficulty::Medium) else { return };
        let world = crate::collision::CollisionWorld::from_map(&crate::map::read(std::path::Path::new(map_path)).unwrap(), crate::collision::Params::default());
        let npcs = place_terrorists(&teams, 7, &crate::mission::Setting::default(), &world, &mut characters);
        let starts: Vec<V3> = teams.iter().filter(|t| !t.starts.is_empty()).flat_map(|t| t.starts.iter().map(|s| s.0)).collect();
        assert!(!npcs.is_empty());
        for n in &npcs {
            let start = n.mission_start.expect("a placed character keeps its start point");
            assert!(starts.contains(&start), "{}: {start:?} is not one of its team's start points", n.name);
            assert_eq!(n.placed_at, Some([n.pos[0], n.floor, n.pos[2]]), "{}", n.name);
        }
        assert_eq!(Npc::default().placed_at, None);
    }
}

/// The turns a fitted fall lays over a body's limbs, on a skeleton made up for them
#[cfg(test)]
pub(crate) mod limb_tests {
    use super::*;
    use crate::skeleton::Bone;

    /// (name, parent, bind position): a standing person facing +z, arms out to the sides
    const BONES: [(&str, Option<&str>, V3); 18] = [
        ("Hips", None, [0.0, 100.0, 0.0]), ("Chest", Some("Hips"), [0.0, 130.0, 0.0]),
        ("Neck", Some("Chest"), [0.0, 160.0, 0.0]), ("Head", Some("Neck"), [0.0, 175.0, 0.0]),
        ("RightCollar", Some("Chest"), [-10.0, 155.0, 0.0]), ("RightUpArm", Some("RightCollar"), [-20.0, 155.0, 0.0]),
        ("RightLowArm", Some("RightUpArm"), [-45.0, 155.0, 0.0]), ("RightHand", Some("RightLowArm"), [-70.0, 155.0, 0.0]),
        ("LeftCollar", Some("Chest"), [10.0, 155.0, 0.0]), ("LeftUpArm", Some("LeftCollar"), [20.0, 155.0, 0.0]),
        ("LeftLowArm", Some("LeftUpArm"), [45.0, 155.0, 0.0]), ("LeftHand", Some("LeftLowArm"), [70.0, 155.0, 0.0]),
        ("RightUpLeg", Some("Hips"), [-10.0, 95.0, 0.0]), ("RightLowLeg", Some("RightUpLeg"), [-10.0, 50.0, 0.0]),
        ("RightFoot", Some("RightLowLeg"), [-10.0, 10.0, 0.0]), ("LeftUpLeg", Some("Hips"), [10.0, 95.0, 0.0]),
        ("LeftLowLeg", Some("LeftUpLeg"), [10.0, 50.0, 0.0]), ("LeftFoot", Some("LeftLowLeg"), [10.0, 10.0, 0.0]),
    ];
    /// Every bone's reach is 0.85 of this
    const SPAN: f32 = 20.0;
    const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    /// `puppet` a bullet can strike, standing: a sheet between its hips, head and hands, facing along its line of sight
    pub(crate) fn solid_puppet() -> Characters {
        let mut c = puppet(&[("idle", 10)]);
        c.idle = "idle".to_string();
        let at = |name: &str, side: usize| 2 * BONES.iter().position(|b| b.0 == name).unwrap() as u32 + side as u32;
        let triangles = vec![[at("Hips", 0), at("Hips", 1), at("LeftHand", 0)], [at("Hips", 1), at("RightHand", 1), at("LeftHand", 0)]];
        c.model.parts.push(crate::crp::Part { material: String::new(), corner_uvs: vec![[[0.0; 2]; 3]; triangles.len()], corner_normals: vec![[[0.0, 0.0, 1.0]; 3]; triangles.len()], blend: false, triangles });
        // (each bone's two points, about where it is bound)
        let crp::Skin { bone, local } = &mut c.rig.as_mut().unwrap().skin;
        *bone = (0..BONES.len()).flat_map(|b| [b, b]).collect();
        *local = (0..BONES.len()).flat_map(|_| [[SPAN, 0.0, 0.0], [-SPAN, 0.0, 0.0]]).collect();
        c
    }

    /// A cast of one made-up body, its motions each a standing pose of so many frames
    pub(crate) fn puppet(motions: &[(&str, u32)]) -> Characters {
        puppet_leaning(motions, &[])
    }

    /// `puppet`, whose motions named in `leaning` have the chest tilted forward 30 degrees
    fn puppet_leaning(motions: &[(&str, u32)], leaning: &[&str]) -> Characters {
        let bones: Vec<Bone> = BONES.iter().enumerate().map(|(i, &(name, parent, at))| Bone {
            name: name.to_string(), anim_index: i, bind_pos: at,
            parent: parent.and_then(|p| BONES.iter().position(|b| b.0 == p)),
        }).collect();
        let mut vertices = Vec::new();
        let mut groups = Vec::new();
        for b in &bones {
            let mut group = Vec::new();
            for side in [SPAN, -SPAN] {
                group.push((vertices.len() as u32, [side, 0.0, 0.0]));
                vertices.push([b.bind_pos[0] + side, b.bind_pos[1], b.bind_pos[2]]);
            }
            groups.push(group);
        }
        let model = Crp { name: "puppet".to_string(), vertices, parts: Vec::new(), groups };
        let key = crate::motion::Key { root: [0.0, 100.0, 0.0], rotations: vec![IDENTITY; BONES.len()] };
        let (s, c) = (15f32.to_radians().sin(), 15f32.to_radians().cos());
        let mut tilted = key.clone();
        tilted.rotations[1] = [s, 0.0, 0.0, c];
        let motions = motions.iter().map(|&(name, frames)| {
            let key = if leaning.contains(&name) { tilted.clone() } else { key.clone() };
            (name.to_string(), Motion { name: name.to_string(), frames, key_interval: 1, keys: vec![key], velocity: [0.0; 3] })
        }).collect();
        Characters {
            model, rig: Some(Rig { skeleton: Skeleton { bones }, skin: crp::Skin { bone: Vec::new(), local: Vec::new() } }),
            bodies: Vec::new(), weapons: Vec::new(), motions, idle: String::new(),
            player: crate::body::PlayerMotions::load(None, |_, _| None), arm_sets: Vec::new(), weapon_arms: Vec::new(), worn: HashMap::new(),
        }
    }

    fn reach_of(characters: &Characters, name: &str) -> f32 {
        let npc = Npc::default();
        let (model, rig) = characters.body(&npc);
        let rig = rig.unwrap();
        model.bone_reach(&rig.skeleton, rig.skeleton.bones.iter().position(|b| b.name == name).unwrap())
    }

    fn unit(v: V3) -> V3 {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }

    fn near(a: V3, b: V3, what: &str) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-3, "{what}: {a:?} against {b:?}");
        }
    }

    /// Fits the standing puppet at the origin over a floor `floor_at(x, z)` finds (None: none),
    /// every point in room 1
    fn fit(characters: &Characters, motion: &'static str, airborne: bool, floor_at: &dyn Fn(f32, f32) -> Option<f32>) -> Option<(f32, LimbTurns)> {
        let rooms_at = |_: V3| vec![1u32];
        let floor_in = |_: u32, p: V3| floor_at(p[0], p[2]).filter(|&y| y < p[1]);
        let rooms = FallRooms { rooms_at: &rooms_at, own: vec![1], floor_in: &floor_in, airborne, storey: None };
        let npc = Npc { stance: Some(Stance::Stand), ..Npc::default() };
        let reach = |bone: &str| reach_of(characters, bone);
        fit_to_floor(characters, &rooms, &npc, motion, 0.0, [0.0, 0.0], &reach)
    }

    #[test]
    fn the_reach_of_a_made_up_bone_is_what_it_was_made_with() {
        let c = puppet(&[("thdu_1", 40)]);
        // Where a bone's children stand across from it, the box is moved off the vertices' middle
        for name in ["Hips", "Chest", "Head", "RightHand", "LeftHand", "RightFoot", "LeftFoot"] {
            assert!((reach_of(&c, name) - 0.85 * SPAN).abs() < 1e-3, "{name}");
        }
        assert!((reach_of(&c, "RightLowArm") - 0.85 * 22.5).abs() < 1e-3);
    }

    #[test]
    fn each_fitted_bone_turns_the_joint_above_it_that_the_original_turns() {
        let c = puppet(&[("thdu_1", 40)]);
        let skeleton = &c.rig.as_ref().unwrap().skeleton;
        let parent = |n: &str| skeleton.bones[skeleton.bones.iter().position(|b| b.name == n).unwrap()].parent.map(|p| skeleton.bones[p].name.as_str());
        // The head turns the chest, two bones up; a foot the upper leg, two up; an elbow its
        // upper arm and a hand its lower arm, the bone above each
        assert_eq!((parent("Head"), parent("Neck"), LIMB_JOINTS[0]), (Some("Neck"), Some("Chest"), "Chest"));
        assert_eq!((parent("RightFoot"), parent("RightLowLeg"), LIMB_JOINTS[1]), (Some("RightLowLeg"), Some("RightUpLeg"), "RightUpLeg"));
        assert_eq!((parent("LeftFoot"), parent("LeftLowLeg"), LIMB_JOINTS[2]), (Some("LeftLowLeg"), Some("LeftUpLeg"), "LeftUpLeg"));
        assert_eq!((parent("RightLowArm"), LIMB_JOINTS[3]), (Some("RightUpArm"), "RightUpArm"));
        assert_eq!((parent("LeftLowArm"), LIMB_JOINTS[4]), (Some("LeftUpArm"), "LeftUpArm"));
        assert_eq!((parent("RightHand"), LIMB_JOINTS[5]), (Some("RightLowArm"), "RightLowArm"));
        assert_eq!((parent("LeftHand"), LIMB_JOINTS[6]), (Some("LeftLowArm"), "LeftLowArm"));
    }

    #[test]
    fn a_fall_ending_over_one_floor_is_not_turned_and_its_hips_are_lifted_onto_it() {
        let c = puppet(&[("thdu_1", 40)]);
        let (lift, turns) = fit(&c, "thdu_1", false, &|_, _| Some(-30.0)).unwrap();
        assert_eq!(turns, NO_TURNS, "no bone ends over another floor than the hips");
        // The hips end 1.5 reaches over the floor under them
        assert!((lift - (-30.0 + 1.5 * 0.85 * SPAN - 100.0)).abs() < 1e-3, "{lift}");
    }

    #[test]
    fn a_body_killed_in_the_air_is_not_lifted_but_is_turned_as_the_same_fall() {
        let c = puppet(&[("thdu_1", 40)]);
        let step = |x: f32, _: f32| Some(if x < -5.0 { 30.0 } else { -30.0 });
        let (lift, turns) = fit(&c, "thdu_1", false, &step).unwrap();
        assert!(lift != 0.0);
        let (none, in_air) = fit(&c, "thdu_1", true, &step).unwrap();
        assert_eq!(none, 0.0);
        assert_eq!(in_air, turns);
    }

    #[test]
    fn an_arm_over_a_step_turns_to_it_and_nothing_else_does() {
        let c = puppet(&[("thdu_1", 40)]);
        // The right arm's spots (x under -25) are over a step 60 over the floor the rest stand on
        let step = |x: f32, _: f32| Some(if x < -25.0 { 30.0 } else { -30.0 });
        let (lift, turns) = fit(&c, "thdu_1", false, &step).unwrap();
        for (slot, q) in turns.iter().enumerate() {
            assert_eq!(*q == IDENTITY, slot != 3 && slot != 5, "slot {slot} ({})", LIMB_JOINTS[slot]);
        }
        // The upper arm turns the elbow from where it points (out to the right, along -x) to
        // its floor plus 4.5 reaches, less the lift that is yet to come
        let (collar, elbow) = ([-10.0, 155.0, 0.0], [-45.0, 155.0, 0.0]);
        let to = [-45.0, 30.0 + 4.5 * reach_of(&c, "RightLowArm") - lift, 0.0];
        let want = unit([to[0] - collar[0], to[1] - collar[1], to[2] - collar[2]]);
        let got = crate::motion::quat_rotate(turns[3], unit([elbow[0] - collar[0], elbow[1] - collar[1], elbow[2] - collar[2]]));
        near(got, want, "elbow");
        // The lower arm turns the hand likewise, 2.5 reaches over its floor, from the elbow the
        // upper arm's turn left
        let about = |q: [f32; 4], p: V3, pivot: V3| {
            let r = crate::motion::quat_rotate(q, [p[0] - pivot[0], p[1] - pivot[1], p[2] - pivot[2]]);
            [pivot[0] + r[0], pivot[1] + r[1], pivot[2] + r[2]]
        };
        let elbow2 = about(turns[3], elbow, collar);
        let hand2 = about(turns[3], [-70.0, 155.0, 0.0], collar);
        let to = [hand2[0], 30.0 + 2.5 * reach_of(&c, "RightHand") - lift, hand2[2]];
        let want = unit([to[0] - elbow2[0], to[1] - elbow2[1], to[2] - elbow2[2]]);
        let got = crate::motion::quat_rotate(turns[5], unit([hand2[0] - elbow2[0], hand2[1] - elbow2[1], hand2[2] - elbow2[2]]));
        near(got, want, "hand");
    }

    #[test]
    fn the_head_turns_the_chest_to_its_floor_by_its_own_reach() {
        let c = puppet_leaning(&[("thdu_1", 40), ("lean", 40)], &["lean"]);
        let skeleton = &c.rig.as_ref().unwrap().skeleton;
        let k = |n: &str| skeleton.bones.iter().position(|b| b.name == n).unwrap();
        // Leaning, the head ends 22.5 ahead of the hips; the arms 12.5; floor 10 only past 18
        let mut rots = vec![IDENTITY; BONES.len()];
        rots[k("Chest")] = [15f32.to_radians().sin(), 0.0, 0.0, 15f32.to_radians().cos()];
        let pose = skeleton.pose([0.0; 3], &rots);
        let (head, hips) = (pose[k("Head")].pos, pose[k("Hips")].pos);
        assert!((head[2] - 22.5).abs() < 0.1, "{head:?}");
        let step = |_: f32, z: f32| Some(if z > 18.0 { 10.0 } else { -30.0 });
        let (_, turns) = fit(&c, "lean", false, &step).unwrap();
        for (slot, q) in turns.iter().enumerate() {
            assert_eq!(*q == IDENTITY, slot != 0, "slot {slot} ({})", LIMB_JOINTS[slot]);
        }
        let reach = 0.85 * SPAN;
        let hips_to = [0.0, -30.0 + 1.5 * reach, 0.0];
        let to = [head[0], 10.0 + 2.2 * reach, head[2]];
        let want = unit([to[0] - hips_to[0], to[1] - hips_to[1], to[2] - hips_to[2]]);
        near(crate::motion::quat_rotate(turns[0], unit([head[0] - hips[0], head[1] - hips[1], head[2] - hips[2]])), want, "head");
        // Upright, the head is over the hips' own floor: no turn
        let (_, upright) = fit(&c, "thdu_1", false, &step).unwrap();
        assert_eq!(upright, NO_TURNS);
    }

    #[test]
    fn a_foot_turns_the_upper_leg_to_its_floor_by_two_reaches() {
        let c = puppet(&[("thdu_1", 40)]);
        // The right foot's spot (x -10) is over a step; the hips' (x 0) and the rest are not
        let step = |x: f32, _: f32| Some(if x < -5.0 && x > -15.0 { 10.0 } else { -30.0 });
        let (_, turns) = fit(&c, "thdu_1", false, &step).unwrap();
        for (slot, q) in turns.iter().enumerate() {
            assert_eq!(*q == IDENTITY, slot != 1, "slot {slot} ({})", LIMB_JOINTS[slot]);
        }
        let reach = 0.85 * SPAN;
        let hips_to = [0.0, -30.0 + 1.5 * reach, 0.0];
        let want = unit([-10.0 - hips_to[0], 10.0 + 2.0 * reach - hips_to[1], 0.0]);
        near(crate::motion::quat_rotate(turns[1], unit([-10.0, 10.0 - 100.0, 0.0])), want, "right foot");
    }

    #[test]
    fn a_bone_over_no_floor_fails_the_fit() {
        let c = puppet(&[("thdu_1", 40)]);
        // The right hand's spot has none: the fit fails
        assert!(fit(&c, "thdu_1", false, &|x, _| (x > -60.0).then_some(0.0)).is_none());
        assert!(fit(&c, "thdu_1", false, &|x, _| (x > -100.0).then_some(0.0)).is_some());
        // The hips over none
        assert!(fit(&c, "thdu_1", false, &|_, _| None).is_none());
        // The head alone over none (the hips and the head share their x and z: a foot's spot instead)
        assert!(fit(&c, "thdu_1", false, &|x, _| (x != 10.0).then_some(0.0)).is_none());
    }

    #[test]
    fn a_motion_that_leaves_an_arm_alone_neither_probes_nor_turns_it() {
        let c = puppet(&[("thdu_1", 40), ("thdu_c1", 40), ("thdu_4", 40)]);
        // Both hands over a step, the rest over lower floor
        let step = |x: f32, _: f32| (x.abs() < 100.0).then_some(if x.abs() > 5.0 { 30.0 } else { -30.0 });
        let (_, both) = fit(&c, "thdu_1", false, &step).unwrap();
        assert!(both[3] != IDENTITY && both[4] != IDENTITY && both[5] != IDENTITY && both[6] != IDENTITY);
        // thdu_c1 leaves the left arm alone, thdu_4 the right
        let (_, right) = fit(&c, "thdu_c1", false, &step).unwrap();
        assert_eq!((right[3], right[5]), (both[3], both[5]));
        assert_eq!((right[4], right[6]), (IDENTITY, IDENTITY));
        let (_, left) = fit(&c, "thdu_4", false, &step).unwrap();
        assert_eq!((left[3], left[5]), (IDENTITY, IDENTITY));
        assert_eq!((left[4], left[6]), (both[4], both[6]));
        // An arm left alone is not probed, so no floor under it does not fail the fit
        let right_gone = |x: f32, _: f32| (x > -60.0).then_some(0.0);
        assert!(fit(&c, "thdu_1", false, &right_gone).is_none());
        assert!(fit(&c, "thdu_4", false, &right_gone).is_some());
    }

    #[test]
    fn a_turn_of_the_chest_carries_the_head_and_arms_round_the_chest() {
        let c = puppet(&[("thdu_1", 40)]);
        let skeleton = &c.rig.as_ref().unwrap().skeleton;
        let k = |n: &str| skeleton.bones.iter().position(|b| b.name == n).unwrap();
        let none = vec![IDENTITY; BONES.len()];
        let rest = skeleton.pose([0.0, 100.0, 0.0], &none);
        // A quarter turn about the model's z axis: up goes to -x
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let q = [0.0, 0.0, h, h];
        let turned = skeleton.pose_turned([0.0, 100.0, 0.0], &none, &[(k("Chest"), q)]);
        assert_eq!(turned[k("Chest")].pos, rest[k("Chest")].pos);
        assert_eq!(turned[k("Hips")].pos, rest[k("Hips")].pos);
        // The head, 45 over the chest, ends 45 to its side of it
        near(turned[k("Head")].pos, [-45.0, 130.0, 0.0], "head");
        // The hand follows its arm, round the chest, and turns with it: 70 out and 25 up goes
        // to 25 out and 70 down
        near(turned[k("RightHand")].pos, [-25.0, 130.0 - 70.0, 0.0], "hand");
        let r = turned[k("RightHand")].rot;
        assert!((r[2] - h).abs() < 1e-4 && (r[3] - h).abs() < 1e-4, "{r:?}");
        // The legs are not under the chest
        assert_eq!(turned[k("LeftFoot")].pos, rest[k("LeftFoot")].pos);
    }

    #[test]
    fn the_turns_come_in_over_the_first_two_thirds_of_a_fall_and_none_for_a_short_one() {
        assert_eq!(limb_blend(0.0, 15.0), 0.0);
        assert_eq!(limb_blend(14.0, 15.0), 0.0);
        assert!((limb_blend(0.0, 30.0) - 0.05).abs() < 1e-6);
        assert!((limb_blend(9.0, 30.0) - 0.5).abs() < 1e-6);
        // Whole from the frame whose number plus one is two thirds of the frames on
        assert!(limb_blend(18.9, 30.0) < 1.0);
        assert_eq!(limb_blend(19.0, 30.0), 1.0);
        assert_eq!(limb_blend(1000.0, 30.0), 1.0);
        let q = turn_between([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(blend_turn(q, 0.0), IDENTITY);
        for (a, b) in blend_turn(q, 1.0).into_iter().zip(q) {
            assert!((a - b).abs() < 1e-6);
        }
        // Half way is a unit turn between them, by the straight blend of the four numbers
        let half = blend_turn(q, 0.5);
        assert!((half.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5);
        assert!(half[2] > 0.0 && half[2] < q[2]);
        // From the nearer of the two signs of none: the same turn
        let flipped = [-q[0], -q[1], -q[2], -q[3]];
        for (a, b) in blend_turn(flipped, 1.0).into_iter().zip(flipped) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn a_turn_between_two_directions_takes_the_first_to_the_second() {
        for (a, b) in [([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), ([0.0, 1.0, 0.0], [1.0, 1.0, 1.0]), ([1.0, 2.0, 3.0], [-1.0, -2.0, -3.0]), ([0.0, 1.0, 0.0], [0.0, 1.0, 0.0])] {
            let q = turn_between(a, b);
            near(crate::motion::quat_rotate(q, unit(a)), unit(b), &format!("{a:?} to {b:?}"));
        }
        assert_eq!(turn_between([0.0, 1.0, 0.0], [0.0, 1.0, 1e-6]), IDENTITY);
    }

    /// The bones of a body whose fitted fall (`turns`) began at `start`, at `now`
    fn pose_at(c: &Characters, motion: &'static str, turns: LimbTurns, start: f32, now: f32) -> Vec<crate::skeleton::Transform> {
        let mut npc = Npc { stance: Some(Stance::Stand), fall: FallHold::Ease { left: [0.0; 3], turns }, ..Npc::default() };
        npc.health.state = NpcState::Dead { motion, start };
        c.bones(&npc, now, 1.0, 0.0).unwrap()
    }

    #[test]
    fn the_turns_show_one_tick_late_and_the_whole_of_them_hold_when_the_body_is_at_rest() {
        let c = puppet(&[("thdu_1", 40), ("thdu_2", 12)]);
        let skeleton = &c.rig.as_ref().unwrap().skeleton;
        let chest = skeleton.bones.iter().position(|b| b.name == "Chest").unwrap();
        let mut turns = NO_TURNS;
        turns[0] = turn_between([0.0, 1.0, 0.0], [0.0, 1.0, 1.0]);
        let tick = crate::sim::TICK;
        // As the fall begins, the turn has yet to be laid on
        assert_eq!(pose_at(&c, "thdu_1", turns, 1.0, 1.0)[chest].rot, IDENTITY);
        assert_eq!(pose_at(&c, "thdu_1", turns, 1.0, 1.0 + tick * 0.5)[chest].rot, IDENTITY);
        // A tick on, it is the turn of the frame before
        let after = pose_at(&c, "thdu_1", turns, 1.0, 1.0 + tick + 1e-4)[chest].rot;
        let want = blend_turn(turns[0], limb_blend(0.0, 40.0));
        for k in 0..4 {
            assert!((after[k] - want[k]).abs() < 1e-3, "{after:?} against {want:?}");
        }
        // Part way, more of it; at rest (a long time dead), the whole
        let mid = pose_at(&c, "thdu_1", turns, 1.0, 1.4)[chest].rot;
        assert!(mid[0].abs() > after[0].abs() && mid[0].abs() < turns[0][0].abs(), "{mid:?}");
        let rest = pose_at(&c, "thdu_1", turns, LONG_DEAD, 100.0)[chest].rot;
        for k in 0..4 {
            assert!((rest[k] - turns[0][k]).abs() < 1e-5, "{rest:?} against {:?}", turns[0]);
        }
        // A fall of 12 frames is never turned
        assert_eq!(pose_at(&c, "thdu_2", turns, LONG_DEAD, 100.0)[chest].rot, IDENTITY);
        // And a body without turns is as it was
        assert_eq!(pose_at(&c, "thdu_1", NO_TURNS, LONG_DEAD, 100.0)[chest].rot, IDENTITY);
    }

    /// A level of two stacked rooms made up: room 0's floor at 0 and room 1's (a stair's landing, its
    /// box over room 0's) at 60, over the same ground
    fn stacked() -> crate::sht::Sht {
        use crate::sht::{Area, Grid, Room, Sht, tests::square};
        let room = |name: &str, y: f32, top: f32| Room {
            cells: [1; 3],
            name: name.to_string(),
            floor_tris: square(0.0, 0.0, 100.0, 100.0, y).to_vec(),
            walls: Vec::new(),
            areas: vec![Area { name: "a".to_string(), bounds: [0.0; 6], levels: Vec::new(), nodes: Vec::new(), links: Vec::new(), chains: Vec::new(), floor_tris: vec![0, 1], cover: Vec::new(), grid: Grid { min: [0.0; 2], max: [100.0; 2], cells: [0, 0], cover: Vec::new(), walls: Vec::new(), floors: Vec::new() } }],
            floors: Vec::new(),
            bounds: [0.0, -10.0, 0.0, 100.0, top, 100.0],
        };
        Sht { rooms: vec![room("0", 0.0, 200.0), room("1", 60.0, 300.0)], links: Vec::new() }
    }

    #[test]
    fn a_probes_room_is_the_one_whose_floor_under_the_point_is_highest_and_its_floor_is_that_rooms_own() {
        let sht = stacked();
        // Over both floors, the higher one's room; between them, the lower's; under both, none
        assert_eq!(crate::sim::sht_room_at(&sht, [50.0, 100.0, 50.0]), Some(1));
        assert_eq!(crate::sim::sht_room_at(&sht, [50.0, 30.0, 50.0]), Some(0));
        assert_eq!(crate::sim::sht_room_at(&sht, [50.0, -50.0, 50.0]), None);
        // A floor is found in the room asked for, strictly below the point, with no lower limit
        assert_eq!(crate::sim::sht_floor_in(&sht, 1, [50.0, 100.0, 50.0]), Some(60.0));
        assert_eq!(crate::sim::sht_floor_in(&sht, 0, [50.0, 100.0, 50.0]), Some(0.0));
        assert_eq!(crate::sim::sht_floor_in(&sht, 1, [50.0, 60.0, 50.0]), None);
        assert_eq!(crate::sim::sht_floor_in(&sht, 0, [500.0, 100.0, 50.0]), None);
        // A probe 275 over a stair's hips takes the stair's room, so its floor is found though the
        // volumes of a bigger room round it hold the point too
        let room = crate::sim::sht_room_at(&sht, [50.0, 10.0 + 275.0, 50.0]);
        assert_eq!(room.and_then(|r| crate::sim::sht_floor_in(&sht, r, [50.0, 10.0 + 175.0, 50.0])), Some(60.0));
    }

    /// A character on a ladder (a following hostage; on a client, the server's) is posed by the men's climbing motion, at the
    /// frame its feet's height gives
    #[test]
    fn a_character_on_a_ladder_is_posed_by_the_mens_climbing_motion() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        for (up, motion) in [(true, "cl_up"), (false, "cl_dn")] {
            let on = crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 100.0 }, lateral: 0.0, going_up: up };
            let npc = Npc { class: crate::equipment::MotionClass::Hostage, floor: 100.0, ladder: Some(on), ..Npc::default() };
            let m = &chars.motions[motion];
            let (root, rots) = m.sample(crate::ladder::climb_frame(100.0, up, m.frames as f32));
            let skeleton = &chars.body(&npc).1.unwrap().skeleton;
            let want: Vec<_> = skeleton.pose_turned([0.0, root[1], 0.0], &rots, &[]).iter().map(|b| b.pos).collect();
            let got: Vec<_> = chars.bones(&npc, 5.0, 1.0, 0.0).unwrap().iter().map(|b| b.pos).collect();
            assert_eq!(got, want, "{motion}");
        }
    }

    fn hostage(stance: Stance) -> Npc {
        Npc { class: crate::equipment::MotionClass::Hostage, stance: Some(stance), stock_pose: true, ..Npc::default() }
    }

    fn loaded() -> Option<Characters> {
        Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")
    }

    #[test]
    fn a_hostage_moves_with_hostage_motions_and_no_gun_pose() {
        let Some(chars) = loaded() else { return };
        let Some(rig) = chars.rig.as_ref() else { return };
        let skel = &rig.skeleton;
        let arm = skel.bones.iter().find(|b| b.name == "LeftUpArm").unwrap().anim_index;
        let now = 1.7;
        for (gait, motion) in [(Gait::Walk, "rmu_wk2"), (Gait::Run, "rmu_wk3"), (Gait::Creep, "rmu_wk1")] {
            let npc = Npc { walking: true, gait, ..hostage(Stance::Stand) };
            let (_, rots) = chars.hostage_walking_pose(&npc, now, 30.0, false).unwrap();
            let pace = if gait == Gait::Creep { 0.5 } else { 1.0 };
            let m = chars.motions.get(motion).unwrap();
            let (_, own) = m.sample((now * 30.0 * pace) % m.frames as f32);
            // The whole body is the walk's own, arms too: no carry over it
            assert_eq!(rots, own, "{motion}");
            // A team member's walk puts its own arms over the legs
            let team = Npc { walking: true, gait, class: crate::equipment::MotionClass::Team, ..Npc::default() };
            let (_, theirs) = chars.walking_pose(&team, skel, now, 30.0).unwrap();
            assert_ne!(theirs[arm], own[arm], "{motion}");
            assert!(chars.bones(&npc, now, 1.0, 0.0).is_some());
        }
    }

    #[test]
    fn a_wounded_walker_fires_with_the_arms_of_his_gait_and_hold() {
        use super::wounded_aim_arms;
        for (legs, gait, hold, want) in [
            ("rmu_wwk2", Gait::Walk, "pistol", Some("rmu_wwk1_p9")),
            ("rmu_wwk2", Gait::Walk, "subgun", Some("rmu_wwk1_s9")),
            ("rmu_wwk2", Gait::Walk, "long arm", Some("rmu_wwk1_l9")),
            ("rmu_wwk2", Gait::Walk, "compact", None),
            ("rmu_wwk2", Gait::Walk, "sniper", None),
            ("rmu_wwk1", Gait::Creep, "long arm", Some("rmu_wk1_l9")),
            ("rmu_wrn", Gait::Run, "subgun", Some("rmu_wk3_s9")),
            ("rmu_wbk2", Gait::Walk, "pistol", Some("rmu_wbk1_p9")),
            ("rmu_wbk2", Gait::Run, "pistol", Some("rmu_wbk2_p9")),
            ("rmu_wbk1", Gait::Creep, "pistol", None),
            ("rmu_wk2", Gait::Walk, "subgun", None),
        ] {
            assert_eq!(wounded_aim_arms(legs, gait, hold), want, "{legs} {gait:?} {hold}");
        }
    }

    #[test]
    fn a_walker_fires_with_the_arms_of_his_gait_and_way_whatever_his_legs_are_called() {
        use super::walker_aim_arms;
        for (legs, gait, hold, want) in [
            ("rmu_wk2", Gait::Walk, "long arm", Some("rmu_wk2_l9")),
            ("rmu_wk0", Gait::Walk, "pistol", Some("rmu_wk2_p9")),
            ("hmu_wk2", Gait::Walk, "subgun", Some("rmu_wk2_s9")),
            ("rmu_wk3", Gait::Run, "subgun", Some("rmu_wk3_s9")),
            ("hmu_rn", Gait::Run, "long arm", Some("rmu_wk3_l9")),
            ("rmu_wk1", Gait::Creep, "pistol", Some("rmu_wk1_p9")),
            ("rmu_bk1", Gait::Walk, "pistol", Some("rmu_wbk1_p9")),
            ("hmu_bk2", Gait::Run, "pistol", Some("rmu_wbk2_p9")),
            ("rmu_wbk1", Gait::Creep, "pistol", None),
            ("rmu_bk1", Gait::Creep, "pistol", None),
            ("tms_l1", Gait::Walk, "pistol", None),
            ("tmu_wlf1", Gait::Walk, "pistol", None),
            ("rmu_wwk2", Gait::Walk, "long arm", Some("rmu_wwk1_l9")),
            ("rmu_wrn", Gait::Run, "long arm", Some("rmu_wk3_l9")),
            ("rmu_wk2", Gait::Walk, "compact", None),
        ] {
            assert_eq!(walker_aim_arms(legs, gait, hold), want, "{legs} {gait:?} {hold}");
        }
    }

    // A bullet is tested against this pose too
    #[test]
    fn a_healthy_terrorist_walking_and_firing_is_posed_with_those_arms_and_a_hostage_never() {
        let Some(mut chars) = loaded() else { return };
        let gun = chars.add_weapon("tw_ak47.wpn").expect("tw_ak47.wpn");
        let Some(rig) = chars.rig.as_ref() else { return };
        let now = 1.3;
        let arm = rig.skeleton.bones.iter().position(|b| b.name == "LeftUpArm").unwrap();
        let man = Npc { walking: true, aiming: true, legs: Some("rmu_wk2"), weapon: Some(gun), terrorist: true, class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let tied = Npc { terrorist: false, class: crate::equipment::MotionClass::Hostage, ..man.clone() };
        let clock = |walker_arms| FallClock { speed: 1.0, fps: FALL_FPS, motion_clock: false, crouched_hostages: false, walker_arms, gesture_arms: false };
        let at = |npc: &Npc, rule| chars.bones(npc, now, clock(rule), 0.0).unwrap()[arm].pos;
        assert_ne!(at(&man, true), at(&man, false));
        assert_eq!(at(&tied, true), at(&tied, false));
    }

    // A man who shot while he talked or looked round stood with his gun down: the gesture had his whole body
    #[test]
    fn a_man_who_aims_keeps_his_gun_up_through_a_gesture_but_not_climbing_or_reloading() {
        let Some(mut chars) = loaded() else { return };
        let gun = chars.add_weapon("tw_ak47.wpn").expect("tw_ak47.wpn");
        let Some(rig) = chars.rig.as_ref() else { return };
        let place = |bone: &str| rig.skeleton.bones.iter().position(|b| b.name == bone).unwrap();
        let (arm, leg) = (place("LeftUpArm"), place("LeftUpLeg"));
        let now = 1.3;
        let look = crate::sim::original_ai::look_around_motion(Default::default(), false, 0.5);
        assert!(chars.motions.contains_key(look), "{look}");
        let man = Npc { aiming: true, aim_since: -9.0, last_shot: now - 0.5, gesture: Some((look, 1.0)), weapon: Some(gun), terrorist: true, class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let rots = |npc: &Npc, gesture_arms| {
            let clock = FallClock { speed: 1.0, fps: FALL_FPS, motion_clock: false, crouched_hostages: false, walker_arms: false, gesture_arms };
            let b = chars.bones(npc, now, clock, 0.0).unwrap();
            [b[arm].rot, b[leg].rot]
        };
        let aims = Npc { gesture: None, ..man.clone() };
        let skel = &rig.skeleton;
        let held = chars.gun_up(&man, skel, now).unwrap().1;
        let mut want = chars.motions[look].sample((now - 1.0) * 30.0).1;
        crate::body::take_arms(skel, &mut want, &held);
        assert_eq!(want[skel.bones[arm].anim_index], held[skel.bones[arm].anim_index]);
        assert_ne!(rots(&man, true)[0], rots(&man, false)[0], "the arms hold the gun up");
        assert_eq!(rots(&man, true)[1], rots(&man, false)[1], "the legs go on with the gesture");
        assert_ne!(rots(&man, true)[1], rots(&aims, true)[1]);
        for other in [Npc { aiming: false, ..man.clone() }, Npc { reload: Some(0.5), ..man.clone() }, Npc { gesture: Some((LEDGE_MOTIONS[0], 1.0)), ..man.clone() }] {
            assert_eq!(rots(&other, true), rots(&other, false));
        }
    }

    // A client is told no man's wounds: the legs he is sent limping on give the arms the server's bullets meet
    #[test]
    fn a_limping_walkers_arms_come_from_his_legs_as_a_client_has_them() {
        let Some(mut chars) = loaded() else { return };
        let gun = chars.add_weapon("tw_ak47.wpn").expect("tw_ak47.wpn");
        let Some(rig) = chars.rig.as_ref() else { return };
        let arm = rig.skeleton.bones.iter().position(|b| b.name == "LeftUpArm").unwrap();
        let server = Npc { walking: true, aiming: true, legs: Some("rmu_wwk2"), weapon: Some(gun), terrorist: true, class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let mut server = server;
        server.health.leg_wounds = 1;
        let mut client = server.clone();
        client.health.leg_wounds = 0;
        let clock = FallClock { speed: 1.0, fps: FALL_FPS, motion_clock: false, crouched_hostages: false, walker_arms: true, gesture_arms: false };
        let at = |npc: &Npc| chars.bones(npc, 1.3, clock, 0.0).unwrap()[arm].pos;
        assert_eq!(at(&client), at(&server));
    }

    #[test]
    fn a_wounded_walker_who_aims_is_drawn_with_those_arms_over_his_limp() {
        let Some(mut chars) = loaded() else { return };
        let gun = chars.add_weapon("tw_ak47.wpn").expect("tw_ak47.wpn");
        let Some(rig) = chars.rig.as_ref() else { return };
        let skel = &rig.skeleton;
        let now = 1.3;
        let arm = skel.bones.iter().find(|b| b.name == "LeftUpArm").unwrap().anim_index;
        let calm = Npc { walking: true, legs: Some("rmu_wwk2"), weapon: Some(gun), class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let aiming = Npc { aiming: true, ..calm.clone() };
        let m = chars.motions.get("rmu_wwk1_l9").expect("the arms are not loaded");
        let (_, held) = m.sample((now / crate::sim::terrorist::MOTION_FRAME_TIME) % m.frames as f32);
        assert_eq!(chars.walking_pose(&aiming, skel, now, 30.0).unwrap().1[arm], held[arm]);
        assert_ne!(chars.walking_pose(&calm, skel, now, 30.0).unwrap().1[arm], held[arm]);
    }

    #[test]
    fn every_leg_motion_is_loaded_to_draw() {
        let Some(chars) = loaded() else { return };
        for name in crate::sim::terrorist::LEG_MOTIONS {
            assert!(chars.motions.contains_key(name), "{name}");
        }
    }

    #[test]
    fn a_terrorist_whose_legs_are_set_walks_them_with_that_motion_and_keeps_his_arms() {
        let Some(chars) = loaded() else { return };
        let Some(rig) = chars.rig.as_ref() else { return };
        let skel = &rig.skeleton;
        let now = 1.3;
        let legs = skel.bones.iter().find(|b| !crate::body::is_upper_body(&b.name) && b.name != "Hips").unwrap();
        let arm = skel.bones.iter().find(|b| b.name == "LeftUpArm").unwrap().anim_index;
        let plain = Npc { walking: true, class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let set = Npc { legs: Some("rmu_wk0"), ..plain.clone() };
        let m = chars.motions.get("rmu_wk0").unwrap();
        let (_, own) = m.sample((now / crate::sim::terrorist::MOTION_FRAME_TIME) % m.frames as f32);
        let (_, drawn) = chars.walking_pose(&set, skel, now, 30.0).unwrap();
        let (_, before) = chars.walking_pose(&plain, skel, now, 30.0).unwrap();
        assert_eq!(drawn[legs.anim_index], own[legs.anim_index]);
        assert_ne!(before[legs.anim_index], own[legs.anim_index]);
        assert_eq!(drawn[arm], before[arm]);
    }

    /// Walking and reacting bodies are posed, and so judged by shots, at the frames the motion clock gives
    #[test]
    fn walking_and_reacting_bodies_are_posed_at_the_originals_clock() {
        let Some(chars) = loaded() else { return };
        let clock = |motion_clock| FallClock { speed: 1.0, fps: FALL_FPS, motion_clock, crouched_hostages: false, walker_arms: false, gesture_arms: false };
        let walking = Npc { walking: true, class: crate::equipment::MotionClass::Terrorist, ..Npc::default() };
        let hostage = Npc { walking: true, ..hostage(Stance::Stand) };
        let mut reacting = walking.clone();
        (reacting.walking, reacting.health.state) = (false, NpcState::Reacting { motion: "thdu_1", start: 0.0 });
        for (name, npc) in [("terrorist", walking), ("hostage", hostage), ("reacting", reacting)] {
            let at = |t: f32, on| chars.bones(&npc, t, clock(on), 0.0).unwrap().iter().map(|b| b.pos).collect::<Vec<_>>();
            let far = |a: &[V3], b: &[V3]| a.iter().zip(b).map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max);
            let t = 0.4;
            assert!(far(&at(t, true), &at(t * FALL_FPS / 30.0, false)) < 0.05, "{name}");
            assert!(far(&at(t, true), &at(t, false)) > 0.05, "{name} moves no faster");
        }
    }

    #[test]
    fn a_crouched_hostage_walks_crouched_only_under_its_rule() {
        let Some(chars) = loaded() else { return };
        let npc = Npc { walking: true, gait: Gait::Walk, ..hostage(Stance::Squat) };
        let now = 1.7;
        for (rule, motion) in [(false, "rmu_wk2"), (true, "rmc_fd")] {
            let m = chars.motions.get(motion).unwrap();
            assert_eq!(chars.hostage_walking_pose(&npc, now, 30.0, rule).unwrap().1, m.sample((now * 30.0) % m.frames as f32).1, "rule {rule}");
        }
    }

    #[test]
    fn a_wounded_hostage_walks_the_wounded_set_and_slower() {
        let Some(chars) = loaded() else { return };
        let now = 2.3;
        for (gait, motion) in [(Gait::Walk, "rmu_wwk2"), (Gait::Run, "rmu_wrn"), (Gait::Creep, "rmu_wwk1")] {
            let mut npc = Npc { walking: true, gait, ..hostage(Stance::Stand) };
            npc.health.leg_wounds = 1;
            let (_, rots) = chars.hostage_walking_pose(&npc, now, 30.0, false).unwrap();
            let m = chars.motions.get(motion).unwrap();
            let pace = if gait == Gait::Creep { 0.5 } else { 1.0 };
            assert_eq!(rots, m.sample((now * 30.0 * pace) % m.frames as f32).1, "{motion}");
            // Two wounds more: the playback advances 1/r as fast, r = 1 + 0.05 a wound
            npc.health.wounds = 2;
            let slow = crate::sim::movement::slowdown(None, 2);
            assert!(slow < 1.0);
            assert_eq!(chars.hostage_walking_pose(&npc, now, 30.0, false).unwrap().1, m.sample((now * 30.0 * pace * slow) % m.frames as f32).1, "{motion} slowed");
        }
    }

    #[test]
    fn a_still_hostage_rests_in_its_posture_with_its_arms_held() {
        let Some(chars) = loaded() else { return };
        let Some(rig) = chars.rig.as_ref() else { return };
        let now = 0.1;
        for (stance, rest, arms) in [(Stance::Stand, "hst_up_cyc", "rmr_up"), (Stance::Kneel, "hst_kneel_cyc", "rmr_up"), (Stance::Squat, "rmrc_base", "rmr_cr")] {
            let npc = hostage(stance);
            let (_, rots) = chars.waiting_pose(&npc, now, FallClock::from(1.0), 0.0).unwrap();
            let rest = chars.motions.get(rest).unwrap();
            let held = chars.motions.get(arms).unwrap();
            let rest = rest.sample((now * 30.0) % rest.frames.max(1) as f32).1;
            let held = held.sample((now * 30.0) % held.frames.max(1) as f32).1;
            for b in &rig.skeleton.bones {
                let want = if crate::body::is_arm(&b.name) { &held } else { &rest };
                assert_eq!(rots[b.anim_index], want[b.anim_index], "{stance:?} {}", b.name);
            }
        }
        // Held captive its hands are up over its rest; in a chair they are not
        let mut up = hostage(Stance::Kneel);
        up.hands_up = true;
        let (_, rots) = chars.waiting_pose(&up, now, FallClock::from(1.0), 0.0).unwrap();
        let held = chars.motions.get("hmr_up").unwrap();
        let held = held.sample((now * 30.0) % held.frames.max(1) as f32).1;
        assert!(rig.skeleton.bones.iter().filter(|b| crate::body::is_arm(&b.name)).all(|b| rots[b.anim_index] == held[b.anim_index]));
        // Without `Sim::stock_ai_rest` a hostage in a chair rests as before: not in the chair's motion
        let chair = |stock: bool| chars.waiting_pose(&Npc { stock_pose: stock, ..hostage(Stance::SitInChair) }, now, FallClock::from(1.0), 0.0).unwrap().1;
        assert_ne!(chair(true), chair(false));
        let slouch = chars.motions.get("tis_1r").unwrap().sample((now * 30.0) % chars.motions.get("tis_1r").unwrap().frames.max(1) as f32).1;
        assert_eq!(chair(false), slouch);
        // A terrorist standing has no such layer
        let terrorist = Npc { class: crate::equipment::MotionClass::Terrorist, ..hostage(Stance::Stand) };
        let (_, rots) = chars.waiting_pose(&terrorist, now, FallClock::from(1.0), 0.0).unwrap();
        let held = chars.motions.get("rmr_up").unwrap().sample(0.0).1;
        assert!(rig.skeleton.bones.iter().any(|b| crate::body::is_arm(&b.name) && rots[b.anim_index] != held[b.anim_index]));
    }
}
