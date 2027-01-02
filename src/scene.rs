use std::collections::HashMap;
use rogue_reborn::{blastlight, casings, glass, impact};
use rogue_reborn::net::animation::Animators;
use rogue_reborn::sim::characters::Npc;
use crate::player::BodyState;
use crate::render::draw::Flashes;

/// Added to a terrorist's number so its casings are not taken for a player's
pub const NPC_OWNERS: usize = 1000;

// What the world holds that the frames draw and keep: marks, effects, shards, shells, bodies
#[derive(Default)]
pub struct Scene {
    pub decals: Vec<impact::Decal>,
    // How many bullet holes the level keeps (the bullet_holes setting, read when the mission
    // starts); 0 until it is set, which means the original's number
    pub hole_cap: usize,
    // The DETAIL LEVEL the level started with (`set_detail`)
    detail: Option<usize>,
    // The pools of blood under the corpses
    pub pools: rogue_reborn::blood::Pools,
    // The same under the players' own fallen bodies, by player slot
    pub player_pools: rogue_reborn::blood::Pools,
    // The gunshot wounds on the bodies, by character
    pub wounds: rogue_reborn::wound::Wounds,
    pub effects: impact::Effects,
    // The spark sprays and smoke columns of broken objects, and the map's steam and smoke stacks
    pub sprays: rogue_reborn::sprays::Sprays,
    pub blast_lights: Vec<blastlight::BlastLight>,
    // The original's light patches of blasts (FX_spotlight), drawn whatever the settings
    pub spotlights: Vec<blastlight::BlastLight>,
    // The doorways a flashbang in a small room has lit
    pub door_lights: Vec<rogue_reborn::doorlight::DoorLight>,
    // The glows at the level's lamps, read at the first frame
    pub halos: Option<Vec<rogue_reborn::halo::Halo>>,
    // The pieces of broken panes, falling
    pub fractures: Vec<glass::Fracture>,
    // The panes a strike has cracked and not broken
    pub cracks: glass::Cracks,
    /// A hit on a man that waits for its shot (see `events::drawn_event`)
    pub wounding: Option<crate::events::Wounding>,
    /// A round went through a man before its shot's end came
    pub round_passed: bool,
    /// The strikes on panes drawn so far: each throws up its own way
    pub pane_strikes: u32,
    pub player_flashes: Flashes,
    pub npc_flashes: Flashes,
    pub casings: casings::Casings,
    // Rain or snow, read from the mission at the first frame, and what it is drawn with
    pub weather: rogue_reborn::weather::Weather,
    pub weather_art: Option<crate::render::weather::WeatherArt>,
    // The footprints men leave in snow, and the models they are drawn with
    pub prints: rogue_reborn::footprint::Prints,
    pub footprint_art: Option<crate::render::footprints::FootprintArt>,
    // The rounds fired since the guns were last drawn, by owner: the casings they owe
    pub casing_pending: HashMap<usize, u32>,
    /// The guns that smoke at the muzzle once their place is drawn: as `casing_pending` owns them
    pub muzzle_smoke: HashMap<usize, u32>,
    pub remote_anim: Animators,
    // What each body's drawing remembers, the player's own and the other players'
    pub bodies: HashMap<usize, BodyState>,
    // The bodies of players who died, by slot: when the fall began, and the body falling where
    // they died. It stays after they come back somewhere else.
    pub corpses: HashMap<usize, (f32, Npc)>,
    // The first-person arms, when the viewmodel_arms setting is on
    #[cfg(feature = "viewmodel")]
    pub arms: crate::render::arms::ArmsRender,
    // The characters' foot shadows (see render/shadows.rs)
    pub shadows: crate::render::shadows::Shadows,
    /// The rooms, by number, whose air moves (the mission's `RoomFlags` bit of value 2): smoke drifts in them
    pub drift_rooms: std::collections::HashSet<u32>,
}

impl Scene {
    /// The level starts at DETAIL LEVEL `detail` (0 low, 1 medium, 2 high): the sizes of its blasts, the
    /// footprints it keeps, and no casings at low
    pub fn set_detail(&mut self, detail: usize) {
        let sizes = impact::BlastSizes::of(detail);
        self.detail = Some(detail);
        self.effects.sizes = sizes;
        self.prints.keep(sizes.footprints);
        self.casings.set_none(detail == 0);
    }

    /// A blast's light patch, laid with PROJECTED TEXTURES (`projected`) on
    pub fn blast_patch(&mut self, patch: blastlight::BlastLight, projected: bool) {
        if projected {
            self.spotlights.push(patch);
        }
    }

    /// A blast's scorch mark, left with PROJECTED TEXTURES on
    pub fn blast_scorch(&mut self, mark: impact::Decal, projected: bool) {
        if projected {
            impact::push_scorch(&mut self.decals, mark);
        }
    }

    /// The DETAIL LEVEL the level started with
    pub fn detail(&self) -> usize {
        self.detail.unwrap_or_default()
    }

    /// The scene for the level started over (a test run's next card on the same level): as a
    /// fresh load has it, so nothing of the last scene stays on screen. Only what the drawing
    /// loaded once to use again is kept: the shadows' picture and the first-person arms' models
    /// and pictures. Anything else, a field added later too, starts as its default.
    pub fn restart(&mut self) {
        let mut fresh = Scene { shadows: std::mem::take(&mut self.shadows).restart(), hole_cap: self.hole_cap, weather_art: self.weather_art.take(), drift_rooms: std::mem::take(&mut self.drift_rooms), footprint_art: self.footprint_art.take(), sprays: self.sprays.restart(), ..Scene::default() };
        #[cfg(feature = "viewmodel")]
        std::mem::swap(&mut fresh.arms, &mut self.arms);
        if let Some(detail) = self.detail {
            fresh.set_detail(detail);
        }
        *self = fresh;
    }

    /// The bodies the players' own pools lie under, by slot, so a pool lasts as long as the body
    /// drawn over it: the body of a player who is down (`down`), else their body still drawn
    /// where they fell (`corpses`, which keeps it after they come back), in its uniform
    /// (`worn`), else none (a standing body, which has no pool). A new fall while the last body
    /// is still drawn replaces that body, so for that frame the slot stands and the old pool goes.
    pub fn player_falls(&self, slots: usize, down: impl Fn(usize) -> Option<Npc>, worn: impl Fn(usize) -> Option<usize>) -> Vec<Npc> {
        let fall_start = |body: &Npc| match body.health.state {
            rogue_reborn::combat::NpcState::Dead { start, .. } => Some(start),
            _ => None,
        };
        (0..slots).map(|slot| {
            let kept = self.corpses.get(&slot).map(|(_, body)| body);
            match (down(slot), kept) {
                (Some(body), Some(kept)) if fall_start(&body) != fall_start(kept) => Npc::default(),
                (Some(body), _) => body,
                (None, Some(kept)) => Npc { body: worn(slot), ..kept.clone() },
                (None, None) => Npc::default(),
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::blood::{Pool, Pools};

    #[test]
    fn with_projected_textures_off_a_blast_leaves_no_patch_and_no_scorch() {
        let mut scene = Scene::default();
        let patch = || blastlight::BlastLight::spotlight([0.0; 3], &[], 1.0, 1.0);
        let mark = || impact::Decal::scorch([0.0; 3], [0.0, 1.0, 0.0], impact::SCORCH_SIZE, 0, 0.0);
        scene.blast_patch(patch(), false);
        scene.blast_scorch(mark(), false);
        assert!(scene.spotlights.is_empty() && scene.decals.is_empty());
        scene.blast_patch(patch(), true);
        scene.blast_scorch(mark(), true);
        assert_eq!((scene.spotlights.len(), scene.decals.len()), (1, 1));
    }

    #[test]
    fn a_level_keeps_the_detail_it_started_with() {
        let mut scene = Scene::default();
        scene.set_detail(0);
        assert_eq!(scene.effects.sizes, impact::BlastSizes::of(0));
        // Started over, it has it until it is set again
        scene.restart();
        assert_eq!(scene.effects.sizes, impact::BlastSizes::of(0));
    }

    #[test]
    fn a_scene_never_given_a_level_starts_over_at_medium() {
        let mut scene = Scene::default();
        scene.restart();
        assert_eq!(scene.effects.sizes, impact::BlastSizes::of(1));
    }

    #[test]
    fn a_players_pool_stays_under_their_body_for_as_long_as_it_is_drawn() {
        let fell = |at: f32, start: f32| {
            let mut body = Npc { pos: [at, 0.0, 0.0], ..Npc::default() };
            body.health.state = rogue_reborn::combat::NpcState::Dead { motion: "thdu_1", start };
            body.health.zone = 5;
            body
        };
        let mut scene = Scene::default();
        let lay = |scene: &mut Scene, down: Option<Npc>, now: f32| {
            let falls = scene.player_falls(1, |_| down.clone(), |_| Some(4));
            scene.player_pools.update(&falls, now, true, 1.0, &|_| Some(30.0), &|_, _, _| None, &|at, _| vec![vec![at]]);
        };
        // Down, and the fall over: the pool is laid
        let first = fell(0.0, 1.0);
        lay(&mut scene, Some(first.clone()), 5.0);
        assert_eq!(scene.player_pools.pools.len(), 1, "the pool under the fallen body");
        // The body is drawn where they fell (as the drawing keeps it, without its uniform)
        scene.corpses.insert(0, (1.0, Npc { body: None, ..first }));
        // They come back somewhere else: the body still lies there, and so does its pool
        lay(&mut scene, None, 6.0);
        assert_eq!(scene.player_pools.pools.len(), 1, "the pool stays while the body is drawn");
        assert_eq!(scene.player_falls(1, |_| None, |_| Some(4))[0].body, Some(4), "the kept body in its uniform");
        // They fall again elsewhere: the new body takes the old one's place, and the pool goes with it
        let second = fell(500.0, 7.0);
        lay(&mut scene, Some(second.clone()), 7.0);
        assert!(scene.player_pools.pools.is_empty(), "the old body's pool goes with it");
        scene.corpses.insert(0, (7.0, Npc { body: None, ..second.clone() }));
        lay(&mut scene, Some(second), 9.0);
        assert_eq!(scene.player_pools.pools.len(), 1, "the new body's pool");
        assert!(scene.player_pools.pools[0].pos[0] > 400.0, "under the new body");
        // The body is no longer drawn (a new round, or its time is up): its pool goes
        scene.corpses.clear();
        lay(&mut scene, None, 10.0);
        assert!(scene.player_pools.pools.is_empty());
    }

    #[test]
    fn a_restarted_scene_keeps_nothing_of_the_last() {
        let mut scene = Scene::default();
        let up = [0.0, 1.0, 0.0];
        scene.decals.push(impact::Decal::wound([0.0; 3], up));
        let pool = Pool { pos: [0.0; 3], radius: 10.0, born: 1.0, npc: 0, pieces: Vec::new() };
        scene.pools.pools.push(pool.clone());
        scene.player_pools.pools.push(pool);
        scene.wounds.add(0, Vec::new());
        scene.wounds.track([(true, 0.0)].into_iter());
        scene.effects.impact(impact::Surface::Concrete, [0.0; 3], up, [0.0, -1.0, 0.0], 3);
        scene.blast_lights.push(blastlight::BlastLight::spotlight([0.0; 3], &[], 1.0, 1.0));
        scene.spotlights.push(blastlight::BlastLight::spotlight([0.0; 3], &[], 1.0, 1.0));
        scene.door_lights.extend(rogue_reborn::doorlight::lay([50.0, 100.0, 200.0], 1, [(&[[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 200.0, 0.0], [0.0, 200.0, 0.0]][..], 1, 2)].into_iter()));
        scene.fractures.push(glass::Fracture::new(0, 1.0, &[], glass::Strike::Bullet, [0.0; 3], 0, false, 0));
        scene.cracks.strike_with(0, || glass::Cut::new(&[], [0.0; 3], glass::Strike::Blast, 2, 0));
        scene.player_flashes.shows(0, 1.0, 1.0);
        scene.npc_flashes.shows(0, 1.0, 1.0);
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        scene.casings.eject(&identity, &identity, &casings::Ejector { port: [0.0; 3], length: 1.0, shotgun: false }, 0, 1.0);
        scene.casing_pending.insert(0, 3);
        scene.remote_anim.update(1, [0.0; 3], 0.0, 0.1, rogue_reborn::net::animation::Doing::default(), |_| 30.0, 1.0, 1.0);
        scene.bodies.insert(0, BodyState::default());
        scene.corpses.insert(0, (1.0, Npc::default()));
        scene.shadows.remember(0);
        // Each of them is there to be cleared
        assert!(!scene.effects.particles.is_empty() && !scene.casings.is_empty() && !scene.remote_anim.is_empty());
        assert!(!scene.player_flashes.is_empty() && scene.shadows.remembered() == 1);
        scene.restart();
        let none = format!("{:?}", Pools::default());
        let empty = |what: &str, cleared: bool| assert!(cleared, "{what} stayed from the last scene");
        empty("decals", scene.decals.is_empty());
        empty("pools", format!("{:?}", scene.pools) == none);
        empty("player pools", format!("{:?}", scene.player_pools) == none);
        empty("wounds", format!("{:?}", scene.wounds) == format!("{:?}", rogue_reborn::wound::Wounds::default()));
        empty("particles", scene.effects.particles.is_empty() && scene.effects.puffs.is_empty());
        empty("blast lights", scene.blast_lights.is_empty());
        empty("spotlights", scene.spotlights.is_empty());
        empty("door lights", scene.door_lights.is_empty());
        empty("glass", scene.fractures.is_empty());
        empty("cracked panes", scene.cracks.is_empty());
        empty("player flashes", scene.player_flashes.is_empty());
        empty("character flashes", scene.npc_flashes.is_empty());
        empty("casings", scene.casings.is_empty());
        empty("casings owed", scene.casing_pending.is_empty());
        empty("other players' animation", scene.remote_anim.is_empty());
        empty("bodies", scene.bodies.is_empty());
        empty("corpses", scene.corpses.is_empty());
        empty("shadow steps", scene.shadows.remembered() == 0);
    }
}
