//! Setting up the game a `Setup` describes. The server and every client build their copy of
//! the game this way, so that the copies start the same.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result};

use crate::collision::{CollisionWorld, Params};
use crate::combat::Health;
use crate::map;
use crate::net::proto::Setup;
use crate::sim::characters::{Characters, Npc, place_terrorists_in};
use crate::sim::{Config, Sim};

/// A game with the characters in place and nobody playing yet
pub fn build_sim(setup: &Setup) -> Result<Sim> {
    build_sim_hunting(setup, None)
}

/// The same, a hunt's mission (`mission::Kind::random_terrorists`) with `hunt` of its random
/// terrorists started as a game played alone starts them (`mission::place_hunt`). With none, a
/// hunt has only its set teams, as a hosted game has it today.
pub fn build_sim_hunting(setup: &Setup, hunt: Option<usize>) -> Result<Sim> {
    build_sim_by(setup, hunt, crate::recording::live_file_starts(&[]), crate::recording::live_double_doors(&[]), true)
}

/// `build_sim_hunting`, the mission's teams started in file or, as a tape made before that has them, side by side,
/// and the mission's locked doors set by the double doors' rule or without it. `hunt_rules` as `apply_ruled` has it
pub fn build_sim_by(setup: &Setup, hunt: Option<usize>, file_starts: bool, double_doors: bool, hunt_rules: bool) -> Result<Sim> {
    let mut sim = build_sim_ruled(setup, double_doors, hunt_rules, |mission, level, world, c| {
        let mut teams = crate::mission::read(mission)?;
        if let Some(count) = hunt.filter(|_| crate::mission::kind_of(mission).random_terrorists()) {
            crate::mission::place_hunt(&mut teams, count, level, setup.seed)?;
        }
        // At the host's difficulty, the same for the server, every client and a replay
        // A hunt started here (a lab's run, played as a game alone is) runs its teams' drawn rules of engagement;
        // a server's game starts none
        let setting = crate::mission::Setting { difficulty: setup.difficulty, hunt_roe: hunt.is_some() && crate::recording::live_hunt_roe(&[]), file_starts, ..crate::mission::setting(mission) };
        let room_of = |p| crate::sim::room_with_floor(level, world, p);
        Ok(place_terrorists_in(&teams, setup.seed, &setting, &room_of, world, c))
    })?;
    sim.file_starts = file_starts;
    Ok(sim)
}

/// What starts `Setup::mission` for a hunt played together
const HUNT_WORD: &str = "hunt:";

/// `Setup::mission` of a hunt played together: `count` terrorists on the mission called `name`. A name,
/// not a file, so that each machine reads its own
///
/// More than the menu's most are marked as such: a recording made before a game played together took them names the number
/// asked for, and holds the menu's most.
pub fn hunt_word(count: usize, name: &str) -> String {
    word_of("", count, name)
}

/// What marks a `hunt_word` whose terrorists start in fire teams, before its count
const IN_TEAMS: &str = "~";

fn word_of(mark: &str, count: usize, name: &str) -> String {
    let more = if count > crate::mission::HUNT_MENU_MOST { "+" } else { "" };
    format!("{HUNT_WORD}{mark}{more}{count}:{name}")
}

/// What marks, after `IN_TEAMS`, that the fire teams take the places nobody sees first, as in a game played alone. A hunt
/// recorded before it was asked for has no mark and keeps its starts
const HIDDEN_FIRST: &str = "^";

/// `hunt_word` for a hunt whose terrorists start in fire teams spread over the level (the host's setting `hunt_teams`), out of
/// sight first
pub fn hunt_word_in_teams(count: usize, name: &str) -> String {
    word_of(&format!("{IN_TEAMS}{HIDDEN_FIRST}"), count, name)
}

/// The count and the mission's name of a `hunt_word`
pub fn hunt_of(mission: &str) -> Option<(usize, &str)> {
    let (count, name) = mission.strip_prefix(HUNT_WORD)?.split_once(':')?;
    let count = count.strip_prefix(IN_TEAMS).map_or(count, |c| c.strip_prefix(HIDDEN_FIRST).unwrap_or(c));
    let n: usize = count.parse().ok()?;
    let n = if count.starts_with('+') { n } else { n.min(crate::mission::HUNT_MENU_MOST) };
    Some((n, name)).filter(|(_, name)| !name.is_empty())
}

/// Whether a `hunt_word` has its terrorists start in fire teams
pub fn hunt_in_teams(mission: &str) -> bool {
    hunt_of(mission).is_some() && mission.strip_prefix(HUNT_WORD).is_some_and(|w| w.starts_with(IN_TEAMS))
}

/// Whether the fire teams of a `hunt_word` take the places nobody sees first
pub fn hunt_hidden_first(mission: &str) -> bool {
    hunt_in_teams(mission) && mission.strip_prefix(HUNT_WORD).and_then(|w| w.strip_prefix(IN_TEAMS)).is_some_and(|w| w.starts_with(HIDDEN_FIRST))
}

/// The mission file of a game set up as `setup` says, on this machine
pub fn mission_file(setup: &Setup) -> Option<PathBuf> {
    let mission = setup.mission.as_deref()?;
    match hunt_of(mission) {
        Some((_, name)) => crate::mission::named(name, setup.difficulty),
        None => Some(PathBuf::from(mission)),
    }
}

/// A level's path as every machine reads it, whichever system named it
pub fn portable_path(path: &str) -> String {
    path.replace('\\', "/")
}

/// A hunt played together: `count` terrorists as TERRORIST HUNT places them in a game played alone, by the
/// live rules and two of our hunt settings: the one that takes more than the menu's most, when more are asked for, and the fire
/// teams spread over the level, with `in_teams`, out of sight first with `hidden`. The server and every client call this with
/// the same `seed`, difficulty and words, so their terrorists are the same
#[allow(clippy::too_many_arguments)]
pub fn hunt_terrorists(mission: &Path, level: &dyn crate::level::Level, world: &CollisionWorld, characters: &mut Characters, seed: u64, difficulty: crate::mission::Difficulty, count: usize, in_teams: bool, hidden: bool) -> Result<Vec<Npc>> {
    let mut starts = crate::sim::characters::TerroristStarts::live(difficulty, &[]);
    starts.asked = Some(count);
    starts.hunt.uncapped = count > crate::mission::HUNT_MENU_MOST;
    starts.hunt_teams = in_teams;
    starts.hunt_hidden = in_teams && hidden;
    crate::sim::characters::start_terrorists(mission, level, seed, &starts, Vec::new, world, characters).map(|(npcs, _)| npcs)
}

/// `build_sim_hunting` with the mission's terrorists and hostages started by `place`: given the
/// mission's file, the level, its world and the characters to dress them from
pub fn build_sim_placing(setup: &Setup, place: impl FnOnce(&Path, &dyn crate::level::Level, &CollisionWorld, &mut Characters) -> Result<Vec<Npc>>) -> Result<Sim> {
    build_sim_ruled(setup, crate::recording::live_double_doors(&[]), true, place)
}

fn build_sim_ruled(setup: &Setup, double_doors: bool, hunt_rules: bool, place: impl FnOnce(&Path, &dyn crate::level::Level, &CollisionWorld, &mut Characters) -> Result<Vec<Npc>>) -> Result<Sim> {
    let level = Rc::new(if setup.map == "demo" {
        crate::demo::map()
    } else {
        map::read(Path::new(&setup.map)).with_context(|| format!("could not load the level {}", setup.map))?
    });
    // What bullets, grenades and eyes go through comes from the texture properties
    if setup.map != "demo" {
        crate::cxp::TextureProperties::load()?;
    }
    let mut world = CollisionWorld::from_map(&level, Params::default());
    // Before anyone is put on a floor
    world.set_original_slopes(hunt_rules && slopes_as_alone(setup));
    // No model named is none wanted
    let mut characters = (!setup.model.is_empty()).then(|| Characters::load(Path::new(&setup.model), &setup.idle)).flatten();
    // How far anyone sees in the mission, or the default with no mission
    let mission = mission_file(setup);
    let hunt = setup.mission.as_deref().and_then(hunt_of);
    if let (Some((_, name)), None) = (hunt, &mission) {
        anyhow::bail!("this game's hunt mission {name} is not among this install's missions");
    }
    let sight = mission.as_ref().map_or_else(|| crate::mission::Setting::default().sight, |m| crate::mission::max_los(m));
    let npcs = match (&mission, &mut characters) {
        (Some(mission), Some(c)) => match hunt {
            Some((count, _)) => hunt_terrorists(mission, level.as_ref(), &world, c, setup.seed, setup.difficulty, count, setup.mission.as_deref().is_some_and(hunt_in_teams), setup.mission.as_deref().is_some_and(hunt_hidden_first))?,
            None => place(mission, level.as_ref(), &world, c)?,
        },
        _ => setup.npcs.iter().map(|n| Npc {
            health: Health::new(),
            pos: n.pos,
            floor: n.floor,
            yaw: n.yaw,
            scale: n.scale,
            stagger: n.stagger,
            ..Npc::default()
        }).collect(),
    };
    let config = Config {
        magazine: setup.magazine,
        ammo: setup.ammo,
        reserve: setup.reserve,
        grenades: setup.grenades,
        speed_scale: setup.speed_scale,
        seed: setup.seed,
        culling: setup.culling,
    };
    let mut sim = Sim::new(level, world, config, characters, npcs);
    // The level's surface file, as a game played alone reads it, so that all sides agree
    if setup.map != "demo" {
        sim.load_surfaces(Path::new(&setup.map));
    }
    apply_ruled(&mut sim, setup, double_doors, hunt_rules);
    sim.sight = sight;
    // What the elite team's far sight goes by (`squad::elite::far`)
    sim.difficulty = setup.difficulty;
    if let Some(m) = &mission {
        (sim.far_clip, sim.fog_half) = crate::mission::sight_limits(m);
    }
    sim.bases = setup.bases.clone();
    sim.base_pairs = setup.base_pairs.iter().map(|p| p.bases.clone()).collect();
    sim.mark_start();
    Ok(sim)
}

/// Reads the level's floor file into a game made by `build_sim`, as the game a player joins with has it: the host's rooms, floors
/// and ladders are then the client's
pub fn load_floors(sim: &mut Sim, setup: &Setup) {
    if setup.map != "demo" {
        sim.load_ladder_walls();
    }
}

/// Applies the host's `Setup` rules and live build-shared rules to `sim`, including map and
/// mission door locks when `locked_doors` is on. Both the server (`build_sim`) and joined clients
/// call this so client and server run the same rules.
pub fn apply_setup(sim: &mut Sim, setup: &Setup) {
    apply_ruled(sim, setup, crate::recording::live_double_doors(&[]), true);
}

/// Whether the game `setup` describes is a hunt, which goes by the rules of one played alone
fn hunts(setup: &Setup) -> bool {
    setup.mission.as_deref().and_then(hunt_of).is_some()
}

/// Whether floors and walls are sorted in `setup`'s game as in one played alone: in a hunt
pub fn slopes_as_alone(setup: &Setup) -> bool {
    hunts(setup) && crate::recording::live_original_slopes()
}

/// `apply_setup`, the double doors' rule as `double_doors` has it. A hunt goes by every rule of a game played alone, the
/// host's settings over them: how the terrorists think, which ladders and ledges there are. `hunt_rules` is off for a tape
/// made before that
fn apply_ruled(sim: &mut Sim, setup: &Setup, double_doors: bool, hunt_rules: bool) {
    let alone = hunt_rules && hunts(setup);
    if alone {
        crate::recording::Rules::live(&crate::recording::LiveSettings::default(), false, &[]).apply(sim);
    }
    sim.pvp = setup.pvp;
    sim.friendly_fire = setup.friendly_fire;
    sim.respawn = setup.respawn;
    sim.climb = setup.climb;
    sim.lean_move = setup.lean_move;
    sim.free_doors = setup.fluid_doors;
    sim.smoke_cloud = setup.smoke_cloud;
    sim.corpse_settle = setup.corpse_settle;
    sim.death_fall_speed = setup.death_fall_speed;
    sim.modern_handling = setup.modern_handling;
    sim.corpse_clear = setup.corpse_clear;
    // The original's own rule, so on for every game: client and server share the build
    sim.ladder_run = true;
    // A grenade meets the level around it, whoever stands where: the same build on both sides
    sim.thrown_collision = true;
    // The original's ledge climb, likewise on for every game
    sim.ledge_climb = crate::recording::live_ledge_climb();
    sim.ledge_measure = crate::recording::live_ledge_measure();
    sim.fall_pace = crate::recording::live_fall_pace();
    sim.portal_lines = crate::recording::live_portal_lines();
    sim.door_sounds = crate::recording::live_door_sounds();
    sim.adoors_open = crate::recording::live_adoors_open();
    sim.glass_bounce = crate::recording::live_glass_bounce();
    sim.thrown_one_room = crate::recording::live_thrown_one_room();
    sim.pane_bullets = crate::recording::live_pane_bullets();
    sim.pane_blasts = crate::recording::live_pane_blasts();
    sim.door_glass = crate::recording::live_door_glass();
    sim.eye_rooms = crate::recording::live_eye_rooms();
    // Set before the mission's door states: a locked one takes its linked leaves
    sim.double_doors = double_doors;
    sim.locked_doors = crate::recording::live_locked_doors();
    if sim.locked_doors {
        sim.apply_map_locks();
        if let Some(mission) = mission_file(setup) {
            sim.apply_door_states(&crate::mission::layout(&mission).door_states);
        }
    }
    sim.mission_objects = crate::recording::live_mission_objects();
    sim.weapon_zooms = crate::recording::live_weapon_zooms();
    sim.shot_one_room = crate::recording::live_shot_one_room();
    sim.zoom_steps = crate::recording::live_zoom_steps();
    sim.set_floor_bound(crate::recording::live_floor_bound());
    sim.hostage_leaf_wait = crate::recording::live_hostage_leaf_wait();
    sim.floor_stand_safe = crate::recording::live_floor_stand_safe();
    sim.hostage_follow = crate::recording::live_hostage_follow();
    sim.track_loops = crate::recording::live_track_loops();
    sim.plan_steps = crate::recording::live_plan_steps();
    sim.animated_doors = crate::recording::live_animated_doors();
    sim.plan_steps_more = crate::recording::live_plan_steps_more();
    sim.escort_sight = crate::recording::live_escort_sight();
    sim.team_zones = crate::recording::live_team_zones();
    // Any other network game runs no original brain, which hostages engaged on sight, giving up and shared targets all need:
    // they stay off, and its recordings do not claim them
    sim.no_surrender |= !alone;
    sim.held_auto = crate::recording::live_held_auto(&[]);
    sim.fight_on_the_move = crate::recording::live_fight_on_the_move(&[]);
    sim.spread_by_gait = crate::recording::live_spread_by_gait(&[]);
    sim.terrorist_crossfire = crate::recording::live_terrorist_crossfire(&[]);
    sim.squeeze_out = crate::recording::live_squeeze_out(&[]);
    sim.viewer_ray = crate::recording::live_viewer_ray(&[]);
    sim.quiet_rifles = crate::recording::live_quiet_rifles(&[]);
    sim.real_frags = crate::recording::live_real_frags(&[]);
    sim.frag_doors = crate::recording::live_frag_doors(&[]);
    sim.frag_fragments = crate::recording::live_frag_fragments(&[]);
    sim.terrorist_posts = crate::recording::live_terrorist_posts(&[]);
    sim.team_follow = crate::recording::live_team_follow(&[]);
    sim.team_pace = crate::recording::live_team_pace(&[]);
    sim.ladder_motions = crate::recording::live_ladder_motions(&[]);
    sim.motion_clock = crate::recording::live_motion_clock(&[]);
    sim.hostage_returns = crate::recording::live_hostage_returns(&[]);
    sim.hostage_strip_ways = crate::recording::live_hostage_strip_ways(&[]);
    sim.body_rooms = crate::recording::live_body_rooms();
    sim.closed_head_aim = crate::recording::live_closed_head_aim();
    sim.hostage_enemy = crate::recording::live_hostage_enemy(&[]);
    sim.hunt_holds = crate::recording::live_hunt_holds(&[]);
    sim.radio_lines = crate::recording::live_radio_lines(&[]);
    sim.grenade_location = crate::recording::live_grenade_location(&[]);
    sim.walk_sweep = crate::recording::live_walk_sweep(&[]);
    sim.area_floors = crate::recording::live_area_floors(&[]);
    sim.human_collision = crate::recording::live_human_collision(&[]);
    sim.fire_select = crate::recording::live_fire_select(&[]);
    sim.gun_handling = crate::recording::live_gun_handling(&[]);
    sim.terrorist_pace = crate::recording::live_terrorist_pace(&[]);
    sim.tap_growth = crate::recording::live_tap_growth(&[]);
    sim.bullet_sight = crate::recording::live_bullet_sight(&[]);
    sim.set_eye_heights(crate::recording::live_eye_heights(&[]));
    sim.set_sound_layers(crate::recording::live_sound_layers(&[]));
    sim.aim_reopens = crate::recording::live_aim_reopens(&[]);
    sim.shot_through_glass = crate::recording::live_shot_through_glass(&[]);
    sim.rainbow_deaths = crate::recording::live_rainbow_deaths(&[]);
    sim.object_shapes = crate::recording::live_object_shapes(&[]);
    sim.link_floor = crate::recording::live_link_floor(&[]);
    sim.hostage_ladders = crate::recording::live_hostage_ladders(&[]);
    sim.set_vehicle_rule(crate::recording::live_vehicles(&[]));
    sim.set_vehicle_damage_rule(crate::recording::live_vehicle_damage(&[]));
    sim.climb_first = crate::recording::live_climb_first(&[]);
    sim.charge_rules = crate::recording::live_charge_rules(&[]);
    sim.follow_floor = crate::recording::live_follow_floor(&[]);
    sim.objects_break = crate::recording::live_objects_break(&[]);
    sim.objects_fall = crate::recording::live_objects_fall(&[]);
    sim.stock_ai_leftovers = crate::recording::live_stock_ai_leftovers(&[]);
    sim.hostage_fright = crate::recording::live_hostage_fright(&[]);
    sim.bullet_stun = crate::recording::live_bullet_stun(&[]);
    sim.hostage_backs_out = crate::recording::live_hostage_backs_out(&[]);
    sim.climb_front = crate::recording::live_climb_front(&[]);
    sim.falls_hurt = crate::recording::live_falls_hurt(&[]);
    sim.stock_ai_rest = crate::recording::live_stock_ai_rest(&[]);
    sim.round_rooms = crate::recording::live_round_rooms(&[]);
    sim.timed_goals = crate::recording::live_timed_goals(&[]);
    sim.mission_verdicts = crate::recording::live_mission_verdicts(&[]);
    sim.small_sounds = crate::recording::live_small_sounds(&[]);
    sim.bloom_by_speed = crate::recording::live_bloom_by_speed(&[]);
    sim.bloom_on_sprint = crate::recording::live_bloom_on_sprint(&[]);
    sim.terrorist_legs = crate::recording::live_terrorist_legs(&[]);
    sim.blast_senses = crate::recording::live_blast_senses(&[]);
    sim.lost_enemy_zones = crate::recording::live_lost_enemy_zones(&[]);
    sim.terrorist_climb = crate::recording::live_terrorist_climb(&[]);
    sim.followers_run = crate::recording::live_followers_run(&[]);
    sim.own_stats = crate::recording::live_own_stats(&[]);
    sim.trigger_rules = crate::recording::live_trigger_rules(&[]);
    sim.reload_rules = crate::recording::live_reload_rules(&[]);
    sim.hands_busy = crate::recording::live_hands_busy(&[]);
    sim.yield_legs = crate::recording::live_yield_legs(&[]);
    sim.objective_objects = crate::recording::live_objective_objects(&[]);
    sim.object_links = crate::recording::live_object_links(&[]);
    sim.peek_rules = crate::recording::live_peek_rules(&[]);
    sim.gesture_arms = crate::recording::live_gesture_arms(&[]);
    sim.world.rail_gaps = crate::recording::live_rail_gaps(&[]);
    sim.pace_rules = crate::recording::live_pace_rules(&[]);
    sim.through_people = crate::recording::live_through_people(&[]);
    sim.throw_motion = crate::recording::live_throw_motion(&[]);
    sim.escort_follow = crate::recording::live_escort_follow(&[]);
    sim.hostages_hold_back = crate::recording::live_hostages_hold_back(&[]);
    sim.operating_door = crate::recording::live_operating_door(&[]);
    sim.set_map_objects(crate::recording::live_map_objects(&[]));
    sim.load_pace = crate::recording::live_load_pace(&[]);
    sim.chosen_ammo = crate::recording::live_chosen_ammo(&[]);
    sim.file_starts = crate::recording::live_file_starts(&[]);
    sim.auto_doors = crate::recording::live_auto_doors();
    sim.door_destroyed = crate::recording::live_door_destroyed(&[]);
    sim.blast_rules = crate::recording::live_blast_rules(&[]);
    sim.set_launched_rounds(crate::recording::live_launched_rounds(&[]));
    sim.doors_stop_blasts = setup.doors_stop_blasts && sim.blast_rules;
    sim.footsteps_heard = setup.footsteps_heard;
    sim.elite_balance = setup.elite_balance;
    sim.set_leaf_concealment(setup.leaf_concealment);
    sim.body_clearance = setup.body_clearance;
    // Bodies fall onto the floor of the room under them, likewise on for every game
    sim.fall_floor_room = crate::recording::live_fall_floor_room();
    sim.falls_keep_storey = crate::recording::live_falls_keep_storey();
    // Blasts and flashes look for a man by the floor he stands on, on for every game
    sim.men_by_floor = crate::recording::live_men_by_floor();
    sim.mission_plates = crate::recording::live_mission_plates();
    sim.plate_sets_off = crate::recording::live_plate_sets_off();
    sim.mission_sounds = crate::recording::live_mission_sounds();
    if let Some(open) = setup.doors_open {
        sim.set_doors_open(open);
    }
    if let Some(mission) = mission_file(setup) {
        sim.load_vehicles(&mission);
        let layout = crate::mission::layout(&mission);
        sim.set_map_marks(&layout);
        sim.set_mission_plates(layout.plates);
        sim.set_mission_sounds(layout.emitters);
        sim.cold_rooms = crate::mission::cold_rooms(&mission);
    }
    // Last: the men are dealt their guns by the rules above
    crate::net::seats::seat(sim, &setup.seats);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_game_goes_by_the_teams_pace_and_the_hostage_who_returns_and_its_tape_says_so() {
        use crate::recording::RuleFlags;
        let sim = build_sim(&crate::net::lab::demo_setup()).unwrap();
        assert!(sim.team_pace && sim.hostage_returns);
        let flags = RuleFlags::of_sim(&sim);
        assert!(flags.has(RuleFlags::TEAM_PACE) && flags.has(RuleFlags::HOSTAGE_RETURNS));
    }

    // Needs no game data: a hunt whose mission is not here still goes by its rules
    #[test]
    fn a_hunt_goes_by_the_rules_of_a_game_played_alone() {
        let mut alone = build_sim(&crate::net::lab::demo_setup()).unwrap();
        crate::recording::Rules::live(&crate::recording::LiveSettings::default(), false, &[]).apply(&mut alone);
        let mut served = build_sim(&crate::net::lab::demo_setup()).unwrap();
        let rules = |s: &Sim| [
            s.original_brain, s.original_terrorists, s.original_hearing, s.heard_reaction, s.fear_and_stealth, s.fear_reactions, s.lost_target, s.stun_reaction,
            s.terrorist_barks, s.terrorist_doors, s.aim_at_seen_part, s.advance_retarget, s.shared_targets, s.hostage_surrender, s.no_surrender, s.armour_damage, s.original_flash,
            // What can be climbed and walked on, and what bodies meet
            s.ladder_walls, s.wall_strips, s.open_leaves, s.player_bodies, s.swing_axis(),
        ];
        assert_ne!(rules(&served), rules(&alone), "a team game has none of them");
        apply_setup(&mut served, &Setup { mission: Some(hunt_word(5, "nowhere")), ..crate::net::lab::demo_setup() });
        assert_eq!(rules(&served), rules(&alone));
        // The host's own settings stay his
        apply_setup(&mut served, &Setup { mission: Some(hunt_word(5, "nowhere")), lean_move: true, friendly_fire: false, modern_handling: true, fluid_doors: true, ..crate::net::lab::demo_setup() });
        assert!(served.lean_move && !served.friendly_fire && served.modern_handling && served.free_doors);
    }

    // The embassy's outer ladder is one of the level's wall strips alone
    #[test]
    fn a_hunt_has_the_ladders_of_a_game_played_alone() {
        let map = "data/map/cl01/cl01.map";
        if crate::mission::named("cl01_tht", crate::mission::Difficulty::Medium).is_none() || !Path::new(map).exists() {
            return;
        }
        let setup = Setup { map: map.to_string(), mission: Some(hunt_word(5, "cl01_tht")), ..crate::net::lab::demo_setup() };
        let mut hunt = build_sim(&setup).unwrap();
        load_floors(&mut hunt, &setup);
        let mut alone = build_sim(&Setup { mission: None, ..setup.clone() }).unwrap();
        load_floors(&mut alone, &setup);
        assert_ne!(hunt.ladders.len(), alone.ladders.len(), "a team game keeps the ladders it has");
        alone.use_live_ladders(&[]);
        let feet = |s: &Sim| s.ladders.iter().map(|l| [l.bottom, l.top]).collect::<Vec<_>>();
        assert_eq!(feet(&hunt), feet(&alone));
    }

    // The mission's locked doors are set as the sim is built: an older tape's rule has to be in by then
    #[test]
    fn a_sim_is_built_with_the_double_doors_rule_it_is_asked_for() {
        let setup = crate::net::lab::demo_setup();
        for rule in [false, true] {
            assert_eq!(build_sim_by(&setup, None, true, rule, true).unwrap().double_doors, rule);
        }
    }
    use crate::net::link::MAX_PACKET;
    use crate::net::proto::ToClient;
    use crate::recording::RuleFlags;

    #[test]
    fn everyone_places_the_missions_terrorists_alike_from_a_setup_that_fits_a_datagram() {
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            seats: Vec::new(),
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&setup).unwrap());
        // The most terrorists on any level at medium
        assert_eq!(server.npcs.len(), 29);
        assert!(server.npcs.iter().all(|n| n.body.is_some() && n.stance.is_some()));
        let at = |s: &Sim| s.npcs.iter().map(|n| (n.pos, n.yaw, n.body, n.stance)).collect::<Vec<_>>();
        assert_eq!(at(&server), at(&client));
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup, mods: Vec::new() }.encode();
        assert!(bytes.len() <= MAX_PACKET, "{} bytes", bytes.len());
    }

    #[test]
    fn a_host_has_the_levels_floors_and_so_has_its_recording_from_the_use_keys_rooms_on() {
        use crate::recording::RuleFlags;
        let map = "data/map/rm19/rm19.map";
        if !Path::new(map).exists() {
            return;
        }
        let setup = Setup { map: map.to_string(), ..crate::net::lab::demo_setup() };
        let mut host = build_sim(&setup).unwrap();
        load_floors(&mut host, &setup);
        assert!(host.sht.is_some());
        for (flags, floors) in [(RuleFlags::default(), false), (RuleFlags::from_bits(RuleFlags::CHARGE_RULES).unwrap(), true)] {
            let rec = crate::net::record::ServerRecording { version: 30, build: "test".to_string(), flags, setup: setup.clone(), spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
            assert_eq!(rec.start().unwrap().sht.is_some(), floors, "a tape made without them plays without them");
        }
    }

    /// The server's terrorists hear footsteps as the host set it, and its tape keeps that, one made before
    /// the setting with them heard
    #[test]
    fn a_servers_game_has_the_hosts_terrorist_numbers_and_its_tape_keeps_them() {
        use crate::sim::brain::balance::{Balance, row};
        let numbers = Balance { notice: 0.7, reaction: 0.2, spread: 1.4, near: 900.0, settle: 0.8 };
        for balance in [None, Some(row(crate::mission::Difficulty::Easy)), Some(numbers)] {
            let setup = Setup { elite_balance: balance, ..crate::net::lab::demo_setup() };
            let sim = build_sim(&setup).unwrap();
            assert_eq!(sim.elite_balance, balance);
            let flags = RuleFlags::of_sim(&sim);
            assert_eq!(flags.has(RuleFlags::ELITE_BALANCE), balance.is_some());
            let rec = crate::net::record::ServerRecorder::new("test", setup, Vec::new(), flags).recording(&sim);
            let bytes = rec.to_bytes();
            let back = crate::net::record::ServerRecording::from_bytes(&bytes).unwrap();
            assert_eq!((back.setup.elite_balance, back.start().unwrap().elite_balance), (balance, balance));
            assert_eq!(back.to_bytes(), bytes);
        }
    }

    #[test]
    fn a_servers_game_takes_leaves_as_concealment_by_the_hosts_setting_and_its_tape_keeps_it() {
        for on in [false, true] {
            let setup = Setup { leaf_concealment: on, ..crate::net::lab::demo_setup() };
            let sim = build_sim(&setup).unwrap();
            assert_eq!(sim.leaf_concealment(), on);
            let flags = RuleFlags::of_sim(&sim);
            assert_eq!(flags.has(RuleFlags::LEAF_CONCEALMENT), on);
            let rec = crate::net::record::ServerRecorder::new("test", setup, Vec::new(), flags).recording(&sim);
            let back = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
            assert_eq!(back.start().unwrap().leaf_concealment(), on);
        }
    }

    #[test]
    fn a_servers_game_hears_footsteps_by_the_hosts_setting_and_its_tape_keeps_it() {
        for heard in [false, true] {
            let setup = Setup { footsteps_heard: heard, ..crate::net::lab::demo_setup() };
            let sim = build_sim(&setup).unwrap();
            assert_eq!(sim.footsteps_heard, heard);
            let flags = RuleFlags::of_sim(&sim);
            assert_eq!(flags.has(RuleFlags::FOOTSTEPS_UNHEARD), !heard);
            let rec = crate::net::record::ServerRecorder::new("test", setup, Vec::new(), flags).recording(&sim);
            let back = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
            assert_eq!((back.setup.footsteps_heard, back.start().unwrap().footsteps_heard), (heard, heard));
        }
        let old = crate::net::record::ServerRecording { version: 30, build: "test".to_string(), flags: RuleFlags::default(), setup: Setup { footsteps_heard: false, ..crate::net::lab::demo_setup() }, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
        assert!(old.start().unwrap().footsteps_heard, "a tape without the bit");
    }

    /// The hall on rm02's second deck: the outside of the ship has a wall across its open end, which stops no one
    /// who stands in the hall
    #[test]
    fn the_squads_way_goes_through_an_opening_only_the_ships_outside_walls_off() {
        let map = "data/map/rm02/rm02.map";
        if !Path::new(map).exists() {
            return;
        }
        let setup = Setup { map: map.to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = build_sim(&setup).unwrap();
        load_floors(&mut sim, &setup);
        let (beside, hall) = ([28460.0f32, 33127.0, 31170.0], [28680.0f32, 33127.0, 31170.0]);
        // A man walks in from the hall beside it
        let slot = sim.add_player(beside).unwrap();
        let mut walk = crate::sim::Input { forward: true, ..Default::default() };
        walk.set_look(270.0, 0.0);
        let inputs: Vec<_> = (0..=slot).map(|k| if k == slot { walk } else { Default::default() }).collect();
        for _ in 0..120 {
            sim.tick(&inputs, crate::sim::TICK);
        }
        assert!(sim.players[slot].player.pos[0] > hall[0], "{:?}", sim.players[slot].player.pos);
        // And the squad's way leads there, and on into the washroom
        let nav = crate::net::tactics::Navigation::for_squad_from(&sim, map, &[beside]);
        let rooms = |p| sim.standing_rooms(p, None).0;
        for to in [hall, [29086.0, 33127.0, 31295.0]] {
            assert!(nav.grid.path(&sim.world, beside, &rooms(beside), to, &rooms(to), &[]).is_some(), "{to:?}");
        }
    }

    #[test]
    fn a_game_recorded_at_hard_replays_at_hard() {
        use crate::mission::Difficulty;
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), Difficulty::Medium) else { return };
        let setup = Setup {
            seats: Vec::new(),
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: true, death_fall_speed: 1.0, modern_handling: false, corpse_clear: true, difficulty: Difficulty::Hard, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let limits = |s: &Sim| s.npcs.iter().map(|n| n.health.limit).collect::<Vec<_>>();
        let server = build_sim(&setup).unwrap();
        // Built at Easy, some take fewer wounds than at Hard
        let easy = build_sim(&Setup { difficulty: Difficulty::Easy, ..setup.clone() }).unwrap();
        assert_ne!(limits(&server), limits(&easy), "the difficulty changes none of the terrorists, so the test shows little");
        assert!(server.corpse_settle);
        // The recording carries the difficulty and the setting, and its replay builds the same game
        let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
        let back = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap();
        assert_eq!((back.setup.difficulty, back.setup.corpse_settle), (Difficulty::Hard, true));
        let replay = back.start().unwrap();
        assert_eq!(limits(&replay), limits(&server));
        assert!(replay.corpse_settle);
    }

    #[test]
    fn a_client_follows_the_hosts_fall_speed() {
        // A client builds its game from the setup the host sends as it joins, never from its own
        // setting: a host at 2 and a client whose own is 1, and the other way round
        for host in [2.0, 1.0] {
            let setup = Setup { death_fall_speed: host, ..crate::net::lab::demo_setup() };
            let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone(), mods: Vec::new() }.encode();
            let ToClient::Accept { setup: sent, .. } = ToClient::decode(&bytes).unwrap() else { panic!("not an accept") };
            assert_eq!(sent, setup);
            let client = build_sim(&sent).unwrap();
            assert_eq!(client.death_fall_speed, host);
            let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
            let replay = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap().start().unwrap();
            assert_eq!(replay.death_fall_speed, host, "a server recording replays at the host's speed");
        }
        // The mission's terrorists are terrorists on every copy
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            seats: Vec::new(),
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 2.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&setup).unwrap());
        let flags = |s: &Sim| s.npcs.iter().map(|n| n.terrorist).collect::<Vec<_>>();
        assert_eq!(flags(&server), flags(&client));
        assert!(server.npcs.iter().any(|n| n.terrorist));
        assert_eq!(client.death_fall_speed, 2.0);
    }

    #[test]
    fn a_server_game_never_has_plan_execution() {
        // A server's game has no plan teams: the server, each client and a server recording's
        // replay all build it here, with the rule off, so they agree
        let setup = crate::net::lab::demo_setup();
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone(), mods: Vec::new() }.encode();
        let ToClient::Accept { setup: sent, .. } = ToClient::decode(&bytes).unwrap() else { panic!("not an accept") };
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&sent).unwrap());
        assert!(!server.plan_execution && !client.plan_execution);
        // Nor does it aim at the part of someone seen: the server runs the terrorists as before
        assert!(!server.aim_at_seen_part && !client.aim_at_seen_part);
        let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
        let replay = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap().start().unwrap();
        assert!(!replay.plan_execution && !replay.aim_at_seen_part);
    }

    #[test]
    fn a_server_game_never_has_armour_damage() {
        // The server, each client and a server recording's replay all build the game here, with
        // the rule off, so they agree: everyone is hit as one in light armor
        let setup = crate::net::lab::demo_setup();
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone(), mods: Vec::new() }.encode();
        let ToClient::Accept { setup: sent, .. } = ToClient::decode(&bytes).unwrap() else { panic!("not an accept") };
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&sent).unwrap());
        assert!(!server.armour_damage && !client.armour_damage);
        let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
        let replay = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap().start().unwrap();
        assert!(!replay.armour_damage);
    }

    #[test]
    fn a_server_game_has_none_of_the_four() {
        // The terrorists' four rules of hearing, reaction, the rest and fear: off on the server,
        // each client and a server recording's replay alike, so they agree
        let setup = crate::net::lab::demo_setup();
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone(), mods: Vec::new() }.encode();
        let ToClient::Accept { setup: sent, .. } = ToClient::decode(&bytes).unwrap() else { panic!("not an accept") };
        // (and none of our own ways, kept as settings)
        let four = |s: &Sim| [s.original_hearing, s.heard_reaction, s.original_terrorists, s.fear_reactions]
            .into_iter().chain([s.hear_through_walls, s.walk_to_any_sound, s.room_centre_patrol, s.bored_body_notice, s.panic_to_cover, s.generated_cover, s.operative_sight, s.hostage_flash, s.effective_flashes]).any(|on| on);
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&sent).unwrap());
        assert!(!four(&server) && !four(&client));
        let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
        let replay = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap().start().unwrap();
        assert!(!four(&replay));
    }

    #[test]
    fn a_client_follows_the_hosts_handling() {
        // A client builds its game from the setup the host sends, never from its own setting: a
        // host on modern and a client whose own is original, and the other way round
        let walked = |sim: &mut Sim| {
            let walk = crate::sim::Input { run: true, forward: true, ..Default::default() };
            for _ in 0..30 {
                sim.tick(&[walk], crate::sim::TICK);
            }
            sim.players[0].aim.angle
        };
        let mut spreads = Vec::new();
        for host in [true, false] {
            let setup = Setup { modern_handling: host, ..crate::net::lab::demo_setup() };
            let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone(), mods: Vec::new() }.encode();
            let ToClient::Accept { setup: sent, .. } = ToClient::decode(&bytes).unwrap() else { panic!("not an accept") };
            assert_eq!(sent, setup);
            let mut client = build_sim(&sent).unwrap();
            assert_eq!(client.modern_handling, host);
            client.add_player([0.0, 0.0, -350.0]);
            spreads.push(walked(&mut client));
            let rec = crate::net::record::ServerRecording { version: 14, build: "test".to_string(), flags: Default::default(), setup, spawns: Vec::new(), ticks: Vec::new(), checks: Vec::new(), radio: None };
            let replay = crate::net::record::ServerRecording::from_bytes(&rec.to_bytes()).unwrap().start().unwrap();
            assert_eq!(replay.modern_handling, host, "a server recording replays with the host's handling");
        }
        // The host's modern handling runs with the wider spread
        assert!(spreads[0] > spreads[1], "{spreads:?}");
    }

    #[test]
    fn a_new_round_puts_back_the_glass_the_doors_and_the_characters() {
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            seats: Vec::new(),
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let mut sim = build_sim(&setup).unwrap();
        assert!(!sim.panes.is_empty() && !sim.doors.is_empty());
        // Straight at the first pane, from a little in front of it
        let t = &sim.panes[0].tris[0].p;
        let (e1, e2) = ([0, 1, 2].map(|k| t[1][k] - t[0][k]), [0, 1, 2].map(|k| t[2][k] - t[0][k]));
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = n.map(|v| v / len);
        let c = sim.panes[0].center();
        let from = [0, 1, 2].map(|k| c[k] + n[k] * 20.0);
        let to_pane = |sim: &Sim| sim.world.raycast(from, n.map(|v| -v), 25.0);
        assert!(to_pane(&sim).is_some_and(|d| (d - 20.0).abs() < 1.0));
        let (doors, npcs) = (sim.door_states.iter().map(|d| d.open).collect::<Vec<_>>(), sim.npcs.iter().map(|n| n.pos).collect::<Vec<_>>());

        // A round's damage: the pane broken, every door open, a character moved and a grenade out
        sim.broken_at[0] = Some(1.0);
        let name = sim.panes[0].name.clone();
        sim.world.switch_off(&name);
        assert!(to_pane(&sim).is_none_or(|d| d > 21.0));
        sim.set_doors_open(1.0);
        sim.npcs[0].pos[0] += 500.0;
        sim.add_player([0.0; 3]);
        let by = sim.occupant(0);
        sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade::thrown([0.0; 3], [0.0, 1.0, 0.0], 0.5, [0.0; 3]), owner: 0, by, side: None, def: None, room: None, flying: Default::default() });

        sim.new_round(5);
        assert!(sim.broken_at.iter().all(Option::is_none));
        assert!(to_pane(&sim).is_some_and(|d| (d - 20.0).abs() < 1.0), "the pane is not back");
        assert_eq!(sim.door_states.iter().map(|d| d.open).collect::<Vec<_>>(), doors);
        assert_eq!(sim.npcs.iter().map(|n| n.pos).collect::<Vec<_>>(), npcs);
        assert!(sim.thrown.is_empty());

        // A client whose copy still has the pane broken puts it back from a snapshot
        let mut client = build_sim(&setup).unwrap();
        client.broken_at[0] = Some(1.0);
        client.world.switch_off(&name);
        crate::net::proto::Snapshot::capture(&sim, 10, 0, 0).apply(&mut client, 0);
        assert!(client.broken_at[0].is_none());
        assert!(to_pane(&client).is_some_and(|d| (d - 20.0).abs() < 1.0), "the client's pane is not back");
    }

    #[test]
    fn a_clients_copy_of_a_thrown_flashbang_and_smoke_grenade_is_not_a_frag() {
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            seats: Vec::new(),
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let mut server = build_sim(&setup).unwrap();
        server.add_player([0.0; 3]);
        let by = server.occupant(0);
        for def in [None, Some(crate::equipment::GrenadeDef::flashbang()), Some(crate::equipment::GrenadeDef::smoke())] {
            server.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade::thrown([0.0; 3], [0.0, 1.0, 0.0], 0.5, [0.0; 3]), owner: 0, by, side: None, def: def.map(std::rc::Rc::new), room: None, flying: Default::default() });
        }
        let mut client = build_sim(&setup).unwrap();
        client.add_player([0.0; 3]);
        let snap = crate::net::proto::Snapshot::capture(&server, 10, 0, 0);
        snap.apply(&mut client, 0);
        let models: Vec<String> = client.thrown.iter().map(|t| t.def.as_ref().map_or("grenade.sob".to_string(), |d| d.model.clone())).collect();
        assert_eq!(models, ["grenade.sob", "flashbang.sob", "rsw_smokegrenade.qob"]);
        // ...and what a frame of the snapshot says it is, for drawing
        assert_eq!(snap.thrown.iter().map(|t| t.kind).collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn build_sim_applies_map_and_mission_door_locks_when_locked_doors_is_on() {
        let map = "data/map/cl01/cl01.map";
        if Path::new(map).exists() {
            let setup = Setup { map: map.to_string(), model: String::new(), mission: None, ..crate::net::lab::demo_setup() };
            let sim = build_sim(&setup).unwrap();
            assert!(sim.locked_doors);
            assert!(!sim.gadgets.locked.is_empty(), "cl01 map-locked doors should be locked by build_sim");
        }
        let rm06_map = "data/map/rm06/rm06.map";
        if let (true, Some(mis)) = (Path::new(rm06_map).exists(), crate::util::find_named(Path::new("data/mission"), "RM06.mis")) {
            let setup = Setup { map: rm06_map.to_string(), model: String::new(), mission: Some(mis.display().to_string()), ..crate::net::lab::demo_setup() };
            let sim = build_sim(&setup).unwrap();
            assert_eq!(sim.gadgets.locked.len(), 8, "RM06 DoorStates locks should be applied by build_sim");
        }
    }

    #[test]
    fn a_hunt_is_named_not_pathed_so_each_machine_reads_its_own() {
        assert_eq!(hunt_word(30, "rm05_tht"), "hunt:30:rm05_tht");
        assert_eq!(hunt_of("hunt:30:rm05_tht"), Some((30, "rm05_tht")));
        assert_eq!(hunt_of(&hunt_word(40, "rm05_tht")), Some((40, "rm05_tht")));
        assert_eq!(hunt_of("hunt:40:rm05_tht"), Some((30, "rm05_tht")), "a recording of before holds the menu's most");
        for other in ["data/mission/RM05.mis", "hunt:", "hunt:x:rm05_tht", "hunt:30:", ""] {
            assert_eq!(hunt_of(other), None, "{other}");
            assert!(!hunt_in_teams(other) && !hunt_hidden_first(other), "{other}");
        }
        assert_eq!(portable_path("data/map\\rm05\\rm05.map"), "data/map/rm05/rm05.map");
    }

    #[test]
    fn a_hunts_word_of_before_the_hidden_places_says_nothing_of_them() {
        assert_eq!((hunt_of("hunt:~+100:rm05_tht"), hunt_in_teams("hunt:~+100:rm05_tht"), hunt_hidden_first("hunt:~+100:rm05_tht")), (Some((100, "rm05_tht")), true, false));
        assert_eq!(hunt_word_in_teams(100, "rm05_tht"), "hunt:~^+100:rm05_tht");
        assert!(!hunt_hidden_first("hunt:^30:rm05_tht"));
    }

    #[test]
    fn a_hunt_places_the_terrorists_asked_for_the_same_on_every_machine() {
        let map = "data/map/rm05/rm05.map";
        if !Path::new(map).exists() {
            return;
        }
        for (count, in_teams) in [(17, false), (40, false), (17, true), (100, true)] {
            let word = if in_teams { hunt_word_in_teams(count, "rm05_tht") } else { hunt_word(count, "rm05_tht") };
            assert_eq!((hunt_of(&word), hunt_in_teams(&word), hunt_hidden_first(&word)), (Some((count, "rm05_tht")), in_teams, in_teams), "{word}");
            let setup = Setup { map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(), mission: Some(word), npcs: Vec::new(), ..crate::net::lab::demo_setup() };
            let file = mission_file(&setup).expect("the hunt's mission");
            assert!(file.to_string_lossy().to_ascii_lowercase().contains("rm05_tht"), "{file:?}");
            let (server, client) = (build_sim(&setup).unwrap(), build_sim(&setup).unwrap());
            assert_eq!(server.npcs.iter().filter(|n| n.terrorist).count(), count);
            let at = |s: &Sim| s.npcs.iter().map(|n| (n.pos, n.yaw)).collect::<Vec<_>>();
            assert_eq!(at(&server), at(&client));
            if in_teams {
                // Spread and off the insertion zones: nobody starts in one, and no two on one spot
                let zones = crate::mission::layout(&file).insertions;
                let feet: Vec<[f32; 3]> = server.npcs.iter().filter(|n| n.terrorist).map(|n| [n.pos[0], n.floor, n.pos[2]]).collect();
                let inside = |p: &[f32; 3]| zones.iter().any(|z| (0..3).all(|k| (z.min[k]..=z.max[k]).contains(&p[k])));
                assert!(!zones.is_empty() && !feet.iter().any(inside));
                let near = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
                let least = feet.iter().enumerate().flat_map(|(k, a)| feet[..k].iter().map(move |b| near(a, b))).fold(f32::MAX, f32::min);
                assert!(least >= crate::sim::hunt_spawn::GAPS[2] - 1.0, "{count}: two start {least} apart");
            }
        }
    }

    /// The cruise ship's hunt with 100 terrorists: in fire teams they bunch less and leave less of it empty than the original's draw
    #[test]
    fn a_hundred_in_fire_teams_spread_over_the_cruise_ship() {
        let map = "data/map/BT03/BT03.map";
        if !Path::new(map).exists() {
            return;
        }
        let points = crate::sim::rules::hunt_points_of(&crate::level::Level::graph(&map::read(Path::new(map)).unwrap()).unwrap().unwrap());
        let of = |word: String| {
            let setup = Setup { map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(), mission: Some(word), npcs: Vec::new(), ..crate::net::lab::demo_setup() };
            let men: Vec<[f32; 3]> = build_sim(&setup).unwrap().npcs.iter().filter(|n| n.terrorist).map(|n| [n.pos[0], n.floor, n.pos[2]]).collect();
            let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
            let bunch = men.iter().map(|&a| men.iter().filter(|&&b| apart(a, b) < 600.0).count()).max().unwrap();
            // How far most of the ship is from a terrorist
            let mut far: Vec<f32> = points.iter().map(|&(_, p)| men.iter().map(|&m| apart(p, m)).fold(f32::MAX, f32::min)).collect();
            far.sort_by(f32::total_cmp);
            (men.len(), bunch, far[far.len() * 9 / 10])
        };
        let (drawn, teams) = (of(hunt_word(100, "BT03_THT")), of(hunt_word_in_teams(100, "BT03_THT")));
        assert_eq!((drawn.0, teams.0), (100, 100));
        assert!(teams.1 < drawn.1 && teams.2 < drawn.2, "fire teams {teams:?} against {drawn:?}");
    }

    /// The jungle with 120 terrorists: a split-screen hunt started ten of them in plain sight, one 10 m from the players, while places
    /// out of sight were left. A word of before keeps its starts
    #[test]
    fn a_hunt_played_together_starts_out_of_sight_first_as_one_played_alone() {
        if crate::test_data_missing() {
            return;
        }
        let mut told = 0;
        for name in ["CR01_THT", "CR02_THT", "BT02_THT", "BT03_THT", "BT09_THT"] {
            let Some(file) = crate::mission::named(name, crate::mission::Difficulty::Medium) else { continue };
            let Some(map) = crate::mission::map_of(&file) else { continue };
            let of = |word: String, seed: u64| {
                let setup = Setup { map: map.display().to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(), mission: Some(word), seed, npcs: Vec::new(), ..crate::net::lab::demo_setup() };
                let sights: Vec<(bool, f32)> = build_sim(&setup).unwrap().npcs.iter().filter_map(|n| n.start_sight).collect();
                let near = |least: f32| sights.iter().filter(|s| s.1 < least).count();
                (sights.len(), sights.iter().filter(|s| s.0).count(), near(3000.0), near(2000.0))
            };
            for seed in [7, 11] {
                let before = of(format!("hunt:~+120:{name}"), seed);
                let now = of(hunt_word_in_teams(120, name), seed);
                println!("{name} seed {seed}: men, in sight, under 30 m, under 20 m: before {before:?}, now {now:?}");
                assert!(now.0 >= before.0 && now.1 <= before.1, "{name} {seed}: {before:?} {now:?}");
                told += usize::from(now.1 < before.1);
            }
        }
        assert!(told > 0, "the jungle's men in sight are fewer");
    }
}
