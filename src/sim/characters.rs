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
    pub health: Health,
    /// The model's origin in map space
    pub pos: V3,
    /// Where its feet are
    pub floor: f32,
    /// Degrees about the vertical axis
    pub yaw: f32,
    pub scale: V3,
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
    /// What it knows and holds, as a terrorist: only the game's own copy keeps it
    pub mind: Option<super::terrorist::Mind>,
    /// Its name in the mission, which plans name it by
    pub name: String,
    /// How far through a reload it is, 0 to 1
    pub reload: Option<f32>,
    /// A terrorist's bullet is what felled it (a hostage, for the casualty conditions)
    pub felled_by_enemy: bool,
}

impl Npc {
    /// How it is placed for a hit to pick its flinch or fall: resting in its stance unless it
    /// is aiming or walking
    pub fn posture(&self) -> crate::combat::Posture {
        crate::combat::Posture { stance: self.stance, resting: !self.aiming && !self.walking }
    }
}

impl Default for Npc {
    fn default() -> Npc {
        Npc {
            health: Health::new(), pos: [0.0; 3], floor: 0.0, yaw: 0.0, scale: [1.0; 3], stagger: 0.0,
            body: None, stance: None, weapon: None, aiming: false, last_shot: f32::NEG_INFINITY, aim_since: 0.0, walking: false, gait: Gait::Walk, mind: None,
            name: String::new(), reload: None, felled_by_enemy: false,
        }
    }
}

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
    /// The model's file and the actor's, which make it this body
    key: (PathBuf, String),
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
pub const REACTION_MOTIONS: [&str; 54] = [
    "thwu_bf", "thwu_bl", "thwu_bb", "thwu_br", "thwu_la", "thwu_ra", "thwu_ll", "thwu_rl",
    "thdu_1", "thdu_2", "thdu_3", "thdu_4", "thdu_e1", "thdu_e2",
    "hw_fr_up2_g", "hw_lf_up2_g", "hw_bk_up2_g", "hw_bk_up2", "hw_rt_up2",
    "thiu_cf", "thiu_cl", "thiu_cb", "thiu_ab", "thiu_hf", "thiu_hb", "thiu_la", "thiu_ra", "thiu_ll", "thiu_rl",
    // From their stances: low, sitting, and resting in one
    "rhwc_bf", "rhwc_bl", "rhwc_bb", "rhwc_br", "thws_1",
    "thdc_1", "thdc_2", "thdc_e1", "thdc_e2", "hw_fr_cr2", "hw_lf_cr2", "hw_bk_cr2", "hw_rt_cr2", "thds_1", "thds_2",
    "rhd_cr1", "rhd_cr2", "rhd_ll1", "rhd_ll2", "rhd_vh3", "rhd_sl1", "thdh_1", "thdh_2",
    // Climbing a ladder, hand over hand, up and down
    "cl_up", "cl_dn",
];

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
fn texture_dir(beside: &Path, texture: &str) -> PathBuf {
    let others = crate::gamedata::read_dir("data/character").into_iter().flatten().flatten().map(|e| e.path());
    std::iter::once(beside.to_path_buf()).chain(others).chain([PathBuf::from(FACES)])
        .find(|d| texture_file(d, texture).is_some())
        .unwrap_or_else(|| beside.to_path_buf())
}

/// The texture each part of `model` wears with `actor` in it, as the original dresses a
/// character: the part's own, or the actor's in its place. A team member's
/// face goes on the face patch of the uniform it is for (`hrt_face`, `camo_head`, `des_head`,
/// `snow_head`); a terrorist's or hostage's eyes, lips, chest and hair on theirs. The arm patch
/// stays the uniform's own outside a multiplayer game.
pub fn part_textures(model: &Crp, actor: Option<&Actor>) -> Vec<String> {
    model.parts.iter().map(|p| actor.and_then(|a| a.texture_for(&p.material)).unwrap_or(&p.material).to_string()).collect()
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
        for name in std::iter::once(idle).chain(REACTION_MOTIONS).chain(super::idle::motions()).chain(raises) {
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
        let textures = part_textures(&model, actor).into_iter().map(|t| (texture_dir(dir, &t), t)).collect();
        self.bodies.push(Body { model, rig, textures, key });
        Some(self.bodies.len() - 1)
    }

    /// Dress the player in `slot` as the plan's operative `look`: their uniform with their face.
    /// Returns their actor, or None when the uniform is not in the game, so they keep `model`.
    pub fn dress_player(&mut self, slot: usize, look: &crate::plan::Look) -> Option<Actor> {
        let (model, actor) = dress_operative(look);
        let body = self.add_body(&model?, actor.as_ref())?;
        // A body that cannot be posed would stand in its bind pose
        self.bodies[body].rig.as_ref()?;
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
        let m = weapon.and_then(|w| self.weapon_arms.get(w)).and_then(|&k| self.arm_sets.get(k))?.1.reload(crate::sim::movement::Reloading { progress: 0.0, empty: false }, kneeling)?;
        Some(m.frames.max(1) as f32 / 30.0)
    }

    /// Where a dead character's weapon lies, as a matrix in its model's space, once it has
    /// dropped it: `DROP_AFTER` into its fall, flat on its side on the floor under where its
    /// hand (bone `hand`, the weapon `off` it) was then, pointing as it pointed. None while
    /// it still holds it.
    pub fn dropped_weapon(&self, npc: &Npc, now: f32, hand: usize, off: &skeleton::Transform) -> Option<[f32; 16]> {
        let NpcState::Dead { start, .. } = npc.health.state else { return None };
        if now < start + DROP_AFTER {
            return None;
        }
        let bones = self.bones(npc, start + DROP_AFTER, 0.0)?;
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
    /// idling at `idle_frame` without one, reacting to a hit or dead. Empty when there is no
    /// skeleton to pose it with.
    pub fn pose(&self, npc: &Npc, now: f32, idle_frame: f32) -> Vec<V3> {
        let (model, Some(rig)) = self.body(npc) else { return Vec::new() };
        match self.bones(npc, now, idle_frame) {
            Some(bones) => rig.skin.apply(&bones),
            None => model.vertices.clone(),
        }
    }

    /// The skeleton posed as `pose` poses the model, in the model's space. None without a
    /// skeleton, or a motion to play.
    pub fn bones(&self, npc: &Npc, now: f32, idle_frame: f32) -> Option<Vec<skeleton::Transform>> {
        let skeleton = &self.body(npc).1?.skeleton;
        let standing = matches!(npc.health.state, NpcState::Idle);
        let (root, rots) = if npc.walking && standing {
            self.walking_pose(npc, skeleton, now)?
        } else if npc.aiming && standing {
            self.aiming_pose(npc, skeleton, now, idle_frame)?
        } else {
            self.waiting_pose(npc, now, idle_frame)?
        };
        Some(skeleton.pose(root, &rots))
    }

    /// Aiming, the gun up as a player's is when they fire, still between shots; first raising
    /// it (see `terrorist::raise`), standing up with it or easing into aiming from waiting
    fn aiming_pose(&self, npc: &Npc, skeleton: &Skeleton, now: f32, idle_frame: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        let firing = now - npc.last_shot < 0.15;
        let kneeling = super::terrorist::kneels(npc.stance);
        let arms = self.arms_of(npc);
        // Reloading, its weapon's reload plays through, whole
        let reload = npc.reload.and_then(|t| Some((t, arms.reload(crate::sim::movement::Reloading { progress: t, empty: false }, kneeling)?)));
        if let Some((t, m)) = reload {
            let (root, rots) = m.sample(t.clamp(0.0, 1.0) * (m.frames.max(1) - 1) as f32);
            return Some(([0.0, root[1], 0.0], rots));
        }
        let doing = crate::body::Doing {
            movement: crate::sim::movement::Movement::Fire,
            frame: 0.0, crouched: kneeling, limp: false, reloading: None, firing: true, flinch: None, peek: None,
            hip_turn: 0.0, changing: None, shuffle: None, clock: if firing { now } else { 0.0 },
        };
        let pose = crate::body::pose(arms, skeleton, &doing)?;
        let up = ([0.0, pose.root[1], 0.0], pose.rotations);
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
                let (mut root, mut rots) = self.waiting_pose(npc, now, idle_frame)?;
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
    fn walking_pose(&self, npc: &Npc, skeleton: &Skeleton, now: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        use crate::sim::movement::Movement;
        let (movement, pace) = match npc.gait {
            Gait::Creep => (Movement::Walk, 0.5),
            Gait::Walk => (Movement::Walk, 1.0),
            Gait::Run => (Movement::Run, 1.0),
        };
        // The motion loops, at the pace players' play at
        let arms = self.arms_of(npc);
        let frames = arms.get(movement, false, false).map_or(1, |m| m.frames.max(1)) as f32;
        let doing = crate::body::Doing {
            movement,
            frame: (now * 30.0 * super::ANIM_PACE * pace) % frames, crouched: false, limp: false, reloading: None, firing: npc.aiming, flinch: None, peek: None,
            hip_turn: 0.0, changing: None, shuffle: None, clock: 0.0,
        };
        let pose = crate::body::pose(arms, skeleton, &doing)?;
        Some(([0.0, pose.root[1], 0.0], pose.rotations))
    }

    /// Waiting in its stance or idling, reacting to a hit or dead: where the root goes and how
    /// each bone turns
    fn waiting_pose(&self, npc: &Npc, now: f32, idle_frame: f32) -> Option<(V3, Vec<[f32; 4]>)> {
        let playing = |motion, frame, looping| super::idle::Playing { motion, frame, looping };
        let (now_playing, from) = match (npc.health.state, npc.stance) {
            (NpcState::Idle, Some(stance)) => super::idle::at(stance, npc.stagger.to_bits() as u64, now, |m| self.frames(m)),
            (NpcState::Idle, None) => (playing(self.idle.as_str(), idle_frame, true), None),
            (NpcState::Reacting { motion, start }, _) => (playing(motion, (now - start) * 30.0, false), None),
            (NpcState::Dead { motion, start }, _) => (playing(motion, (now - start) * 30.0, false), None),
        };
        let sample = |p: super::idle::Playing| {
            let mot = self.motions.get(p.motion).or_else(|| self.motions.get(self.idle.as_str()))?;
            let frames = mot.frames.max(1) as f32;
            let f = if p.looping { p.frame % frames } else { p.frame.min(frames - 1.0) };
            let (root, rots) = mot.sample(f);
            Some((root, rots, mot.keys[0].root))
        };
        let (mut root, mut rots, k0) = sample(now_playing)?;
        // Waiting, one motion blends in from the one before
        if let Some((before, weight)) = from.and_then(|(b, w)| Some((sample(b)?, w))) {
            for (q, b) in rots.iter_mut().zip(&before.1) {
                *q = motion::slerp(*q, *b, weight);
            }
            root[1] += (before.0[1] - root[1]) * weight;
        }
        // Hit and death motions carry the body along with them; waiting stays in place
        let waiting = matches!(npc.health.state, NpcState::Idle);
        let (dx, dz) = if now_playing.looping || waiting { (0.0, 0.0) } else { (root[0] - k0[0], root[2] - k0[2]) };
        Some(([dx, root[1], dz], rots))
    }

    /// Where a shot from `origin` along the unit vector `dir` strikes the character, if it does
    pub fn raycast(&self, npc: &Npc, now: f32, origin: V3, dir: V3) -> Option<combat::Hit> {
        let (model, rig) = self.body(npc);
        let rig = rig?;
        let verts = self.pose(npc, now, Self::idle_frame(npc, now));
        combat::raycast_character(model, &rig.skeleton, &rig.skin, &verts, &self.placement(npc), origin, dir)
    }
}

/// How far apart the members of a team stand, side by side across where it starts
const TEAM_SPACING: f32 = 70.0;
/// Seconds into its fall a character drops its weapon, and how high it lies, on its side
pub const DROP_AFTER: f32 = 0.3;
const LIE: f32 = 3.0;

/// The kit a member wears, and their actor, if the game has them
fn dress(member: &crate::mission::Member) -> (crate::kit::Kit, Option<Actor>) {
    let file = |dir: &str, name: &str| {
        let name = Path::new(name);
        find_file(Path::new(dir), &name.file_stem()?.to_string_lossy(), &name.extension()?.to_string_lossy())
    };
    let kit = file("data/kit", &member.kit).and_then(|k| crate::kit::read(&k).ok()).unwrap_or_default();
    let actor = file("data/actor", &member.actor).and_then(|a| actor::read(&a).ok());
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

/// Stand each of a mission's terrorists and hostages where their team starts: at one of its places, picked
/// with `seed`, facing its heading (256ths of a turn, 0 along +z, as examples/mission-headings.rs
/// finds), the members side by side where there is room. Each wears the model their kit names
/// with their actor's textures, which become `characters`' bodies, holds the kit's weapon, and
/// waits in their stance.
/// Armed terrorists see as far as the mission says, and patrol its zones. Hostages carry
/// nothing, so they only wait.
pub fn place_terrorists(teams: &[crate::mission::Team], seed: u64, setting: &crate::mission::Setting, world: &CollisionWorld, characters: &mut Characters) -> Vec<Npc> {
    let sight = setting.sight;
    // Hostages pick their places apart, so terrorists start where they did before hostages
    let (mut rng, mut hostage_rng) = (seed | 1, seed.rotate_left(17) | 1);
    let mut npcs = Vec::new();
    for (team_index, team) in teams.iter().enumerate() {
        let orders = std::rc::Rc::new(super::terrorist::Orders { plan: team.plan.clone(), reactions: team.reactions.clone(), zones: setting.zones.clone(), objects: setting.objects.clone(), ..Default::default() });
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
        for (k, member) in team.members.iter().enumerate() {
            let across = (k as f32 - (n - 1) as f32 / 2.0) * TEAM_SPACING;
            // Beside the place, unless a wall is there
            let beside = [at[0] + cos * across, at[1], at[2] - sin * across];
            let clear = |q: V3| world.wall_clearance(&crate::collision::Player::new([q[0], world.ground_at(q[0], q[2], q[1] + 100.0).unwrap_or(q[1]), q[2]])) >= 0.0;
            let p = if clear(beside) || !clear(at) { beside } else { at };
            let floor = world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
            let (kit, actor) = dress(member);
            let body = kit.model.and_then(|m| characters.add_body(&m, actor.as_ref()));
            let weapon = kit.weapon.as_ref().and_then(|(w, _)| characters.add_weapon(w));
            // Armed, they fight
            let mind = weapon.and_then(|w| {
                let (_, wpn) = &characters.weapons[w];
                let (skill, self_control) = actor.as_ref().map_or((0.5, 0.5), |a| (a.assault / 100.0, a.self_control / 100.0));
                let magazines = kit.weapon.as_ref().map_or(1, |(_, n)| *n);
                let mut mind = super::terrorist::Mind::new(member.alertness, skill, self_control, sight, wpn.gun?, wpn.magazine, magazines);
                if let Some((file, n)) = &kit.sidearm {
                    let side = characters.add_weapon(file).and_then(|s| Some((s, characters.weapons[s].1.gun?, characters.weapons[s].1.magazine)));
                    if let Some((s, gun, magazine)) = side {
                        mind = mind.with_sidearm(s, gun, magazine, *n);
                    }
                }
                mind.member = k;
                // What it carries to throw, and whether it can call on a radio
                (mind.frags, mind.flashes, mind.radio) = (kit.frags, kit.flashbangs, member.radio);
                Some(mind.with_orders(team_index, orders.clone()))
            });
            let scale = actor.as_ref().map_or([1.0; 3], |a| a.scale);
            let mut npc = Npc {
                health: actor.as_ref().map_or_else(Health::new, |a| Health::with_stamina(a.stamina)),
                pos: p,
                floor,
                yaw,
                scale,
                stagger: npcs.len() as f32 * 0.73,
                body,
                stance: Some(member.stance),
                weapon,
                mind,
                name: member.name.clone(),
                ..Npc::default()
            };
            let feet_to_origin = -characters.body(&npc).0.bounds().0[1];
            npc.pos[1] = floor + feet_to_origin * scale[1];
            // A plan that has them take their own life (`KillSelf`) is how the data lays out its
            // corpses: they lie where they fell from the first moment
            if let Some(wound) = super::rules::kills_itself(team) {
                let (part, from) = wound_of(wound);
                let how = combat::Posture { stance: npc.stance, resting: false };
                let motion = if wound.starts_with("Explosion") { combat::blast_death_motion(from, how) } else { combat::death_motion(part, from, npcs.len() as u32 * 10 + 1, how) };
                npc.health.hp = 0.0;
                npc.health.state = NpcState::Dead { motion, start: LONG_DEAD };
                npc.mind = None;
            }
            step_off_walls(characters, world, &mut npc);
            npcs.push(npc);
        }
    }
    npcs
}

/// How far the posed body, and the gun it holds, reach into the walls round it: the deepest of
/// the points of the model (and of the gun's muzzle) that lie past a wall seen from the waist,
/// with the wall's normal, in map units. None when none does.
pub fn poke_into_walls(characters: &Characters, world: &CollisionWorld, npc: &Npc) -> Option<(f32, V3)> {
    let posed = characters.pose(npc, 0.0, Characters::idle_frame(npc, 0.0));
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
    let posed = characters.pose(npc, 0.0, Characters::idle_frame(npc, 0.0));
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
const STANDING_FALLS: [&str; 21] = [
    "thiu_cf", "thiu_cl", "thiu_cb", "thiu_ab", "thiu_hf", "thiu_hb", "thiu_la", "thiu_ra", "thiu_ll", "thiu_rl",
    "hw_fr_up2_g", "hw_lf_up2_g", "hw_bk_up2_g", "hw_bk_up2", "hw_rt_up2", "thdu_1", "thdu_2", "thdu_3", "thdu_4", "thdu_e1", "thdu_e2",
];
/// The falls a character kneeling or crouched dies with
const LOW_FALLS: [&str; 8] = ["thdc_1", "thdc_2", "thdc_e1", "thdc_e2", "hw_fr_cr2", "hw_lf_cr2", "hw_bk_cr2", "hw_rt_cr2"];

/// How far a corpse's body may reach into a wall before it is laid down another way
const CORPSE_POKE: f32 = 5.0;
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
fn farthest_by_bearing(points: &[V3], scale: V3) -> Vec<V3> {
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
pub fn lay_down(characters: &Characters, world: &CollisionWorld, npc: &mut Npc) {
    let NpcState::Dead { motion, start } = npc.health.state else { return };
    // The body lying at the end of a fall, without the weapon it drops
    let lying = |m: &'static str, yaw: f32| {
        let mut body = Npc { pos: npc.pos, floor: npc.floor, yaw, scale: npc.scale, body: npc.body, stance: npc.stance, ..Npc::default() };
        body.health.state = NpcState::Dead { motion: m, start: LONG_DEAD };
        body
    };
    let posed = |m: &'static str| farthest_by_bearing(&characters.pose(&lying(m, 0.0), 0.0, 0.0), npc.scale);
    let through = |points: &[V3], body: &Npc| points_through_walls(world, &characters.placement(body), body, points);
    let given = posed(motion);
    let given_depth = through(&given, &lying(motion, npc.yaw)).map_or(0.0, |(d, _)| d);
    if given.is_empty() || given_depth <= CORPSE_POKE {
        return;
    }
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

/// How far a held gun's muzzle is in front of the body, in map units
const GUN_REACH: f32 = 70.0;


/// The start time of a corpse that was there before the mission began: its fall is long over
const LONG_DEAD: f32 = -1000.0;

/// The body part and the side the shot came from in a plan's wound (`BulletToHeadLeftSide`)
fn wound_of(wound: &str) -> (combat::BodyPart, combat::Facing) {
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
                             at: V3, yaw: f32, alertness: crate::mission::Alertness) -> Option<Npc> {
    for team in teams.iter().filter(|t| t.terrorists == armed) {
        for member in &team.members {
            let member = crate::mission::Member { alertness, stance: Stance::Stand, ..member.clone() };
            let one = crate::mission::Team {
                name: "scene".to_string(),
                terrorists: armed,
                members: vec![member],
                starts: vec![(at, yaw * 256.0 / 360.0)],
                plan: Default::default(),
                reactions: Vec::new(),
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
            let textures = part_textures(&model, Some(&chavez));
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
                let faces: Vec<String> = part_textures(crp, Some(&actor)).into_iter().zip(&crp.parts)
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
    fn a_version_5_cap_counts_the_players_point() {
        assert_eq!(v5_npc_limit(2, 3, Some(0)), 1);
        assert_eq!(v5_npc_limit(3, 3, Some(5)), 3);
        assert_eq!(v5_npc_limit(0, 3, Some(0)), 0);
        assert_eq!(v5_npc_limit(5, 3, None), 3);
    }
    use crate::collision::{Params, Player};
    use crate::mission::{self, Difficulty};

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
        let bones = |n: &Npc| chars.bones(n, 10.0, 0.0).unwrap();
        let hand = |b: &Vec<crate::skeleton::Transform>| format!("{:?}", b[b.len() / 2]);
        let (rifle, handgun, reloading) = (bones(&npc(ak, None)), bones(&npc(pistol, None)), bones(&npc(ak, Some(0.5))));
        assert_ne!(hand(&rifle), hand(&handgun));
        assert_ne!(hand(&rifle), hand(&reloading));
    }

    #[test]
    fn a_dead_terrorist_drops_its_weapon_flat_on_the_floor_by_its_hand() {
        let Some(chars) = Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
        let Some(hand) = chars.rig.as_ref().and_then(|r| r.skeleton.bones.iter().position(|b| b.name == "RightHand")) else { return };
        let off = skeleton::Transform { rot: [0.0, 0.0, 0.0, 1.0], pos: [0.0; 3] };
        let mut npc = Npc::default();
        // Alive, and a moment into its fall, it holds it
        assert!(chars.dropped_weapon(&npc, 5.0, hand, &off).is_none());
        npc.health.state = NpcState::Dead { motion: "thdu_1", start: 2.0 };
        assert!(chars.dropped_weapon(&npc, 2.0 + DROP_AFTER / 2.0, hand, &off).is_none());
        // Then it lies on its side, level, where the hand was, and stays there
        let m = chars.dropped_weapon(&npc, 2.0 + DROP_AFTER, hand, &off).unwrap();
        assert_eq!(chars.dropped_weapon(&npc, 30.0, hand, &off), Some(m));
        let hand_at = chars.bones(&npc, 2.0 + DROP_AFTER, 0.0).unwrap()[hand].pos;
        assert_eq!(([m[0], m[1], m[2]], m[13]), ([0.0, 1.0, 0.0], LIE));
        assert!(m[5].abs() < 1e-6 && (m[4] * m[4] + m[6] * m[6] - 1.0).abs() < 1e-4, "the barrel is not level: {m:?}");
        assert_eq!((m[12], m[14]), (hand_at[0], hand_at[2]));
    }
}
