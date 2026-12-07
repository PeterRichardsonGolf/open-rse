//! One run of the game: a replay, a hosted or joined server, or a plain solo level.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;
use std::net::ToSocketAddrs;
use rogue_reborn::{map, dmp, combat, demo, recording, sim, sound, mission, weapon};
use rogue_reborn::collision::{CollisionWorld, Params};
use rogue_reborn::levels::{find_zone_spawn, find_mission_spawns, pick_index, list_levels, find_level, extract_map_num};
use rogue_reborn::lighting::Lighting;
use rogue_reborn::net::client::{Client, Status};
use rogue_reborn::net::host::{HostedServer, STARTUP, new_key};
use rogue_reborn::net::link::{Conditions, Impaired, UdpLink};
use rogue_reborn::net::proto::Setup;
use rogue_reborn::net::record::ClientRecorder;
use rogue_reborn::recording::{Playback, Recorder, Recording};
use rogue_reborn::net::tactics::Navigation;
use rogue_reborn::sim::characters::{Characters, Npc, place_npcs, place_terrorists, v5_npc_limit};
use rogue_reborn::plan::TEAM_SIZE;
use rogue_reborn::sim::squad::{MAX_TEAM, Squad};
use crate::args::Args;
use crate::camera::Camera;
use crate::render::assets::Assets;

/// How many terrorists a hunt places when it is not asked, and the most it will
const HUNT_TERRORISTS: usize = 20;
const MAX_HUNT: usize = 30;

/// Where a hunt's terrorists can start: the spawn points and the middle of every room of the
/// level, each on the floor, as many as `count` of them in an order `seed` sets and apart from
/// each other and from `avoid`. A level with too few gets its places again, shifted a little.
fn hunt_places(level: &map::Map, world: &CollisionWorld, spawns: &[[f32; 3]], count: usize, avoid: [f32; 3], starts: &[[f32; 3]], seed: u64) -> Vec<([f32; 3], f32)> {
    let visibility = rogue_reborn::visibility::Visibility::new(level);
    let rooms = (0..level.rooms.rooms.len()).filter_map(|k| visibility.number_of(k).and_then(|n| visibility.center(n)));
    let mut spots: Vec<[f32; 3]> = Vec::new();
    for p in spawns.iter().copied().chain(rooms) {
        // On a floor, near where it was, and not on top of another
        if let Some(y) = world.ground_at(p[0], p[2], p[1] + 100.0) {
            let q = [p[0], y + 5.0, p[2]];
            // Not by any team's insertion point, nor in its sight (eye to eye, 1.5 m up)
            let sees = |a: [f32; 3], b: [f32; 3]| {
                let (a, b) = ([a[0], a[1] + 150.0, a[2]], [b[0], b[1] + 150.0, b[2]]);
                let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0);
                world.raycast(a, [d[0] / len, d[1] / len, d[2] / len], len).is_none()
            };
            if !sim::rules::hunt_spot_safe(q, starts, 2000.0, 4000.0, sees) {
                continue;
            }
            if spots.iter().all(|s| (s[0] - q[0]).hypot(s[2] - q[2]) > 120.0) {
                spots.push(q);
            }
        }
    }
    sim::rules::hunt_places(&spots, count, avoid, 1500.0, 500.0, seed)
}

// The parts of a session that last until the game ends
pub struct Session {
    pub net_recorder: Option<ClientRecorder>,
    pub joined: Option<Setup>,
    pub net: Option<(Client, Impaired<UdpLink>)>,
    pub net_clock: Instant,
    // Held so the server it started stops with the game
    #[allow(dead_code)]
    pub hosted: Option<HostedServer>,
    pub playback: Option<Playback>,
    pub recorder: Option<Recorder>,
    pub seed: u64,
    pub map_path: PathBuf,
    pub map_num: String,
    pub level: Rc<map::Map>,
    pub lighting: Option<Lighting>,
    pub baked: Option<rogue_reborn::lighting::Baked>,
    // Hosting, the server we joined must name us its host, or it is someone else's
    pub host_checked: bool,
    // The round the marks and bodies are from
    pub round_seen: u16,
    // A test scene's log, kept for the recording a mark writes, or one played back (see testrun_replay.rs)
    pub scene_log: Option<rogue_reborn::testrun_replay::SceneLog>,
    pub scene_replay: Option<rogue_reborn::testrun_replay::SceneReplay>,
}

// What the game needs to run, once its level and models are loaded
pub struct Game {
    pub camera: Camera,
    pub assets: Assets,
    pub sim: sim::Sim,
    pub me: usize,
    pub npc_actor: Vec<Option<usize>>,
    pub eye_height: f32,
    pub crouch_eye_height: f32,
    // The player's teammates, when playing alone with any
    pub squad: Option<Squad>,
}

impl Session {
    // Everything before the window: the replay, the server, the seed and the level. None when
    // --list-levels or --info has said what was asked for.
    pub fn start(args: &mut Args) -> Option<(Session, CollisionWorld)> {
        // Load the map
        // let map_path = Path::new("data/map/m00/demolitions_area.MAP");
        // let map_path = Path::new("data/map/rm11/rm11.map");
        // let map_path = Path::new("data/map/rm02/rm02.map");
        if args.list_levels {
            for (dir, name, _) in list_levels() {
                println!("{name:24} data/map/{dir}");
            }
            return None;
        }
        // Playing a recording back: the game starts as it did when it was recorded
        let recorded = args.play.as_ref().map(|path| {
            Recording::read(path).unwrap_or_else(|e| {
                eprintln!("{e:#}");
                std::process::exit(2);
            })
        });
        let playback = recorded.map(|rec| {
            let h = &rec.header;
            let build = option_env!("GIT_HASH").unwrap_or("unknown");
            if h.build != build {
                eprintln!("warning: recorded by build {}, this is {build}, so it may not play back the same", h.build);
            }
            args.demo = h.map == "demo";
            args.map = (!args.demo).then(|| PathBuf::from(&h.map));
            args.level = None;
            args.npcs = (h.npcs != u32::MAX).then_some(h.npcs as usize);
            args.seed = Some(h.seed);
            args.speed_scale = Some(h.speed_scale);
            args.no_cull = !h.culling;
            args.doors_open = h.doors_open;
            args.god = h.god;
            args.model = Some(PathBuf::from(&h.model));
            args.no_models = h.no_models;
            args.model_yaw = h.model_yaw;
            args.actor = h.actor.clone();
            args.pos = Some(h.camera);
            args.yaw = Some(h.yaw);
            args.pitch = Some(h.pitch);
            // The recording says what the player did, so no script and no real mouse
            args.walk = None;
            Playback::new(rec)
        });
        // Hosting: a server of our own for a Team Survival game, which we join as its host. A key
        // in RR_HOST_KEY makes us the host of a server started with it.
        let mut hosted: Option<HostedServer> = None;
        let mut key = std::env::var("RR_HOST_KEY").ok().and_then(|k| k.trim().parse::<u64>().ok()).unwrap_or(0);
        if args.host {
            key = new_key();
            let port = args.port.unwrap_or(27960);
            let mut server_args: Vec<String> = ["--teams", "--rounds", "--port", &port.to_string()].map(String::from).to_vec();
            match (&args.map, &args.level) {
                _ if args.demo => server_args.push("--demo".to_string()),
                (Some(map), _) => server_args.extend(["--map".to_string(), map.display().to_string()]),
                (None, level) => server_args.extend(["--level".to_string(), level.clone().unwrap_or_else(|| "citystreet_large".to_string())]),
            }
            let max_players = Some(args.max_players.clone().unwrap_or_else(|| "8".to_string()));
            for (flag, value) in [("--seed", args.seed.map(|s| s.to_string())), ("--round-time", args.round_time.clone()), ("--base-pair", args.base_pair.clone()), ("--max-players", max_players)] {
                if let Some(v) = value {
                    server_args.extend([flag.to_string(), v]);
                }
            }
            if args.no_friendly_fire {
                server_args.push("--no-friendly-fire".to_string());
            }
            if let Some(dir) = rogue_reborn::gamedata::root() {
                server_args.extend(["--game-dir".to_string(), dir.display().to_string()]);
            }
            // rrsrv is beside rr
            let exe = std::env::current_exe().map(|e| e.with_file_name(format!("rrsrv{}", std::env::consts::EXE_SUFFIX)));
            match exe.map_err(anyhow::Error::from).and_then(|exe| HostedServer::start(&exe, &server_args, key, STARTUP)) {
                Ok(server) => hosted = Some(server),
                Err(e) => {
                    eprintln!("could not host: {e:#}");
                    std::process::exit(1);
                }
            }
            args.connect = Some(format!("127.0.0.1:{port}"));
        }
        // Joining a server: the game is set up as it says, so ask it before anything is loaded
        let net_clock = Instant::now();
        let mut net: Option<(Client, Impaired<UdpLink>)> = None;
        let mut joined: Option<rogue_reborn::net::proto::Setup> = None;
        // On a server, --record keeps what the player saw (see net::record)
        let mut net_recorder: Option<ClientRecorder> = None;
        if let Some(address) = args.connect.clone() {
            let server = address.to_socket_addrs().ok().and_then(|mut a| a.next()).unwrap_or_else(|| {
                eprintln!("cannot find the server {address}");
                std::process::exit(2);
            });
            let mut link = Impaired::new(
                UdpLink::bind("0.0.0.0:0").expect("cannot open a socket"),
                Conditions { latency: args.sim_latency, jitter: args.sim_jitter, loss: args.sim_loss, duplicate: 0.0, ..Conditions::NONE },
                std::process::id() as u64,
            );
            let to_server = link.inner_mut().addr_of(server);
            let token = (std::process::id() ^ 0x5bd1e995).wrapping_mul(2654435761);
            let mut client = Client::new(to_server, token, option_env!("GIT_HASH").unwrap_or("unknown"));
            client.ask_side(args.side);
            client.set_key(key);
            client.set_name(args.name.as_deref().unwrap_or(""));
            if args.record.is_some() {
                client.start_tape();
                net_recorder = Some(ClientRecorder::new(option_env!("GIT_HASH").unwrap_or("unknown"), token));
            }
            let setup = loop {
                let now = net_clock.elapsed().as_secs_f64();
                link.set_time(now);
                let setup = client.connect(now, &mut link).cloned();
                if let Some(rec) = net_recorder.as_mut() {
                    rec.connected(now, &mut client);
                }
                if let Some(setup) = setup {
                    break setup;
                }
                match &client.status {
                    Status::Refused(why) => {
                        eprintln!("the server refused us: {why}");
                        drop(hosted.take());
                        std::process::exit(1);
                    }
                    _ if now > 10.0 => {
                        eprintln!("no answer from {address}");
                        drop(hosted.take());
                        std::process::exit(1);
                    }
                    _ => {}
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            println!("joined {address} as player {}: {}, {} characters", client.slot(), setup.map, setup.npcs.len());
            args.demo = setup.map == "demo";
            args.map = (!args.demo).then(|| PathBuf::from(&setup.map));
            args.level = None;
            args.seed = Some(setup.seed);
            args.speed_scale = Some(setup.speed_scale);
            args.no_cull = !setup.culling;
            args.doors_open = setup.doors_open;
            args.model = Some(PathBuf::from(&setup.model));
            args.anim = Some(setup.idle.clone());
            args.first_person = true;
            net = Some((client, link));
            joined = Some(setup);
        }
        // Without --seed each run picks its own, which a recording keeps
        let seed = *args.seed.get_or_insert_with(|| {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
        });
        let map_buf = match (&args.map, &args.level) {
            _ if args.demo => PathBuf::from("data/map/m00/demo.map"),
            // A mission names its own level
            _ if args.mission.is_some() => {
                let name = args.mission.as_deref().unwrap_or_default();
                match mission::named(name, args.difficulty).and_then(|m| mission::map_of(&m)) {
                    Some(map) => map,
                    None => {
                        eprintln!("no mission named {name:?} with a level of its own in data/mission");
                        std::process::exit(2);
                    }
                }
            }
            (Some(path), level) => {
                if level.is_some() {
                    eprintln!("--map and --level both given: using --map");
                }
                path.clone()
            }
            (None, Some(name)) => find_level(name).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2);
            }),
            (None, None) => PathBuf::from("data/map/m00/citystreet_large.map"),
        };
        let map_path = map_buf.as_path();
        let map_num = extract_map_num(map_path).unwrap_or_else(|| String::from("m00"));
        let level = Rc::new(if args.demo { demo::map() } else { map::read(map_path).expect("Failed to load map") });
        // The level's lights (its .dmp file) and the light baked into every corner of it. The
        // built-in room has none, and --flat-light leaves them out.
        let gamma = args.gamma_to_use();
        let lighting = (!args.flat_light && !args.demo).then(|| {
            let file = map_path.with_extension("dmp");
            rogue_reborn::lighting::Lighting::new(if rogue_reborn::gamedata::resolve(&file).is_some() {
                dmp::read(&file).unwrap_or_else(|e| {
                    eprintln!("{e:#}");
                    dmp::Dmp::none()
                })
            } else {
                dmp::Dmp::none()
            }, rogue_reborn::lighting::gamma_table(gamma))
        });
        // The textures stay as they are: measured against the original's own pictures, the light
        // through the table (see Lighting) alone gives its brightness, and a table over the textures
        // as well darkens them 15% too far. `set_world_gamma` would apply it.
        let baked = lighting.as_ref().map(|l| {
            let start = Instant::now();
            let baked = l.bake(&level);
            println!("lit the level in {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
            baked
        });

        // Collision world built from the render triangles (MAP space)
        let world = CollisionWorld::from_map(&level, Params::default());
        if args.info {
            println!("rooms={} objects={} portals={} planning_levels={} collision_triangles={}",
                level.rooms.rooms.len(), level.geometries.objects.len(),
                level.portals.portals.len(), level.planning_levels.levels.len(),
                world.triangle_count());
            return None;
        }

        Some((Session {
            net_recorder, joined, net, net_clock, host_checked: hosted.is_none(), round_seen: 0, scene_log: None, scene_replay: None, hosted, playback, recorder: None, seed, map_path: map_buf, map_num, level, lighting, baked,
        }, world))
    }

    // The player, the characters and the models, once the window is up
    pub fn start_game(&mut self, args: &Args, world: CollisionWorld) -> Game {
        let map_path = self.map_path.as_path();
        // Camera setup: start at mission-provided location
        let mut camera = Camera::new();

        // negate z_lh because original coordinates were RH for Direct3D
        // TODO: pull a player spawn from the map itself
        camera.position = [33924.6_f32, 33307.0_f32, -30028.3_f32];   // CSL
        // Spawn priority: --pos, --spawn-zone, a random mission spawn point, then
        // the fallback position above
        let mission_spawns = if args.demo { demo::spawns(args.npcs.unwrap_or(demo::MAX_NPCS)) } else { find_mission_spawns(map_path) };
        let mut own_spawn = None;
        // Playing a mission alone, the player and their team start where its plan inserts them,
        // unless a point was asked for
        let alone = self.joined.is_none() && self.playback.is_none() && !args.demo;
        let own_place = |s: &rogue_reborn::plan::Start| s.spots()[s.place];
        // The plan's start is read whenever the player is alone: its kits apply wherever they start
        let plan_start = alone.then(|| match &args.mission {
            Some(name) => mission::named(name, args.difficulty).and_then(|m| mission::insertion_of(&m)),
            None => mission::insertion(map_path, args.difficulty),
        }).flatten();
        let insertion = plan_start.clone()
            .filter(|_| args.pos.is_none() && args.spawn_zone.is_none() && args.spawn.is_none())
            .filter(|s| {
                let p = own_place(s);
                let floor = world.ground_at(p[0], p[2], p[1] + 100.0);
                if floor.is_none() {
                    eprintln!("no floor at team {}'s insertion point {p:?}: starting at a multiplayer spawn point", s.team);
                }
                floor.is_some()
            });
        let spawn = if args.pos.is_some() {
            None
        } else if let Some(zone) = args.spawn_zone.as_deref() {
            find_zone_spawn(map_path, zone, &world).inspect(|s| println!("spawning in zone {zone} at {s:?}"))
        } else if let Some(start) = &insertion {
            let p = own_place(start);
            let floor = world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
            println!("starting at team {}'s insertion point {p:?}, facing {:.0}", start.team, start.yaw);
            Some([p[0], floor, p[2]])
        } else if mission_spawns.is_empty() {
            None
        } else {
            let i = args.spawn.map_or_else(|| pick_index(mission_spawns.len(), args.seed), |n| n.clamp(1, mission_spawns.len()) - 1);
            let p = mission_spawns[i];
            // Mission y is a little above the floor; stand on the floor
            let floor = world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
            println!("spawning at mission spawn point {} of {}: {p:?}", i + 1, mission_spawns.len());
            own_spawn = Some(i);
            Some([p[0], floor, p[2]])
        };
        if let Some(spawn) = spawn {
            camera.position = [spawn[0], spawn[1] + world.params().eye_height, -spawn[2]];
        }
        if let Some(p) = &self.playback {
            own_spawn = p.header().own_spawn.map(|i| i as usize);
        }
        // Version 5 recordings counted the player's point in the cap
        let npc_limit = match (args.npcs, self.playback.as_ref().is_some_and(|p| p.header().cap_counts_player)) {
            (Some(n), true) => v5_npc_limit(n, mission_spawns.len(), own_spawn),
            (n, _) => n.unwrap_or(usize::MAX),
        };
        // Character models standing at every other mission spawn point
        let model_path = args.model.clone()
            .unwrap_or_else(|| PathBuf::from("data/character/team_hrt/blue_M_a.CRP"));
        // Motions other characters play: idle (or --anim), injury reactions and deaths
        let idle_name = args.anim.clone().unwrap_or_else(|| "up_none_cyc".to_string());
        let mut characters = Characters::load(&model_path, &idle_name);
        let mut assets = Assets::load(&args, &characters, &model_path, &self.joined);
        // The mission whose terrorists stand in the level: the one a recording or the server names,
        // or else the level's own at the difficulty asked for
        let mission_file: Option<PathBuf> = match (&self.playback, &self.joined) {
            (Some(p), _) => p.header().mission.as_ref().map(PathBuf::from),
            (_, Some(s)) => s.mission.as_ref().map(PathBuf::from),
            _ => match &args.mission {
                Some(name) => mission::named(name, args.difficulty),
                None => mission::find(map_path, args.difficulty),
            }.filter(|_| !args.demo),
        };
        // What each character is to the mission's rules, as placed
        let mut roles: Vec<sim::rules::Role> = Vec::new();
        let (npcs, npc_actor) = match (&self.joined, &mut characters, args.no_models, &mission_file) {
            (_, Some(c), false, Some(path)) => match mission::read(path) {
                Ok(mut teams) => {
                    let setting = mission::setting(path);
                    // A hunt's terrorists are a random lot, placed at spots of the level
                    if mission::kind_of(path).random_terrorists() {
                        let count = args.terrorists.unwrap_or(HUNT_TERRORISTS).clamp(1, MAX_HUNT);
                        let avoid = plan_start.as_ref().map_or([camera.position[0], camera.position[1], -camera.position[2]], |s| own_place(s));
                        let starts: Vec<[f32; 3]> = plan_start.as_ref().map_or_else(|| vec![avoid], |s| s.teams.iter().map(|t| t.at).chain([avoid]).collect());
                        let places = hunt_places(&self.level, &world, &mission_spawns, count, avoid, &starts, self.seed);
                        teams = mission::hunt(&teams, count, &places, &setting);
                        println!("hunting {} terrorists of {count} asked for", teams.len());
                    }
                    roles = sim::rules::roles_of(&teams);
                    let npcs = place_terrorists(&teams, self.seed, &setting, &world, c);
                    println!("{} terrorists from {}", npcs.len(), path.display());
                    let n = npcs.len();
                    (npcs, vec![None; n])
                }
                Err(e) => {
                    eprintln!("{e:#}");
                    (Vec::new(), Vec::new())
                }
            },
            (Some(s), _, _, _) => (
                s.npcs.iter().map(|n| Npc {
                    health: combat::Health::new(), pos: n.pos, floor: n.floor, yaw: n.yaw, scale: n.scale, stagger: n.stagger, ..Npc::default()
                }).collect(),
                s.npcs.iter().map(|n| n.actor.map(|a| a as usize)).collect(),
            ),
            // Characters at the spawn points
            // `--npcs` caps them in any level, not counting the player's own spawn point. A level
            // with no mission has them only when asked for (`--npcs`, `--demo`) or replayed: they
            // wear the player's own uniform, and are not its opponents.
            (None, Some(c), false, None) if args.npcs.is_some() || args.demo || self.playback.is_some() => place_npcs(&mission_spawns, own_spawn.as_slice(), npc_limit, &world, &c.model, &assets.actors, &|i, p| {
                args.model_yaw.unwrap_or_else(|| match mission_spawns.first() {
                    // In the demo room everyone faces the player
                    Some(player) if args.demo => (player[0] - p[0]).atan2(player[2] - p[2]).to_degrees(),
                    _ => i as f32 * 137.5,
                })
            }),
            _ => (Vec::new(), Vec::new()),
        };
        let (npcs, npc_actor) = if args.no_terrorists { (Vec::new(), Vec::new()) } else { (npcs, npc_actor) };
        assets.load_held(&characters);
        if let Some(p) = args.pos { camera.position = p; }
        if let Some(s) = &insertion { camera.yaw = s.yaw; }
        if let Some(y) = args.yaw { camera.yaw = y; }
        if let Some(p) = args.pitch { camera.pitch = p.clamp(-89.0, 89.0); }

        // The game: the player stands on the floor below the camera
        let eye_height = world.params().eye_height;
        let crouch_eye_height = world.params().crouch_eye_height;
        let (mag_size, reserve) = match (&self.playback, &self.joined) {
            (Some(p), _) => (p.header().magazine, p.header().reserve),
            (_, Some(s)) => (s.magazine, s.reserve),
            _ => assets.weapon_def.as_ref().map_or((30, sim::PLAYER_RESERVE), |w| (w.magazine, sim::PLAYER_RESERVE)),
        };
        // A scripted run can hold L to start with a short magazine and reload it, and E with it empty
        let scripted = |key| args.walk.is_some() && args.hold.as_deref().is_some_and(|h| h.to_ascii_uppercase().contains(key));
        let ammo = match &self.playback {
            Some(p) => p.header().ammo,
            None if self.joined.is_some() => self.joined.as_ref().map_or(mag_size, |s| s.ammo),
            None if scripted('L') => if scripted('E') { 0 } else { 10 },
            None => mag_size,
        };
        let grenades = self.playback.as_ref().map(|p| p.header().grenades).or(self.joined.as_ref().map(|s| s.grenades)).or(args.grenades).unwrap_or(3);
        self.recorder = args.record.as_ref().filter(|_| self.net.is_none()).map(|_| Recorder::new(recording::Header {
            build: option_env!("GIT_HASH").unwrap_or("unknown").to_string(),
            map: if args.demo { "demo".to_string() } else { map_path.display().to_string() },
            npcs: args.npcs.map_or(u32::MAX, |n| n.min(u32::MAX as usize - 1) as u32),
            // Recording a version 5 replay again keeps its placement rule
            cap_counts_player: self.playback.as_ref().is_some_and(|p| p.header().cap_counts_player),
            own_spawn: own_spawn.map(|i| i as u32),
            camera: camera.position,
            yaw: camera.yaw,
            pitch: camera.pitch,
            seed: args.seed.unwrap_or(0x5eed),
            magazine: mag_size,
            ammo,
            reserve,
            grenades,
            speed_scale: args.speed_scale.unwrap_or(1.0),
            culling: !args.no_cull,
            doors_open: args.doors_open,
            model: model_path.display().to_string(),
            no_models: args.no_models,
            model_yaw: args.model_yaw,
            actor: args.actor.clone(),
            mission: mission_file.as_ref().map(|p| p.display().to_string()),
            god: args.god,
        }));
        let mut sim = sim::Sim::new(
            self.level.clone(),
            world,
            sim::Config {
                magazine: mag_size,
                ammo,
                reserve,
                grenades,
                speed_scale: args.speed_scale.unwrap_or(1.0),
                seed: args.seed.unwrap_or(0x5eed),
                culling: !args.no_cull,
            },
            characters,
            npcs,
        );
        // The player on the floor below the camera: slot 0, who this viewer plays
        let feet = [camera.position[0], camera.position[1] - eye_height, -camera.position[2]];
        // On a server the slot is the server's choice, and the first snapshot says where in it the player stands
        let me = match &self.net {
            Some((client, _)) => {
                sim.activate_slot(client.slot(), feet);
                client.slot()
            }
            None => sim.add_player(feet).expect("a game has room for a player"),
        };
        if let Some(open) = args.doors_open {
            sim.set_doors_open(open);
        }
        sim.god = args.god;
        // Playing alone, the mission's victory conditions, hostages and extraction decide how it ends
        if self.net.is_none() && self.playback.is_none() && !args.demo && !args.no_terrorists && !roles.is_empty() && roles.len() == sim.npcs.len() {
            if let Some(path) = &mission_file {
                let layout = mission::layout(path);
                // A kind that cannot be played without its conditions does not start without them
                let conditions = mission::conditions(path).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1);
                });
                let kind = mission::kind_of(path);
                println!("mission rules: {kind:?}, {} conditions, extraction zone {:?}, {} objective objects", conditions.conds.len(), layout.extraction.map(|z| z.center()), layout.objects.len());
                sim.start_rules(sim::rules::MissionRules::new(kind, conditions, roles, layout.extraction));
                for h in sim.rules.as_ref().map(|r| r.hostages.clone()).unwrap_or_default() {
                    let n = &sim.npcs[h.npc];
                    println!("hostage {} at ({:.0}, {:.0}, {:.0})", n.name, n.pos[0], n.floor, n.pos[2]);
                }
            }
        }
        // Spike (mission rules): playing alone in a mission with terrorists, death ends the mission
        if self.net.is_none() && sim.npcs.iter().any(|n| n.mind.is_some()) {
            sim.respawn = false;
        }
        if let Some(s) = &self.joined {
            // Set up as `build_sim` sets up the server's game, so that a recording plays back
            sim.pvp = s.pvp;
        }
        if let Some(rec) = self.net_recorder.as_mut() {
            rec.began(feet, args.god, &sim);
        }

        // The team looks the way the player does from the first moment
        if insertion.is_some() {
            sim.players[me].look.0 = sim::quantize(camera.yaw);
        }
        // Playing a plan alone, each carries what the plan gives them (a recording or a server
        // knows only the one gun)
        let planned_kits = plan_start.as_ref().filter(|_| args.record.is_none() && self.net.is_none());
        if let Some(kit) = planned_kits.and_then(|s| s.kits.get(s.place)) {
            let guns = weapon::read_kit(Path::new("data/kit"), kit);
            if !guns.is_empty() {
                assets.load_carried(guns.iter().map(|(w, _)| &**w));
                sim.arm(me, &guns);
                if scripted('L') {
                    sim.players[me].ammo = ammo;
                }
            }
        }
        // ...and the grenades among their equipment
        if let Some(gear) = planned_kits.and_then(|s| s.gear.get(s.place)) {
            let grenades = rogue_reborn::equipment::read_grenades(Path::new("data/kit"), gear);
            assets.load_gear(grenades.iter().map(|(d, _)| &**d));
            sim.equip(me, &grenades);
            sim.give_items(me, &rogue_reborn::equipment::read_items(Path::new("data/kit"), gear));
        }
        // The mission's objective objects, for the kits to work on
        if let Some(path) = mission_file.as_deref().filter(|_| self.joined.is_none() && self.playback.is_none()) {
            sim.gadgets.objects = rogue_reborn::gadget::read_objects(path);
        }
        let mut squad = self.enlist_team(args, &mut sim, me, &mission_spawns, insertion.as_ref());
        // Started away from the plan's insertion, the team still goes by the plan's names, as it
        // carries the plan's kits
        if let (None, Some(start), Some(squad)) = (insertion.as_ref(), planned_kits, squad.as_mut()) {
            squad.name(me, &start.me);
            let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
            for (slot, name) in slots.iter().zip(start.crew(slots.len() + 1)) {
                squad.name(*slot, &name);
            }
        }
        for (slot, kit) in squad.iter().flat_map(|q| q.members()).map(|m| m.slot).zip(planned_kits.iter().flat_map(|s| s.kits.iter().enumerate().filter(|(k, _)| *k != s.place).map(|(_, k)| k).chain(&s.other_kits))) {
            let guns = weapon::read_kit(Path::new("data/kit"), kit);
            if !guns.is_empty() {
                assets.load_carried(guns.iter().map(|(w, _)| &**w));
                sim.arm(slot, &guns);
            }
        }
        for (slot, gear) in squad.iter().flat_map(|q| q.members()).map(|m| m.slot).zip(planned_kits.iter().flat_map(|s| s.gear.iter().enumerate().filter(|(k, _)| *k != s.place).map(|(_, g)| g).chain(&s.other_gear))) {
            let grenades = rogue_reborn::equipment::read_grenades(Path::new("data/kit"), gear);
            assets.load_gear(grenades.iter().map(|(d, _)| &**d));
            sim.equip(slot, &grenades);
            sim.give_items(slot, &rogue_reborn::equipment::read_items(Path::new("data/kit"), gear));
        }

        // The other teams' operatives carry their own kits and grenades
        if let (Some(sq), Some(start)) = (squad.as_ref(), planned_kits) {
            for team in sq.teams().skip(1) {
                let Some(plan) = start.teams.iter().find(|p| p.number == team.team.number) else { continue };
                for (m, op) in team.members().iter().zip(&plan.members) {
                    let guns = weapon::read_kit(Path::new("data/kit"), &op.kit);
                    if !guns.is_empty() {
                        assets.load_carried(guns.iter().map(|(w, _)| &**w));
                        sim.arm(m.slot, &guns);
                    }
                    let grenades = rogue_reborn::equipment::read_grenades(Path::new("data/kit"), &op.gear);
                    assets.load_gear(grenades.iter().map(|(d, _)| &**d));
                    sim.equip(m.slot, &grenades);
                    sim.give_items(m.slot, &rogue_reborn::equipment::read_items(Path::new("data/kit"), &op.gear));
                }
            }
        }
        // Each operative wears the plan's uniform for them, its most detailed model, with their
        // own face, as the kits are dealt: the player, the team, then the other teams
        if let (Some(start), Some(chars)) = (plan_start.as_ref().filter(|_| self.net.is_none()), sim.characters.as_mut()) {
            let mut looks: Vec<(usize, &rogue_reborn::plan::Look)> = start.looks.get(start.place).map(|l| (me, l)).into_iter().collect();
            looks.extend(squad.iter().flat_map(|q| q.members()).map(|m| m.slot)
                .zip(start.looks.iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, l)| l).chain(&start.other_looks)));
            for team in squad.iter().flat_map(|sq| sq.teams().skip(1)) {
                let Some(plan) = start.teams.iter().find(|p| p.number == team.team.number) else { continue };
                looks.extend(team.members().iter().map(|m| m.slot).zip(plan.members.iter().map(|op| &op.look)));
            }
            let mut faces = Vec::new();
            for (slot, look) in looks {
                if let Some(actor) = chars.dress_player(slot, look) {
                    faces.push((slot, actor));
                }
            }
            println!("{} operatives in their plan's uniforms", chars.worn.len());
            assets.load_held(&sim.characters);
            assets.dress_players(&sim.characters, &faces);
        }
        Game { camera, assets, sim, me, npc_actor, eye_height, crouch_eye_height, squad }
    }

    // The teammates who play with the player alone in a mission, so that the team is four: those the
    // mission's plan gives the player's team, who start beside them where it inserts them, then
    // members of its other teams, or three on a level with terrorists and no plan, or as many as
    // --team says anywhere. Not on a server, and not while
    // recording or replaying, since a recording holds only the player's own inputs.
    fn enlist_team(&self, args: &Args, sim: &mut sim::Sim, me: usize, spawns: &[[f32; 3]], start: Option<&rogue_reborn::plan::Start>) -> Option<Squad> {
        let mission = sim.npcs.iter().any(|n| n.mind.is_some()) && !args.demo;
        // Lone Wolf is one operative against the level
        if args.team.is_none() && sim.rules.as_ref().is_some_and(|r| r.kind.alone()) {
            return None;
        }
        // A plan with other teams plays them as teams of their own, and the player's has its own
        // members only; `--team` asks for today's single team, filled to its size from the others
        let teams = start.filter(|s| args.team.is_none() && s.teams.iter().any(|t| t.number != s.team));
        let planned = start.map(|s| if teams.is_some() { s.mates.len() } else { s.crew(TEAM_SIZE).len() });
        let wanted = args.team.unwrap_or(planned.unwrap_or(if mission { 3 } else { 0 })).min(MAX_TEAM);
        if wanted == 0 {
            return None;
        }
        if self.net.is_some() || self.playback.is_some() || args.record.is_some() {
            if args.team.is_some() {
                eprintln!("--team is for playing alone, and not while recording or replaying: no teammates");
            }
            return None;
        }
        let map = if args.demo { "demo".to_string() } else { self.map_path.display().to_string() };
        let feet = sim.players[me].player.pos;
        // The grid reaches every team's insertion point
        let mut starts = vec![feet];
        for t in teams.iter().flat_map(|s| &s.teams) {
            starts.push(sim.world.ground_at(t.at[0], t.at[2], t.at[1] + 100.0).map_or(t.at, |y| [t.at[0], y, t.at[2]]));
        }
        let mut squad = Squad::new(Some(Navigation::for_squad_from(sim, &map, &starts)));
        let slots = match start {
            // The other members' places in the plan, in order of their slots
            Some(start) => {
                let spots: Vec<[f32; 3]> = start.spots().into_iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, p)| p).collect();
                squad.enlist_at(sim, me, &spots, wanted)
            }
            None => squad.enlist(sim, me, spawns, wanted),
        };
        // The plan's names for the caption of a takeover: the team's own characters first, then the others'
        if let Some(start) = start {
            squad.name(me, &start.me);
            for (&slot, name) in slots.iter().zip(start.crew(wanted + 1)) {
                squad.name(slot, &name);
            }
        }
        for &slot in &slots {
            let at = sim.players[slot].player.pos;
            println!("teammate {} at ({:.0}, {:.0}, {:.0})", slot + 1, at[0], at[1], at[2]);
        }
        if let Some(start) = teams {
            // The player's team runs its plan only when told to stop following
            if let Some(own) = start.teams.iter().find(|t| t.number == start.team) {
                squad.set_plan(own.number, &own.orders, true);
            }
            for plan in start.teams.iter().filter(|t| t.number != start.team) {
                let mut team = squad.sibling();
                let slots = team.raise_team(sim, &plan.spots(), plan.yaw);
                team.set_plan(plan.number, &plan.orders, false);
                for (&slot, op) in slots.iter().zip(&plan.members) {
                    squad.name(slot, &op.name);
                }
                for &slot in &slots {
                    let at = sim.players[slot].player.pos;
                    println!("team {}: operative {} at ({:.0}, {:.0}, {:.0}), {} steps in its plan", plan.number, slot + 1, at[0], at[1], at[2], plan.orders.len());
                }
                squad.add_team(team);
            }
        }
        Some(squad)
    }

    // What runs after the loop: leave the server, write the recordings, report a replay, and
    // start the viewer again if F3 asked for it. `release` holds the window and the sound
    // device then, which are let go first so the new viewer has them to itself.
    pub fn finish(&mut self, args: &Args, sim: &sim::Sim, release: Option<(glfw::PWindow, Option<sound::Sound>)>, resume: Option<&str>) {
        if let Some((client, link)) = self.net.as_mut() {
            client.leave(link);
        }
        if let (Some(rec), Some(path)) = (&self.net_recorder, &args.record) {
            let rec = rec.recording(sim);
            match rec.write(path) {
                Ok(()) => println!("recorded {:.1} s of the game as you saw it to {}", rec.seconds(), path.display()),
                Err(e) => eprintln!("{e:#}"),
            }
        }
        if let (Some(rec), Some(path)) = (self.recorder.take(), &args.record) {
            let rec = rec.finish(sim);
            match rec.write(path) {
                Ok(()) => println!("recorded {} ticks ({:.1} s) to {}", rec.inputs.len(), rec.seconds(), path.display()),
                Err(e) => eprintln!("{e:#}"),
            }
        }
        if let Some(pb) = &self.playback {
            let (done, all) = pb.progress();
            match pb.desync() {
                None => println!("played {done} of {all} ticks: the game matched the recording"),
                Some(d) => {
                    println!("played {done} of {all} ticks: {d}");
                    std::process::exit(1);
                }
            }
        }

        if release.is_some() {
            drop(release);
            let exe = std::env::current_exe().expect("cannot find the viewer to restart");
            let words = restart_words(std::env::args_os().skip(1), &args.once, resume);
            match std::process::Command::new(exe).args(words).spawn() {
                Ok(_) => {}
                Err(e) => eprintln!("could not reload: {e}"),
            }
        }
    }
}

// The whole command line a restart starts the game with: the words it was started with, less
// those that run once, with a test run's resume point in place of the old one
fn restart_words(words: impl Iterator<Item = std::ffi::OsString>, once: &[usize], resume: Option<&str>) -> Vec<std::ffi::OsString> {
    let words = restart_args(words, once);
    match resume {
        Some(at) => resume_args(words, at),
        None => words,
    }
}

// The command line for a restart, minus the words that should run only once (see Args::once)
fn restart_args(words: impl Iterator<Item = std::ffi::OsString>, once: &[usize]) -> Vec<std::ffi::OsString> {
    words.enumerate().filter(|(i, _)| !once.contains(i)).map(|(_, word)| word).collect()
}

// A restart of a test run says where the run goes on, in place of where it said before
fn resume_args(words: Vec<std::ffi::OsString>, at: &str) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        if word == "--testrun-at" {
            words.next();
        } else {
            out.push(word);
        }
    }
    out.extend(["--testrun-at".into(), at.into()]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_run_restart_says_where_it_goes_on() {
        let words = ["--testrun", "--testrun-at", "a/b@0", "--god"].map(std::ffi::OsString::from).to_vec();
        assert_eq!(resume_args(words, "a/c@1"), ["--testrun", "--god", "--testrun-at", "a/c@1"]);
        assert_eq!(resume_args(Vec::new(), "x@0"), ["--testrun-at", "x@0"]);
    }

    #[test]
    fn a_restarted_mission_still_goes_back_to_the_shell() {
        // The shell starts a game with its options, --from-shell and the mission's words; the
        // in-game restart starts the same words again, so the restarted game returns to the shell too
        let words = ["--config", "my.cfg", "--from-shell", "custom_mission:2:1:0:20", "--mission", "BT02_THT", "--difficulty", "easy", "--terrorists", "20", "--exec", "god 1"];
        let args = crate::args::parse(words.iter().map(|w| w.to_string()));
        assert_eq!(args.from_shell.as_deref(), Some("custom_mission:2:1:0:20"));
        // The argv the restart's call site (finish) builds
        let again = restart_words(words.map(std::ffi::OsString::from).into_iter(), &args.once, None);
        assert_eq!(again, ["--config", "my.cfg", "--from-shell", "custom_mission:2:1:0:20", "--mission", "BT02_THT", "--difficulty", "easy", "--terrorists", "20"]);
        let restarted = crate::args::parse(again.iter().map(|w| w.to_string_lossy().to_string()));
        assert_eq!(restarted.from_shell, args.from_shell);
    }

    #[test]
    fn a_restart_leaves_out_what_acts_once() {
        let words = ["--name", "--exec", "--exec", "restart", "--keys", "F3:0", "--config", "my.cfg"].map(std::ffi::OsString::from);
        assert_eq!(restart_args(words.into_iter(), &[2, 3, 4, 5]), ["--name", "--exec", "--config", "my.cfg"]);
    }
}
