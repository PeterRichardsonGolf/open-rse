//! Setting up the game a `Setup` describes. The server and every client build their copy of
//! the game this way, so that the copies start the same.

use std::path::Path;
use std::rc::Rc;

use anyhow::{Context, Result};

use crate::collision::{CollisionWorld, Params};
use crate::combat::Health;
use crate::map;
use crate::net::proto::Setup;
use crate::sim::characters::{Characters, Npc, place_terrorists};
use crate::sim::{Config, Sim};

/// A game with the characters in place and nobody playing yet
pub fn build_sim(setup: &Setup) -> Result<Sim> {
    build_sim_hunting(setup, None)
}

/// The same, a hunt's mission (`mission::Kind::random_terrorists`) with `hunt` of its random
/// terrorists started as a game played alone starts them (`mission::place_hunt`). With none, a
/// hunt has only its set teams, as a hosted game has it today.
pub fn build_sim_hunting(setup: &Setup, hunt: Option<usize>) -> Result<Sim> {
    build_sim_placing(setup, |mission, portals, world, c| {
        let mut teams = crate::mission::read(mission)?;
        if let Some(count) = hunt.filter(|_| crate::mission::kind_of(mission).random_terrorists()) {
            crate::mission::place_hunt(&mut teams, count, Path::new(&setup.map), portals, setup.seed)?;
        }
        // At the host's difficulty, the same for the server, every client and a replay
        // A hunt started here (a lab's run, played as a game alone is) runs its teams' drawn rules of engagement;
        // a server's game starts none
        let setting = crate::mission::Setting { difficulty: setup.difficulty, hunt_roe: hunt.is_some() && crate::recording::live_hunt_roe(&[]), ..crate::mission::setting(mission) };
        Ok(place_terrorists(&teams, setup.seed, &setting, world, c))
    })
}

/// `build_sim_hunting` with the mission's terrorists and hostages started by `place`: given the
/// mission's file, the level's portal count, its world and the characters to dress them from
pub fn build_sim_placing(setup: &Setup, place: impl FnOnce(&Path, usize, &CollisionWorld, &mut Characters) -> Result<Vec<Npc>>) -> Result<Sim> {
    let level = Rc::new(if setup.map == "demo" {
        crate::demo::map()
    } else {
        map::read(Path::new(&setup.map)).with_context(|| format!("could not load the level {}", setup.map))?
    });
    // What bullets, grenades and eyes go through comes from the texture properties
    if setup.map != "demo" {
        crate::cxp::TextureProperties::load()?;
    }
    let world = CollisionWorld::from_map(&level, Params::default());
    // No model named is none wanted
    let mut characters = (!setup.model.is_empty()).then(|| Characters::load(Path::new(&setup.model), &setup.idle)).flatten();
    // How far anyone sees in the mission, or the default with no mission
    let sight = setup.mission.as_ref().map_or_else(|| crate::mission::Setting::default().sight, |m| crate::mission::max_los(Path::new(m)));
    let npcs = match (&setup.mission, &mut characters) {
        (Some(mission), Some(c)) => place(Path::new(mission), level.portals.portals.len(), &world, c)?,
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
    apply_setup(&mut sim, setup);
    sim.sight = sight;
    sim.bases = setup.bases.clone();
    sim.base_pairs = setup.base_pairs.iter().map(|p| p.bases.clone()).collect();
    sim.mark_start();
    Ok(sim)
}

/// Applies the host's `Setup` rules and live build-shared rules to `sim`, including map and
/// mission door locks when `locked_doors` is on. Both the server (`build_sim`) and joined clients
/// call this so client and server run the same rules.
pub fn apply_setup(sim: &mut Sim, setup: &Setup) {
    sim.pvp = setup.pvp;
    sim.friendly_fire = setup.friendly_fire;
    sim.respawn = setup.respawn;
    sim.climb = setup.climb;
    sim.lean_move = setup.lean_move;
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
    sim.locked_doors = crate::recording::live_locked_doors();
    if sim.locked_doors {
        sim.apply_map_locks();
        if let Some(mission) = setup.mission.as_deref() {
            sim.apply_door_states(&crate::mission::layout(Path::new(mission)).door_states);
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
    sim.no_surrender = crate::recording::live_no_surrender();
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
    sim.set_sound_layers(crate::recording::live_sound_layers(&[]));
    sim.auto_doors = crate::recording::live_auto_doors();
    // Bodies fall onto the floor of the room under them, likewise on for every game
    sim.fall_floor_room = crate::recording::live_fall_floor_room();
    if let Some(open) = setup.doors_open {
        sim.set_doors_open(open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::link::MAX_PACKET;
    use crate::net::proto::ToClient;

    #[test]
    fn everyone_places_the_missions_terrorists_alike_from_a_setup_that_fits_a_datagram() {
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let (server, client) = (build_sim(&setup).unwrap(), build_sim(&setup).unwrap());
        // The most terrorists on any level at medium
        assert_eq!(server.npcs.len(), 29);
        assert!(server.npcs.iter().all(|n| n.body.is_some() && n.stance.is_some()));
        let at = |s: &Sim| s.npcs.iter().map(|n| (n.pos, n.yaw, n.body, n.stance)).collect::<Vec<_>>();
        assert_eq!(at(&server), at(&client));
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup }.encode();
        assert!(bytes.len() <= MAX_PACKET, "{} bytes", bytes.len());
    }

    #[test]
    fn a_game_recorded_at_hard_replays_at_hard() {
        use crate::mission::Difficulty;
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), Difficulty::Medium) else { return };
        let setup = Setup {
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: true, death_fall_speed: 1.0, modern_handling: false, corpse_clear: true, difficulty: Difficulty::Hard, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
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
            let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone() }.encode();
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
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: true, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: false, death_fall_speed: 2.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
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
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone() }.encode();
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
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone() }.encode();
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
        let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone() }.encode();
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
            let (bytes, _) = ToClient::Accept { token: 1, slot: 0, tick: 0, setup: setup.clone() }.encode();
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
        // The host's modern handling walks with the narrower spread
        assert!(spreads[0] < spreads[1], "{spreads:?}");
    }

    #[test]
    fn a_new_round_puts_back_the_glass_the_doors_and_the_characters() {
        let map = "data/map/rm19/rm19.map";
        let Some(mission) = crate::mission::find(Path::new(map), crate::mission::Difficulty::Medium) else { return };
        let setup = Setup {
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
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
        sim.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade::thrown([0.0; 3], [0.0, 1.0, 0.0], 0.5, [0.0; 3]), owner: 0, by, side: None, def: None, room: None });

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
            map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
            magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: true,
            friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: crate::mission::Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
        };
        let mut server = build_sim(&setup).unwrap();
        server.add_player([0.0; 3]);
        let by = server.occupant(0);
        for def in [None, Some(crate::equipment::GrenadeDef::flashbang()), Some(crate::equipment::GrenadeDef::smoke())] {
            server.thrown.push(crate::sim::Thrown { grenade: crate::grenade::Grenade::thrown([0.0; 3], [0.0, 1.0, 0.0], 0.5, [0.0; 3]), owner: 0, by, side: None, def: def.map(std::rc::Rc::new), room: None });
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
}
