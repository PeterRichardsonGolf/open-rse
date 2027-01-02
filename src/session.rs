//! One run of the game: a replay, a hosted or joined server, or a plain solo level.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;
use std::net::ToSocketAddrs;
use rogue_reborn::{map, dmp, combat, demo, recording, sim, sound, mission};
use rogue_reborn::collision::{CollisionWorld, Params};
use rogue_reborn::levels::{find_zone_spawn, find_mission_spawns, pick_index, list_levels, find_level, extract_map_num};
use rogue_reborn::lighting::Lighting;
use rogue_reborn::net::client::{Client, Status};
use rogue_reborn::net::host::{HostedServer, STARTUP, new_key};
use rogue_reborn::net::lan;
use rogue_reborn::net::setup::{hunt_hidden_first, hunt_in_teams, hunt_of, hunt_terrorists, mission_file as setup_mission_file};
use rogue_reborn::net::link::{Conditions, Impaired, UdpLink};
use rogue_reborn::net::proto::Setup;
use rogue_reborn::net::record::ClientRecorder;
use rogue_reborn::recording::{Playback, Recorder, Recording};
use rogue_reborn::net::tactics::Navigation;
use rogue_reborn::sim::characters::{Characters, Npc, place_npcs, v5_npc_limit};
use rogue_reborn::sim::squad::{MAX_TEAM, Squad, StartFile};
use crate::args::Args;
use crate::camera::Camera;
use crate::render::assets::Assets;

/// Our hunt settings for a game: --hunt-safe-distance and --hunt-uncapped (which a test card and a
/// replay set), else the setting as the last --exec line or the saved config has it, else off. A
/// safe distance that is not a whole number of metres is off.
fn hunt_options(args: &Args, saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> mission::HuntOptions {
    let safe_metres = args.hunt_safe_distance.unwrap_or_else(|| host_value("hunt_safe_distance", &saved, exec).and_then(|v| v.parse().ok()).unwrap_or(0));
    let uncapped = args.hunt_uncapped.unwrap_or_else(|| host_value("hunt_uncapped", &saved, exec).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")));
    mission::HuntOptions { safe_metres, uncapped }
}

/// The setting `hunt_teams` for a game: a test scene's own, else --hunt-teams (which a test card sets), else as the
/// last --exec line or the saved config has it, else off
fn hunt_teams_set(args: &Args, saved: impl Fn(&str) -> Option<String>) -> bool {
    args.scene_hunt_teams.or(args.hunt_teams).unwrap_or_else(|| host_value("hunt_teams", &saved, &args.exec).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")))
}

/// Sets `args` up as the recorded game began: the level, the seed, the difficulty, the hunt's
/// terrorist count and the rest the header keeps
/// The mission file a recording names for its terrorists. A later level's recording names none of this game's
/// missions: its field is the walk's alone (`set_up_as_recorded`) and is never opened here
fn recorded_mission_file(h: &recording::Header) -> Option<PathBuf> {
    h.mission.as_ref().filter(|_| h.later.is_none()).map(PathBuf::from)
}

fn set_up_as_recorded(args: &mut Args, h: &recording::Header) {
    args.demo = h.map == "demo";
    args.map =(!args.demo && h.later.is_none()).then(|| PathBuf::from(&h.map));
    // A later game's level: its install is the one named on the command line, its map the recorded one
    args.later_walk = h.later.is_some();
    let hunt = h.mission.as_deref().and_then(|m| m.strip_prefix(mission::LATER_HUNT)).filter(|_| h.later.is_some());
    args.later_hunt = hunt.is_some();
    // Whose insertion zone the hunt's draw went by
    args.later_mission = hunt.map(PathBuf::from).or(args.later_mission.take());
    args.later_map = h.later.as_ref().map(|l| l.map.clone());
    args.level = None;
    args.npcs = (h.npcs != u32::MAX).then_some(h.npcs as usize);
    args.seed = Some(h.seed);
    // The difficulty it was played at places and hardens the terrorists alike
    args.difficulty = h.difficulty;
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
    // A hunt places as many as it did, under the settings it was played with
    args.terrorists = h.terrorists.map(|n| n as usize);
    args.hunt_safe_distance = Some(h.hunt.safe_metres);
    args.hunt_uncapped = Some(h.hunt.uncapped);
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
    /// Sim rules the game plays without, by name (a test card's own choice; none in a game played)
    pub rules_off: Vec<String>,
    /// A test scene played again: whether its hunt's terrorists run their teams' drawn rules of engagement
    /// (`Args::scene_hunt_roe`)
    pub scene_hunt_roe: Option<bool>,
    /// (`Args::scene_side_by_side`)
    pub scene_side_by_side: bool,
    /// (`Args::scene_hunt_in_sight`)
    pub scene_hunt_in_sight: bool,
    /// Whether the game's hunt terrorists were made with their teams' drawn rules of engagement, kept in a scene's log
    pub spawned_hunt_roe: bool,
    /// Whether this hunt's terrorists were started in fire teams, for the rules a recording or a scene keeps
    pub spawned_hunt_teams: bool,
    /// Whether they took the hidden points first (`recording::Rules::hunt_hidden`)
    pub spawned_hunt_hidden: bool,
    /// The difficulty the terrorists were started at
    pub spawned_difficulty: mission::Difficulty,
    pub map_path: PathBuf,
    pub map_num: String,
    /// The mission's own file has gore off
    pub gore_off: bool,
    pub level: Rc<dyn rogue_reborn::level::Level>,
    /// A later game's level being walked: `level` is its `LaterLevel`
    pub later: Option<crate::later_walk::Walk>,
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
    // The player's teammates, when playing alone with any
    pub squad: Option<Squad>,
}

/// Whether the mission's objects are loaded: not in a joined game, and in a replay (`replayed`) when its recording's
/// rules let them be destroyed
fn has_mission_objects(joined: bool, replayed: Option<bool>) -> bool {
    !joined && replayed.unwrap_or(true)
}

/// The terrorists a run goes with: those `placed`, none under `--no-terrorists`. A later game's hunt with nobody in it
/// is refused, saying why
fn kept_terrorists<T, U>(placed: (Vec<T>, Vec<U>), none: bool, later_hunt: bool, safe_metres: u32) -> Result<(Vec<T>, Vec<U>), String> {
    let kept = if none { (Vec::new(), Vec::new()) } else { placed };
    match later_hunt.then(|| rogue_reborn::rse::level::nobody_to_hunt(kept.0.len(), safe_metres)).flatten() {
        Some(why) => Err(why),
        None => Ok(kept),
    }
}

/// Whether a game has the mission's rules (its hostages, conditions and extraction): playing alone in a mission with
/// characters. A recording being made, the same recording played back and a game played live all have them alike, for the
/// hostages' state is part of what the recording's checks are of.
fn starts_mission_rules(alone: bool, demo: bool, no_terrorists: bool, has_roles: bool) -> bool {
    alone && !demo && !no_terrorists && has_roles
}

impl Session {
    /// What the server says of the teams, in a game with men of the AI behind the players
    pub fn told_of_teams(&self) -> Option<&rogue_reborn::team_view::TeamView> {
        self.net.as_ref().and_then(|(client, _)| client.team.as_ref())
    }

    /// Lights the level again with `gamma`, as a fresh start with it would; whether anything changed. The
    /// simulation's own lights (`Sim::lights`, what the AI sees in the dark by) stay as the mission loaded them
    pub fn relight(&mut self, gamma: f32) -> bool {
        let Some(lighting) = self.lighting.as_mut() else { return false };
        if !lighting.set_gamma(gamma) {
            return false;
        }
        let start = Instant::now();
        self.baked = Some(lighting.bake(&self.level));
        println!("lit the level again in {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        true
    }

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
        let recorded_later = recorded.as_ref().and_then(|rec| rec.header.later.clone());
        let playback = recorded.map(|rec| {
            let h = &rec.header;
            let build = option_env!("GIT_HASH").unwrap_or("unknown");
            if h.build != build {
                eprintln!("warning: recorded by build {}, this is {build}, so it may not play back the same", h.build);
            }
            set_up_as_recorded(args, h);
            Playback::new(rec)
        });
        // Hosting: a server of our own for a Team Survival game, which we join as its host. A key
        // in RR_HOST_KEY makes us the host of a server started with it.
        let mut hosted: Option<HostedServer> = None;
        let mut key = std::env::var("RR_HOST_KEY").ok().and_then(|k| k.trim().parse::<u64>().ok()).unwrap_or(0);
        if args.host {
            key = new_key();
            let port = args.port.unwrap_or(27960);
            let mut server_args: Vec<String> = ["--port", &port.to_string()].map(String::from).to_vec();
            // Without --seed a hunt's terrorists stand elsewhere each time it is hosted
            let fresh = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
            server_args.extend(hosted_game(args, fresh));
            let max_players = Some(args.max_players.clone().unwrap_or_else(|| "8".to_string()));
            for (flag, value) in [("--round-time", args.round_time.clone()), ("--base-pair", args.base_pair.clone()), ("--max-players", max_players)] {
                if let Some(v) = value {
                    server_args.extend([flag.to_string(), v]);
                }
            }
            if args.no_friendly_fire {
                server_args.push("--no-friendly-fire".to_string());
            }
            server_args.extend(host_rules(args));
            if let Some(dir) = rogue_reborn::gamedata::root() {
                server_args.extend(["--game-dir".to_string(), dir.display().to_string()]);
            }
            // rrsrv is beside rr
            let exe = std::env::current_exe().map(|e| e.with_file_name(format!("rrsrv{}", std::env::consts::EXE_SUFFIX)));
            match exe.map_err(anyhow::Error::from).and_then(|exe| HostedServer::start(&exe, &server_args, key, STARTUP)) {
                Ok(server) => hosted = Some(server),
                Err(e) => {
                    eprintln!("could not host: {e:#}");
                    std::process::exit(lan::EXIT_NO_SERVER);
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
            if crate::split::window().is_some() {
                client.set_couch();
            }
            client.ask_side(args.side);
            client.set_key(key);
            client.set_name(args.name.as_deref().unwrap_or(""));
            if let Some(party) = args.party {
                client.come_with(rogue_reborn::net::proto::PartyPlace { party, place: args.place });
            }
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
                        leave_why(why);
                        drop(hosted.take());
                        std::process::exit(lan::refused_exit(why));
                    }
                    _ if now > 10.0 => {
                        eprintln!("no answer from {address}");
                        drop(hosted.take());
                        std::process::exit(lan::EXIT_NO_ANSWER);
                    }
                    _ => {}
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            // Each machine places the people from its own files, so the mods must be the host's
            if let Some(why) = lan::mods_differ(&client.mods, &rogue_reborn::gamedata::network_mods()) {
                eprintln!("cannot join: {why}");
                leave_why(&why);
                drop(hosted.take());
                std::process::exit(lan::EXIT_OTHER_MODS);
            }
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
        // A walk on a later game's level reads that level in place of a MAP of the game played
        let later = args.later_walk.then(|| {
            crate::later_walk::Walk::load(args, recorded_later.as_ref()).unwrap_or_else(|e| {
                eprintln!("{e:#}");
                rogue_reborn::crashlog::note(&format!("{e:#}"));
                std::process::exit(2);
            })
        });
        let map_buf = later.as_ref().map_or(map_buf, |w| w.map_path.clone());
        let map_path = map_buf.as_path();
        let map_num = extract_map_num(map_path).unwrap_or_else(|| String::from("m00"));
        let level: Rc<dyn rogue_reborn::level::Level> = match &later {
            Some(walk) => walk.level.clone(),
            None => Rc::new(if args.demo { demo::map() } else { map::read(map_path).unwrap_or_else(|e| no_map(map_path, &e)) }),
        };
        // The loading screen's logo turns between the load's steps
        crate::loading_gl::tick();
        // What bullets, grenades and eyes go through comes from the texture properties: a level
        // without them is wrong everywhere, so it does not start
        if !args.demo && let Err(e) = rogue_reborn::cxp::TextureProperties::load() {
            eprintln!("{e:#}");
            std::process::exit(2);
        }
        // The level's lights (its .dmp file) and the light baked into every corner of it. The
        // built-in room has none, and --flat-light leaves them out.
        let gamma = args.gamma_to_use();
        let (filtering, mip_skip) = args.texture_options();
        rogue_reborn::texture_options::set(filtering, mip_skip);
        // A later level's light is in its own pictures (its darkmaps)
        let lighting = (!args.flat_light && !args.demo && later.is_none()).then(|| {
            let file = level.source().map.with_extension("dmp");
            rogue_reborn::lighting::Lighting::new(if rogue_reborn::gamedata::resolve(&file).is_some() {
                dmp::read(&file).unwrap_or_else(|e| {
                    eprintln!("{e:#}");
                    dmp::Dmp::none()
                })
            } else {
                dmp::Dmp::none()
            }, rogue_reborn::lighting::gamma_table(gamma))
        }).map(|mut lighting| {
            let graph = level.graph().unwrap_or_else(|e| {
                eprintln!("{e:#}");
                None
            });
            lighting.load_cells(&level.source().map, graph.as_ref());
            lighting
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

        crate::loading_gl::tick();
        // Collision world built from the render triangles (MAP space)
        let world = CollisionWorld::from_level(level.as_ref(), Params::default());
        crate::loading_gl::tick();
        if args.info {
            println!("rooms={} objects={} portals={} planning_levels={} collision_triangles={}",
                level.rooms().rooms.len(), level.drawn().objects.len(),
                level.portals().len(), level.planning_levels().levels.len(),
                world.triangle_count());
            return None;
        }

        Some((Session {
            net_recorder, joined, net, net_clock, host_checked: hosted.is_none(), round_seen: 0, scene_log: None, scene_replay: None, hosted, playback, recorder: None, seed, rules_off: args.rules_off.clone(), scene_hunt_roe: args.scene_hunt_roe, scene_side_by_side: args.scene_side_by_side, scene_hunt_in_sight: args.scene_hunt_in_sight, gore_off: false, spawned_hunt_roe: false, spawned_hunt_teams: false, spawned_hunt_hidden: false, spawned_difficulty: args.difficulty, map_path: map_buf, map_num, level, later, lighting, baked,
        }, world))
    }

    // The player, the characters and the models, once the window is up
    pub fn start_game(&mut self, args: &Args, world: CollisionWorld) -> Game {
        // A game of the launcher's start begins (again, after rr's own RETRY): an earlier game's results are not its own
        if let Some(data) = rogue_reborn::testrun::data_dir() {
            rogue_reborn::results_file::forget(&data, rogue_reborn::results_file::attempt_from_env().as_deref());
        }
        // Floors and walls are sorted as the game's first frame has them before anyone is put on a
        // floor or a walking grid is made
        let mut world = world;
        world.set_original_slopes(self.original_slopes());
        // What rounds and eyes go through as well, before the covers are made
        world.rail_gaps = match self.playback.as_ref() {
            Some(p) => p.header().rules.rail_gaps,
            None => recording::live_rail_gaps(&self.rules_off),
        };
        // Eyes as well, which the start's camera is put at
        world.set_eye_heights(match self.playback.as_ref() {
            Some(p) => p.header().rules.eye_heights,
            None => recording::live_eye_heights(&self.rules_off),
        });
        let map_path = self.map_path.as_path();
        // Camera setup: start at mission-provided location
        let mut camera = Camera::new();

        // negate z_lh because original coordinates were RH for Direct3D
        // TODO: pull a player spawn from the map itself
        camera.position = [33924.6_f32, 33307.0_f32, -30028.3_f32];   // CSL
        // Spawn priority: --pos, --spawn-zone, a random mission spawn point, then
        // the fallback position above
        // A later level has none of this game's missions, whatever its name
        let mission_spawns = if args.demo { demo::spawns(args.npcs.unwrap_or(demo::MAX_NPCS)) } else if self.later.is_some() { Vec::new() } else { find_mission_spawns(map_path) };
        let mut own_spawn = None;
        // Playing a mission alone, the player and their team start where its plan inserts them,
        // unless a point was asked for
        let alone = self.joined.is_none() && self.playback.is_none() && !args.demo;
        // The plan's start is read whenever the player is alone: its kits apply wherever they start
        let plan_start = alone.then(|| self.plan_start(args, &world)).flatten().map(|s| if args.scene_no_pouches { s.without_pouches() } else { s });
        let level = self.level.clone();
        let room_of = |p: [f32; 3]| sim::room_with_floor(&level, &world, p);
        let insertion = Self::insertion_of(args, &world, room_of, plan_start.clone());
        let spawn = if args.pos.is_some() {
            None
        } else if let Some(walk) = self.later.as_ref().filter(|_| insertion.is_none()) {
            let spot = walk.start.as_ref().and_then(|zone| rogue_reborn::rse::level::stand_in(&world, zone));
            // Another map's place is no start on this one (a replay's is the one it records)
            if spot.is_none() && self.playback.is_none() {
                eprintln!("There is no floor in this mission's insertion zone.");
                std::process::exit(2);
            }
            spot
        } else if let Some(zone) = args.spawn_zone.as_deref() {
            find_zone_spawn(map_path, zone, &world).inspect(|s| println!("spawning in zone {zone} at {s:?}"))
        } else if let Some(start) = &insertion {
            // The place `Navigation::alone_feet` gives, which `rrlab --tactical-bake` keeps the squad's maps for
            let p = start.own_spot(room_of);
            println!("starting at team {}'s insertion point {:?}, at {p:?}, facing {:.0}", start.team, start.at, start.yaw);
            Some(Navigation::insertion_floor(&world, start, room_of).unwrap_or(p))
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
        crate::loading_gl::tick();
        let mut assets = Assets::load(&args, &characters, &model_path, &self.joined);
        crate::loading_gl::tick();
        // The mission whose terrorists stand in the level: the one a recording or the server names,
        // or else the level's own at the difficulty asked for
        let mission_file: Option<PathBuf> = match (&self.playback, &self.joined) {
            (Some(p), _) => recorded_mission_file(p.header()),
            (_, Some(s)) => setup_mission_file(s),
            _ => match &args.mission {
                Some(name) => mission::named(name, args.difficulty),
                None => mission::find(map_path, args.difficulty),
            }.filter(|_| !args.demo && self.later.is_none()),
        };
        // Our hunt settings: a server's game has none of them (its Setup does not carry them)
        let hunt = if self.joined.is_some() {
            mission::HuntOptions::default()
        } else {
            hunt_options(args, |name| rogue_reborn::config::saved_value(&args.config_path(), name), &args.exec)
        };
        // Where the team starts, which a hunt's safe distance keeps its terrorists from: the
        // player's own start, and every place of the plan's teams at their insertion points (from
        // the mission's file and the view as it starts, which a replay has too)
        // (as the game's start rule lays them out: a replay's as it was recorded)
        let start_rule = self.start_rule();
        self.gore_off = mission_file.as_deref().is_some_and(mission::gore_disabled);
        let team_start = |mission_file: &Path| -> Vec<[f32; 3]> {
            let eye = args.pos.unwrap_or(camera.position);
            let mut at = vec![[eye[0], eye[1] - world.params().eye_height, -eye[2]]];
            at.extend(hunt_team_places(mission::insertion_of(mission_file, start_rule).as_ref(), room_of));
            at
        };
        // What each character is to the mission's rules, as placed
        let mut roles: Vec<sim::rules::Role> = Vec::new();
        // Whether a hunt's terrorists run their teams' drawn rules of engagement, decided before any is made, and kept for
        // a scene's log
        self.spawned_hunt_roe = self.hunt_roe();
        // A Terrorist Hunt on a later game's level, which has no mission file: its terrorists are the game's roster
        let later_hunt = self.later.as_ref().filter(|_| args.later_hunt);
        let (npcs, npc_actor) = match (&self.joined, &mut characters, args.no_models, &mission_file) {
            (None, Some(c), false, None) if later_hunt.is_some() => {
                let walk = later_hunt.expect("checked by the guard");
                let roster = mission::borrowed_roster(&rogue_reborn::gamedata::list("data/mission"));
                if let Some(why) = rogue_reborn::rse::level::hunt_refusal_of(&walk.map_path, &walk.install.join(&walk.mission), roster.is_empty()) {
                    eprintln!("{why}");
                    std::process::exit(2);
                }
                self.spawned_difficulty = args.difficulty;
                let set_teams = hunt_teams_set(&args, |name| rogue_reborn::config::saved_value(&args.config_path(), name));
                let starts = self.terrorist_starts(args.difficulty, hunt, args.terrorists, self.spawned_hunt_roe, set_teams);
                self.spawned_hunt_teams = starts.hunt_teams;
                self.spawned_hunt_hidden = starts.hunt_hidden;
                let zone = walk.start.as_ref();
                let team_start = || {
                    let eye = args.pos.unwrap_or(camera.position);
                    vec![[eye[0], eye[1] - world.params().eye_height, -eye[2]]]
                };
                let (npcs, placed_roles) = sim::characters::start_later_hunt(roster, self.level.as_ref(), zone, self.seed, &starts, team_start, &world, c);
                roles = placed_roles;
                let source = rogue_reborn::level::Level::source(&walk.level);
                println!("terrorist hunt in {} on {}: {} terrorists", source.game, source.map.display(), npcs.len());
                let n = npcs.len();
                (npcs, vec![None; n])
            }
            // A hunt played together, placed as its server places it
            (Some(s), Some(c), false, Some(path)) if s.mission.as_deref().and_then(hunt_of).is_some() => {
                let count = s.mission.as_deref().and_then(hunt_of).map_or(0, |(count, _)| count);
                self.spawned_difficulty = s.difficulty;
                match hunt_terrorists(path, self.level.as_ref(), &world, c, self.seed, s.difficulty, count, s.mission.as_deref().is_some_and(hunt_in_teams), s.mission.as_deref().is_some_and(hunt_hidden_first)) {
                    Ok(npcs) => {
                        let n = npcs.len();
                        (npcs, vec![None; n])
                    }
                    Err(e) => {
                        eprintln!("{e:#}");
                        std::process::exit(2);
                    }
                }
            }
            (_, Some(c), false, Some(path)) => {
                // At the difficulty the server set the game up with, or our own
                let difficulty = self.joined.as_ref().map_or(args.difficulty, |s| s.difficulty);
                self.spawned_difficulty = difficulty;
                let set_teams = hunt_teams_set(&args, |name| rogue_reborn::config::saved_value(&args.config_path(), name));
                let starts = self.terrorist_starts(difficulty, hunt, args.terrorists, self.spawned_hunt_roe, set_teams);
                // Said of a hunt alone: no other mission's terrorists start otherwise
                self.spawned_hunt_teams = starts.hunt_teams && mission::kind_of(path).random_terrorists();
                self.spawned_hunt_hidden = starts.hunt_hidden && self.spawned_hunt_teams;
                match sim::characters::start_terrorists(path, self.level.as_ref(), self.seed, &starts, || team_start(path), &world, c) {
                    Ok((npcs, placed_roles)) => {
                        roles = placed_roles;
                        println!("{} terrorists from {}", npcs.len(), path.display());
                        let n = npcs.len();
                        (npcs, vec![None; n])
                    }
                    Err(e) => {
                        eprintln!("{e:#}");
                        (Vec::new(), Vec::new())
                    }
                }
            }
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
        let (npcs, npc_actor) = match kept_terrorists((npcs, npc_actor), args.no_terrorists, later_hunt.is_some(), hunt.safe_metres) {
            Ok(kept) => kept,
            Err(why) => {
                eprintln!("{why}");
                std::process::exit(2);
            }
        };
        assets.load_held(&characters);
        if let Some(p) = args.pos { camera.position = p; }
        if let Some(s) = &insertion { camera.yaw = s.yaw; }
        // In a game with seats he starts facing the way his place says
        if let (Some((client, _)), Some(s)) = (&self.net, &self.joined)
            && let Some(seat) = s.seats.get(client.slot())
        {
            camera.yaw = seat.yaw;
        }
        if let Some(y) = args.yaw { camera.yaw = y; }
        if let Some(p) = args.pitch { camera.pitch = p.clamp(-89.0, 89.0); }

        // The game: the player stands on the floor below the camera
        let eye_height = world.params().eye_height;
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
            map: match &self.later { Some(_) => String::new(), None if args.demo => "demo".to_string(), None => map_path.display().to_string() },
            later: self.later.as_ref().map(|w| rogue_reborn::level::Level::source(&w.level).clone()),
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
            mission: match &mission_file {
                Some(p) => Some(p.display().to_string()),
                None => self.later.as_ref().filter(|_| args.later_hunt).map(|walk| format!("{}{}", mission::LATER_HUNT, walk.mission.display())),
            },
            god: args.god,
            difficulty: args.difficulty,
            // The settings as the game begins, kept on its first frame (`Rules::for_frame`)
            rules: recording::Rules::default(),
            terrorists: args.terrorists.map(|n| n.min(u32::MAX as usize) as u32),
            hunt,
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
        sim.players[me].own = true;
        // How far the mission lets anyone see, as `build_sim` sets it
        sim.sight = mission_file.as_deref().map_or_else(|| mission::Setting::default().sight, mission::max_los);
        // What the elite team's far sight goes by besides
        sim.difficulty = self.spawned_difficulty;
        (sim.far_clip, sim.fog_half) = mission_file.as_deref().map_or((f32::INFINITY, f32::INFINITY), mission::sight_limits);
        sim.surveillance = mission_file.as_deref().is_some_and(mission::surveillance);
        if !args.demo && !args.flat_light && rogue_reborn::elite_night::night_sky(mission::sky(map_path).as_deref()) {
            sim.lights = Some(std::rc::Rc::new(rogue_reborn::lighting::of_level(map_path, args.gamma_to_use())));
        }
        // The level's surface file, as `build_sim` reads it (a replay starts here too)
        if !args.demo {
            sim.load_surfaces(map_path);
            // And its ladder strips, which a game with the ladder rule on climbs
            sim.load_ladder_walls();
        }
        if let Some(open) = args.doors_open {
            sim.set_doors_open(open);
        }
        sim.god = args.god;
        // Playing alone, the mission's victory conditions, hostages and extraction decide how it ends
        if starts_mission_rules(self.net.is_none(), args.demo, args.no_terrorists, !roles.is_empty() && roles.len() == sim.npcs.len()) {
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
            } else if self.later.is_some() && args.later_hunt {
                // A later level's hunt is won by its rule alone: every terrorist down
                let conditions = rogue_reborn::objectives::VicCond::parse(rogue_reborn::objectives::KILL_ALL);
                println!("mission rules: {:?}, {} conditions", mission::Kind::TerroristHunt, conditions.conds.len());
                sim.start_rules(sim::rules::MissionRules::new(mission::Kind::TerroristHunt, conditions, roles, None));
            }
        }
        // Spike (mission rules): playing alone in a mission with terrorists, death ends the mission
        if self.net.is_none() && sim.npcs.iter().any(|n| n.mind.is_some()) {
            sim.respawn = false;
        }
        if let Some(s) = &self.joined {
            // Set up as `build_sim` sets up the server's game, so that a recording plays back
            Self::apply_joined_setup(&mut sim, s);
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
        deal_player(&mut sim, Some(&mut assets), me, planned_kits, scripted('L').then_some(ammo));
        if let Some(s) = &self.joined {
            rogue_reborn::net::seats::dress(&mut sim, &s.seats, Some(&mut assets));
        }
        // The mission's objective objects, for the kits to work on
        if let Some(path) = mission_file.as_deref().filter(|_| has_mission_objects(self.joined.is_some(), self.playback.as_ref().map(|pb| pb.header().rules.objective_objects))) {
            sim.gadgets.objects = rogue_reborn::gadget::read_objects(path);
            sim.gadgets.quiet_rooms = rogue_reborn::mission::quiet_rooms(path);
        }
        sim.cold_rooms = mission_file.as_deref().map(rogue_reborn::mission::cold_rooms).unwrap_or_default();
        sim.set_infected_rooms(&mission_file.as_deref().map(rogue_reborn::mission::room_flags).unwrap_or_default());
        Self::apply_initial_rules(&mut sim, self.playback.as_ref(), self.joined.as_ref(), mission_file.as_deref(), &self.rules_off);
        // A recording plays back only with the data it was played with
        if let Some(Err(e)) = self.playback.as_ref().map(|pb| pb.check_data(&sim)) {
            eprintln!("{e:#}");
            std::process::exit(2);
        }
        // Playing alone, the level as it is now is the scene a restart goes back to
        if self.net.is_none() {
            sim.mark_start();
        }
        let mut squad = self.enlist_team(args, &mut sim, me, &mission_spawns, insertion.as_ref());
        // The operatives the campaign's roster has tired, by the save of the mission this game was started for
        let alone = self.net.is_none() && self.joined.is_none() && self.playback.is_none();
        if let (true, Some(start), Some(user)) = (alone, args.from_shell.as_deref(), rogue_reborn::gamedata::our_sets_root()) {
            sim.tired_men = rogue_reborn::campaign_save::tired_at_start(&rogue_reborn::gamedata::root_or_here(), &user, start);
        }
        deal_team(&mut sim, Some(&mut assets), me, &mut squad, plan_start.as_ref().filter(|_| self.net.is_none()), planned_kits, insertion.is_some());
        // A recording keeps whether its man started tired, and a replay has him so
        if let Some(recorder) = self.recorder.as_mut() {
            recorder.set_tired(sim.players[me].fatigued);
        }
        if let Some(pb) = &self.playback {
            sim.players[me].fatigued = pb.header().rules.tired;
        }
        Game { camera, assets, sim, me, npc_actor, eye_height, squad }
    }

/// Applies a joined server's setup rules to the client's local sim.
fn apply_joined_setup(sim: &mut sim::Sim, s: &Setup) {
    rogue_reborn::net::setup::apply_setup(sim, s);
}

/// Applies the initial version-gated rules to `sim` for playback, joined multiplayer, or solo play.
fn apply_initial_rules(sim: &mut sim::Sim, playback: Option<&Playback>, joined: Option<&Setup>, mission_file: Option<&Path>, rules_off: &[String]) {
    // Joined multiplayer clients already received the host's rules in `apply_joined_setup`
    if joined.is_some() {
        return;
    }
    // The mission's plates and placed sounds, for a game and a replay alike: the rules say whether they are there
    if let Some(path) = mission_file {
        let layout = mission::layout(path);
        sim.set_map_marks(&layout);
        sim.set_mission_plates(layout.plates);
        sim.set_mission_sounds(layout.emitters);
    }
    // Set before the mission's door states: a locked one takes its linked leaves
    sim.double_doors = match playback {
        Some(pb) => pb.header().rules.double_doors,
        None => rogue_reborn::recording::live_double_doors(rules_off),
    };
    // Initial door states (map locks + DoorStates block): on for live games and version >= 70 playbacks
    let locked_doors = match playback {
        Some(pb) => pb.header().rules.locked_doors,
        None => rogue_reborn::recording::live_locked_doors(),
    };
    if locked_doors {
        sim.locked_doors = true;
        sim.apply_map_locks();
        if let Some(path) = mission_file {
            sim.apply_door_states(&mission::layout(path).door_states);
        }
    }
    sim.mission_objects = match playback {
        Some(pb) => pb.header().rules.mission_objects,
        None => rogue_reborn::recording::live_mission_objects(),
    };
    sim.weapon_zooms = match playback {
        Some(pb) => pb.header().rules.weapon_zooms,
        None => rogue_reborn::recording::live_weapon_zooms(),
    };
    sim.shot_one_room = match playback {
        Some(pb) => pb.header().rules.shot_one_room,
        None => rogue_reborn::recording::live_shot_one_room(),
    };
    sim.zoom_steps = match playback {
        Some(pb) => pb.header().rules.zoom_steps,
        None => rogue_reborn::recording::live_zoom_steps(),
    };
    sim.set_floor_bound(match playback {
        Some(pb) => pb.header().rules.floor_bound,
        None => rogue_reborn::recording::live_floor_bound(),
    });
    sim.hostage_leaf_wait = match playback {
        Some(pb) => pb.header().rules.hostage_leaf_wait,
        None => rogue_reborn::recording::live_hostage_leaf_wait(),
    };
    sim.floor_stand_safe = match playback {
        Some(pb) => pb.header().rules.floor_stand_safe,
        None => rogue_reborn::recording::live_floor_stand_safe(),
    };
    sim.hostage_follow = match playback {
        Some(pb) => pb.header().rules.hostage_follow,
        None => rogue_reborn::recording::live_hostage_follow(),
    };
    sim.track_loops = match playback {
        Some(pb) => pb.header().rules.track_loops,
        None => rogue_reborn::recording::live_track_loops(),
    };
    sim.plan_steps = match playback {
        Some(pb) => pb.header().rules.plan_steps,
        None => rogue_reborn::recording::live_plan_steps(),
    };
    sim.animated_doors = match playback {
        Some(pb) => pb.header().rules.animated_doors,
        None => rogue_reborn::recording::live_animated_doors(),
    };
    sim.plan_steps_more = match playback {
        Some(pb) => pb.header().rules.plan_steps_more,
        None => rogue_reborn::recording::live_plan_steps_more(),
    };
    sim.auto_doors = match playback {
        Some(pb) => pb.header().rules.auto_doors,
        None => rogue_reborn::recording::live_auto_doors(),
    };
    sim.set_vehicle_rule(match playback {
        Some(pb) => pb.header().rules.vehicles,
        None => rogue_reborn::recording::live_vehicles(&[]),
    });
    sim.set_vehicle_damage_rule(match playback {
        Some(pb) => pb.header().rules.vehicle_damage,
        None => rogue_reborn::recording::live_vehicle_damage(&[]),
    });
    sim.climb_first = match playback {
        Some(pb) => pb.header().rules.climb_first,
        None => rogue_reborn::recording::live_climb_first(&[]),
    };
    sim.charge_rules = match playback {
        Some(pb) => pb.header().rules.charge_rules,
        None => rogue_reborn::recording::live_charge_rules(&[]),
    };
    sim.follow_floor = match playback {
        Some(pb) => pb.header().rules.follow_floor,
        None => rogue_reborn::recording::live_follow_floor(&[]),
    };
    sim.objects_break = match playback {
        Some(pb) => pb.header().rules.objects_break,
        None => rogue_reborn::recording::live_objects_break(&[]),
    };
    sim.objects_fall = match playback {
        Some(pb) => pb.header().rules.objects_fall,
        None => rogue_reborn::recording::live_objects_fall(&[]),
    };
    sim.hostage_fright = match playback {
        Some(pb) => pb.header().rules.hostage_fright,
        None => rogue_reborn::recording::live_hostage_fright(&[]),
    };
    sim.bullet_stun = match playback {
        Some(pb) => pb.header().rules.bullet_stun,
        None => rogue_reborn::recording::live_bullet_stun(&[]),
    };
    sim.hostage_backs_out = match playback {
        Some(pb) => pb.header().rules.hostage_backs_out,
        None => rogue_reborn::recording::live_hostage_backs_out(&[]),
    };
    sim.climb_front = match playback {
        Some(pb) => pb.header().rules.climb_front,
        None => rogue_reborn::recording::live_climb_front(&[]),
    };
    sim.hostage_surrender = match playback {
        Some(pb) => pb.header().rules.hostage_surrender,
        None => rogue_reborn::recording::live_hostage_surrender(&[]),
    };
    sim.hostage_returns = match playback {
        Some(pb) => pb.header().rules.hostage_returns,
        None => rogue_reborn::recording::live_hostage_returns(&[]),
    };
    sim.team_pace = match playback {
        Some(pb) => pb.header().rules.team_pace,
        None => rogue_reborn::recording::live_team_pace(&[]),
    };
    sim.ladder_motions = match playback {
        Some(pb) => pb.header().rules.ladder_motions,
        None => rogue_reborn::recording::live_ladder_motions(&[]),
    };
    sim.motion_clock = match playback {
        Some(pb) => pb.header().rules.motion_clock,
        None => rogue_reborn::recording::live_motion_clock(&[]),
    };
    sim.shared_targets = match playback {
        Some(pb) => pb.header().rules.shared_targets,
        None => rogue_reborn::recording::live_shared_targets(&[]),
    };
    // With no file to play, the frame's rules set it: it goes by the elite team
    sim.shown_parts = playback.is_some_and(|pb| pb.header().rules.shown_parts);
    sim.held_auto = match playback {
        Some(pb) => pb.header().rules.held_auto,
        None => rogue_reborn::recording::live_held_auto(&[]),
    };
    sim.fight_on_the_move = match playback {
        Some(pb) => pb.header().rules.fight_on_the_move,
        None => rogue_reborn::recording::live_fight_on_the_move(&[]),
    };
    sim.squeeze_out = match playback {
        Some(pb) => pb.header().rules.squeeze_out,
        None => rogue_reborn::recording::live_squeeze_out(&[]),
    };
    sim.terrorist_crossfire = match playback {
        Some(pb) => pb.header().rules.terrorist_crossfire,
        None => rogue_reborn::recording::live_terrorist_crossfire(&[]),
    };
    sim.viewer_ray = match playback {
        Some(pb) => pb.header().rules.viewer_ray,
        None => rogue_reborn::recording::live_viewer_ray(&[]),
    };
    sim.team_follow = match playback {
        Some(pb) => pb.header().rules.team_follow,
        None => rogue_reborn::recording::live_team_follow(&[]),
    };
    sim.terrorist_posts = match playback {
        Some(pb) => pb.header().rules.terrorist_posts,
        None => rogue_reborn::recording::live_terrorist_posts(&[]),
    };
    sim.real_frags = match playback {
        Some(pb) => pb.header().rules.real_frags,
        None => rogue_reborn::recording::live_real_frags(&[]),
    };
    sim.frag_doors = match playback {
        Some(pb) => pb.header().rules.frag_doors,
        None => rogue_reborn::recording::live_frag_doors(&[]),
    };
    sim.frag_fragments = match playback {
        Some(pb) => pb.header().rules.frag_fragments,
        None => rogue_reborn::recording::live_frag_fragments(&[]),
    };
    sim.quiet_rifles = match playback {
        Some(pb) => pb.header().rules.quiet_rifles,
        None => rogue_reborn::recording::live_quiet_rifles(&[]),
    };
    sim.spread_by_gait = match playback {
        Some(pb) => pb.header().rules.spread_by_gait,
        None => rogue_reborn::recording::live_spread_by_gait(&[]),
    };
    sim.idle_life = match playback {
        Some(pb) => pb.header().rules.idle_life,
        None => rogue_reborn::recording::live_idle_life(&[]),
    };
    sim.falls_hurt = match playback {
        Some(pb) => pb.header().rules.falls_hurt,
        None => rogue_reborn::recording::live_falls_hurt(&[]),
    };
    sim.bloom_by_speed = match playback {
        Some(pb) => pb.header().rules.bloom_by_speed,
        None => rogue_reborn::recording::live_bloom_by_speed(&[]),
    };
    sim.operating_door = match playback {
        Some(pb) => pb.header().rules.operating_door,
        None => rogue_reborn::recording::live_operating_door(&[]),
    };
    sim.lost_enemy_zones = match playback {
        Some(pb) => pb.header().rules.lost_enemy_zones,
        None => rogue_reborn::recording::live_lost_enemy_zones(&[]),
    };
    sim.hostages_hold_back = match playback {
        Some(pb) => pb.header().rules.hostages_hold_back,
        None => rogue_reborn::recording::live_hostages_hold_back(&[]),
    };
    sim.escort_follow = match playback {
        Some(pb) => pb.header().rules.escort_follow,
        None => rogue_reborn::recording::live_escort_follow(&[]),
    };
    sim.throw_motion = match playback {
        Some(pb) => pb.header().rules.throw_motion,
        None => rogue_reborn::recording::live_throw_motion(&[]),
    };
    sim.pace_rules = match playback {
        Some(pb) => pb.header().rules.pace_rules,
        None => rogue_reborn::recording::live_pace_rules(&[]),
    };
    sim.through_people = match playback {
        Some(pb) => pb.header().rules.through_people,
        None => rogue_reborn::recording::live_through_people(&[]),
    };
    sim.hands_busy = match playback {
        Some(pb) => pb.header().rules.hands_busy,
        None => rogue_reborn::recording::live_hands_busy(&[]),
    };
    sim.objective_objects = match playback {
        Some(pb) => pb.header().rules.objective_objects,
        None => rogue_reborn::recording::live_objective_objects(&[]),
    };
    sim.object_links = match playback {
        Some(pb) => pb.header().rules.object_links,
        None => rogue_reborn::recording::live_object_links(&[]),
    };
    sim.peek_rules = match playback {
        Some(pb) => pb.header().rules.peek_rules,
        None => rogue_reborn::recording::live_peek_rules(&[]),
    };
    sim.gesture_arms = match playback {
        Some(pb) => pb.header().rules.gesture_arms,
        None => rogue_reborn::recording::live_gesture_arms(&[]),
    };
    sim.world.rail_gaps = match playback {
        Some(pb) => pb.header().rules.rail_gaps,
        None => rogue_reborn::recording::live_rail_gaps(&[]),
    };
    sim.yield_legs = match playback {
        Some(pb) => pb.header().rules.yield_legs,
        None => rogue_reborn::recording::live_yield_legs(&[]),
    };
    sim.reload_rules = match playback {
        Some(pb) => pb.header().rules.reload_rules,
        None => rogue_reborn::recording::live_reload_rules(&[]),
    };
    sim.trigger_rules = match playback {
        Some(pb) => pb.header().rules.trigger_rules,
        None => rogue_reborn::recording::live_trigger_rules(&[]),
    };
    sim.own_stats = match playback {
        Some(pb) => pb.header().rules.own_stats,
        None => rogue_reborn::recording::live_own_stats(&[]),
    };
    sim.followers_run = match playback {
        Some(pb) => pb.header().rules.followers_run,
        None => rogue_reborn::recording::live_followers_run(&[]),
    };
    sim.terrorist_climb = match playback {
        Some(pb) => pb.header().rules.terrorist_climb,
        None => rogue_reborn::recording::live_terrorist_climb(&[]),
    };
    sim.terrorist_legs = match playback {
        Some(pb) => pb.header().rules.terrorist_legs,
        None => rogue_reborn::recording::live_terrorist_legs(&[]),
    };
    sim.blast_senses = match playback {
        Some(pb) => pb.header().rules.blast_senses,
        None => rogue_reborn::recording::live_blast_senses(&[]),
    };
    sim.bloom_on_sprint = match playback {
        Some(pb) => pb.header().rules.bloom_on_sprint,
        None => rogue_reborn::recording::live_bloom_on_sprint(&[]),
    };
    sim.hostage_strip_ways = match playback {
        Some(pb) => pb.header().rules.hostage_strip_ways,
        None => rogue_reborn::recording::live_hostage_strip_ways(&[]),
    };
    sim.round_rooms = match playback {
        Some(pb) => pb.header().rules.round_rooms,
        None => rogue_reborn::recording::live_round_rooms(&[]),
    };
    sim.small_sounds = match playback {
        Some(pb) => pb.header().rules.small_sounds,
        None => rogue_reborn::recording::live_small_sounds(&[]),
    };
    sim.timed_goals = match playback {
        Some(pb) => pb.header().rules.timed_goals,
        None => rogue_reborn::recording::live_timed_goals(&[]),
    };
    sim.mission_verdicts = match playback {
        Some(pb) => pb.header().rules.mission_verdicts,
        None => rogue_reborn::recording::live_mission_verdicts(&[]),
    };
    sim.stock_ai_rest = match playback {
        Some(pb) => pb.header().rules.stock_ai_rest,
        None => rogue_reborn::recording::live_stock_ai_rest(&[]),
    };
    sim.stock_ai_leftovers = match playback {
        Some(pb) => pb.header().rules.stock_ai_leftovers,
        None => rogue_reborn::recording::live_stock_ai_leftovers(&[]),
    };
    sim.set_map_objects(match playback {
        Some(pb) => pb.header().rules.map_objects,
        None => rogue_reborn::recording::live_map_objects(&[]),
    });
    sim.load_pace = match playback {
        Some(pb) => pb.header().rules.load_pace,
        None => rogue_reborn::recording::live_load_pace(&[]),
    };
    sim.file_starts = match playback {
        Some(pb) => pb.header().rules.file_starts,
        None => rogue_reborn::recording::live_file_starts(&[]),
    };
    sim.chosen_ammo = match playback {
        Some(pb) => pb.header().rules.chosen_ammo,
        None => rogue_reborn::recording::live_chosen_ammo(&[]),
    };
    if let Some(path) = mission_file {
        sim.load_vehicles(path);
    }
}

// The plan's start for a mission played alone (`None` when it has no plan)
    fn plan_start(&self, args: &Args, world: &CollisionWorld) -> Option<rogue_reborn::plan::Start> {
        let rule = self.start_rule();
        // A later game's level has no mission of the game played: a plan named for it brings its squad and their gear
        if let Some(walk) = &self.later {
            let (zone, file) = (walk.start.as_ref()?, args.plan.as_deref()?);
            let floor = rogue_reborn::rse::level::stand_in(world, zone)?[1];
            let plan = rogue_reborn::plan::read(file).map_err(|e| eprintln!("{e:#}")).ok()?;
            return rogue_reborn::plan::maps::squad_in(plan, zone, floor).start(rule);
        }
        // Watched from the start, a mission whose shipped plan the AI does not win has orders of our own (`plan::watch`)
        if args.observe {
            let file = match &args.mission {
                Some(name) => mission::named(name, args.difficulty),
                None => mission::find(self.map_path.as_path(), args.difficulty),
            };
            if let Some(file) = file {
                return rogue_reborn::plan::watch::start(&file, args.plan.as_deref(), None, rule);
            }
        }
        let path = match &args.plan {
            Some(path) => path.clone(),
            None => {
                let file = match &args.mission {
                    Some(name) => mission::named(name, args.difficulty),
                    None => mission::find(self.map_path.as_path(), args.difficulty),
                };
                mission::default_plan(&file?)?
            }
        };
        // The plan's orders file is laid in here and not in `mission`, which the mesh code takes in
        mission::insertion_from(&path, rule).map(|mut start| {
            rogue_reborn::plan::holds::apply(&mut start, &path);
            start
        })
    }

    /// Whether floors and walls are sorted by the original's slope rule: by the rules of its first
    /// frame (`recording::Rules::original_slopes`) in a replay, off in a server's game but a hunt, else on
    fn original_slopes(&self) -> bool {
        if let Some(setup) = &self.joined {
            return rogue_reborn::net::setup::slopes_as_alone(setup);
        }
        original_slopes_of(self.playback.as_ref().map(|p| p.header()), self.net.is_some() || self.joined.is_some())
    }

    /// How the game starts the plan's teams: by the rules of its first frame
    /// (`recording::Rules::plan_execution`), so a replay's as its file has them, and a game played
    /// alone's as the live rules have them (a card's `rules_off` may turn it off). A server's game
    /// has no plan teams, and the rule off.
    fn start_rule(&self) -> rogue_reborn::plan::StartRule {
        start_rule_of(self.playback.as_ref().map(|p| p.header()), self.net.is_some() || self.joined.is_some(), &self.rules_off, self.seed)
    }

    /// Whether a hunt's terrorists run the rules of engagement drawn for their teams: by the rules of
    /// its first frame (`recording::Rules::hunt_roe`) in a replay, the live rules otherwise (a card's
    /// `rules_off` may turn it off). A server's game has it off.
    fn hunt_roe(&self) -> bool {
        hunt_roe_of(self.playback.as_ref().map(|p| p.header()), self.scene_hunt_roe, self.net.is_some() || self.joined.is_some(), &self.rules_off)
    }

    /// How the mission's terrorists start (`sim::characters::start_terrorists`): at `difficulty`,
    /// by the rules of its first frame in a replay, the live rules otherwise, all off in a server's
    /// game; with our hunt settings `hunt`, the count `asked` for, and the hunt's rules of
    /// engagement as `hunt_roe` (`Session::hunt_roe`, decided before any terrorist is made)
    fn terrorist_starts(&self, difficulty: mission::Difficulty, hunt: mission::HuntOptions, asked: Option<usize>, hunt_roe: bool, set_teams: bool) -> sim::characters::TerroristStarts {
        let mut starts = terrorist_starts_of(self.playback.as_ref().map(|p| p.header()), self.net.is_some() || self.joined.is_some(), &self.rules_off, difficulty, hunt, asked, hunt_roe, set_teams);
        // A test scene made before the start in file is played again side by side
        starts.file_starts &= !self.scene_side_by_side;
        starts.hunt_hidden &= !self.scene_hunt_in_sight;
        starts
    }

    // Where the plan inserts the player: its start, unless a point was asked for or it has no floor.
    // `room_of` is the room a spot of the team's file is in (`sim::room_with_floor`).
    fn insertion_of(args: &Args, world: &CollisionWorld, room_of: impl Fn([f32; 3]) -> Option<u32> + Copy, plan_start: Option<rogue_reborn::plan::Start>) -> Option<rogue_reborn::plan::Start> {
        plan_start
            .filter(|_| args.pos.is_none() && args.spawn_zone.is_none() && args.spawn.is_none())
            .filter(|s| {
                let floor = Navigation::insertion_floor(world, s, room_of);
                if floor.is_none() {
                    eprintln!("no floor at team {}'s insertion point {:?}: starting at a multiplayer spawn point", s.team, s.own_spot(room_of));
                }
                floor.is_some()
            })
    }

    /// Start the scene over on the level that is loaded (`Sim::restart_scene`, from the game's
    /// seed) and deal it as `start_game` does: the player carries the plan's kit and grenades, the
    /// old teammates leave, and the team is enlisted again with theirs, in their uniforms and
    /// names. Playing alone only. `me` is the player's slot.
    pub fn restage(&mut self, args: &Args, sim: &mut sim::Sim, assets: &mut Assets, me: usize) -> Option<Squad> {
        debug_assert!(self.net.is_none(), "a scene is restarted when playing alone");
        let spawns = if args.demo { demo::spawns(args.npcs.unwrap_or(demo::MAX_NPCS)) } else { find_mission_spawns(self.map_path.as_path()) };
        let alone = self.joined.is_none() && self.playback.is_none() && !args.demo;
        let plan_start = alone.then(|| self.plan_start(args, &sim.world)).flatten().map(|s| if args.scene_no_pouches { s.without_pouches() } else { s });
        let insertion = Self::insertion_of(args, &sim.world, |p| sim.room_with_floor(p), plan_start.clone());
        let planned_kits = plan_start.as_ref().filter(|_| args.record.is_none());
        let scripted = |key| args.walk.is_some() && args.hold.as_deref().is_some_and(|h| h.to_ascii_uppercase().contains(key));
        let short = scripted('L').then(|| if scripted('E') { 0 } else { 10 });
        redeal(sim, Some(assets), me, args.seed.unwrap_or(0x5eed), plan_start.as_ref(), planned_kits, insertion.is_some(), short, |sim| self.enlist_team(args, sim, me, &spawns, insertion.as_ref()))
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
        let teams = start.filter(|s| args.team.is_none() && s.several_teams());
        let planned = start.map(|s| if teams.is_some() { s.mates.len() } else { s.crew_now().len() });
        let wanted = args.team.unwrap_or(planned.unwrap_or(if mission || self.later.is_some() { 3 } else { 0 })).min(MAX_TEAM);
        // (a man alone whose team has orders is a team of one, which runs them when he is watched)
        let own_plan = args.team.is_none() && start.and_then(|s| s.own_team()).is_some_and(|t| !t.orders.is_empty());
        if wanted == 0 && !own_plan {
            return None;
        }
        if self.net.is_some() || self.playback.is_some() || args.record.is_some() {
            if args.team.is_some() {
                eprintln!("--team is for playing alone, and not while recording or replaying: no teammates");
            }
            return None;
        }
        // Room for every team at the team_size setting's size (the game's players at the original's
        // four): only here, a game played alone, never a recording, its replay or a server
        // (a plan made at a larger size than the setting's: room for all its men)
        sim.make_room_for(rogue_reborn::shell::roster_page::roster_room().max(start.map_or(0, |s| s.men())));
        let map = if args.demo { "demo".to_string() } else { self.map_path.display().to_string() };
        // The team's grid crosses the ladders the game has, so they are chosen before it is built, as
        // the rules of a live game say (the card's `rules_off` too); `rrlab --tactical-bake` does the same
        if !args.demo {
            sim.use_live_ladders(&self.rules_off);
            // And the floors it stands on, which the grid walks too
            sim.set_stair_floor_fix(recording::live_stair_floor_fix(&self.rules_off));
        }
        // And how the plan's teams run, as the live rules have it (the start already laid out by it:
        // `start_rule`), so that the squad is made under the rule its first frame sets
        sim.plan_execution = recording::live_plan_execution(&self.rules_off);
        let feet = sim.players[me].player.pos;
        // The grid reaches every team's insertion point. `rrlab --tactical-bake` builds the same
        // grid, so the maps it keeps are the ones asked for here.
        let mut squad = starting_squad(Some(Navigation::for_squad_alone(sim, &map, feet, teams)));
        match start {
            Some(start) => {
                for note in &start.notes {
                    println!("plan: {note}");
                }
                place_plan(&mut squad, sim, me, start, wanted, teams.is_some(), own_plan);
                squad.team.waits.notes = start.notes.clone();
            }
            None => {
                let slots = squad.enlist(sim, me, spawns, wanted);
                for &slot in &slots {
                    let at = sim.players[slot].player.pos;
                    println!("teammate {} at ({:.0}, {:.0}, {:.0})", slot + 1, at[0], at[1], at[2]);
                }
            }
        }
        Some(squad)
    }

    // What runs after the loop: leave the server, write the recordings, report a replay, and
    // start the viewer again if F3 asked for it. `release` holds the window and the sound
    // device then, which are let go first so the new viewer has them to itself.
    /// The words and name of the game to start in this one's place when it restarted (main starts it
    /// once all else is let go: see `relaunch::replace`)
    pub fn finish(&mut self, args: &Args, sim: &sim::Sim, release: Option<(glfw::PWindow, Option<sound::Sound>)>, resume: Option<&str>) -> Option<(Vec<std::ffi::OsString>, String)> {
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
            let words = restart_words(std::env::args_os().skip(1), &args.once, resume);
            return Some((words, format!("the game again{}", resume.map_or(String::new(), |at| format!(" for the test run at {at}")))));
        }
        None
    }
}

/// What is wrong with the plan file the game was given (`--plan`), if it cannot be read: the game
/// does not start then, for a squad it was not given would play in the plan's place
pub fn plan_problem(args: &Args) -> Option<String> {
    let path = args.plan.as_ref()?;
    rogue_reborn::plan::read(path).err().map(|e| format!("the plan {} could not be read ({e:#}): the game does not start without the squad it was given", path.display()))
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

// The rrsrv flags that turn on the host's additions to the original's rules in the game it hosts:
// each one the host has on, by its saved setting (`saved`) or an --exec line after it, is on for
// everyone there. The hosted server owns the game and sends its rules to each player as they join.
/// Leaves the reason a game could not be joined where the launcher reads it
fn leave_why(why: &str) {
    if let Some(file) = lan::why_file() {
        let _ = std::fs::write(file, why);
    }
}

/// The server's words for the game `rr --host` starts: a terrorist hunt together on `--hunt`'s mission, else
/// Team Survival on the level asked for; the seed `--seed`, or for a hunt the `fresh` one
fn hosted_game(args: &Args, fresh: u64) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut add = |w: &[&str]| words.extend(w.iter().map(|w| w.to_string()));
    let mut seed = args.seed;
    if let Some(name) = &args.hunt {
        add(&["--hunt", &args.terrorists.unwrap_or(mission::HUNT_TERRORISTS).to_string(), "--mission", name]);
        seed = seed.or(Some(fresh));
    } else {
        add(&["--teams", "--rounds"]);
        match (&args.map, &args.level) {
            _ if args.demo => add(&["--demo"]),
            (Some(map), _) => add(&["--map", &map.display().to_string()]),
            (None, level) => add(&["--level", level.as_deref().unwrap_or("citystreet_large")]),
        }
    }
    if let Some(seed) = seed {
        add(&["--seed", &seed.to_string()]);
    }
    words
}

fn host_additions(saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> Vec<&'static str> {
    let mut flags: Vec<&'static str> = [("lean_move", "--lean-move"), ("fluid_doors", "--fluid-doors"), ("smoke_cloud", "--smoke-cloud"), ("doors_stop_blasts", "--doors-stop-blasts"), ("footsteps_heard", "--footsteps-heard"), ("leaf_concealment", "--leaf-concealment"), ("body_clearance", "--body-clearance"), ("hunt_teams", "--hunt-teams"), ("cam3p_modern", "--cam3p")].into_iter().filter(|(name, _)| {
        // (nothing saved is the setting's own default: on for the men kept out of walls, off for the others)
        host_value(name, &saved, exec).map_or(*name == "body_clearance", |v| v == "1" || v.eq_ignore_ascii_case("true"))
    }).map(|(_, flag)| flag).collect();
    // The terrorists by difficulty are read only under the elite team
    let elite = host_value("rainbow_ai", &saved, exec).is_some_and(|v| v == "elite");
    if elite {
        // (nothing saved is the setting's own default, Recruit only; the old on and off are every difficulty and none)
        match host_value("elite_balance", &saved, exec).map(|v| v.to_ascii_lowercase()).as_deref() {
            None | Some("recruit") => flags.push("--elite-balance-recruit"),
            Some("all" | "1" | "true") => flags.push("--elite-balance"),
            _ => {}
        }
    }
    // The handling is a name, not a switch: modern turns it on, and so does the elite team, as in a game played alone
    let off = host_value("elite_off", &saved, exec).unwrap_or_default();
    if crate::state::handles_modern(&host_value("handling", &saved, exec).unwrap_or_default(), if elite { "elite" } else { "" }, &off) {
        flags.push("--modern-handling");
    }
    flags
}

/// The host's terrorist fall speed for rrsrv's --death-fall-speed, read as `host_additions` reads
/// the switches: None at 1 (the server's own default), or when it is not one of the speeds
fn host_fall_speed(saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> Option<&'static str> {
    let v = host_value("death_fall_speed", &saved, exec)?;
    rogue_reborn::sim::characters::DEATH_FALL_SPEEDS.iter().copied().find(|s| *s == v).filter(|s| *s != "1")
}

/// The team size as the saved settings and `--exec` have it, before the first game starts: the
/// console applies the settings only after a game started from the command line has begun
pub fn set_team_size_early(args: &Args) {
    let saved = |name: &str| rogue_reborn::config::saved_value(&args.config_path(), name);
    rogue_reborn::plan::set_team_size(&team_size_value(&saved, &args.exec));
}

/// The `team_size` setting's value: `--exec`'s, else the saved one, else none (the original's four)
fn team_size_value(saved: &impl Fn(&str) -> Option<String>, exec: &[String]) -> String {
    host_value("team_size", saved, exec).unwrap_or_default()
}

/// A setting of the host's: the last --exec line that sets it, else its saved value
fn host_value(name: &str, saved: &impl Fn(&str) -> Option<String>, exec: &[String]) -> Option<String> {
    let set = exec.iter().filter_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some(name)).then(|| words.next().map(|v| v.trim_matches('"').to_string())).flatten()
    }).last();
    set.or_else(|| saved(name))
}

/// How a game starts the plan's teams (`Session::start_rule`): by the file's rule when it replays
/// one (`recorded`), with the rule off in a server's game (`served`), else by the live rules with
/// the card's `rules_off`; picked from the game's `seed`
fn start_rule_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String], seed: u64) -> rogue_reborn::plan::StartRule {
    let on = match recorded {
        Some(h) => h.rules.plan_execution,
        None => !served && recording::live_plan_execution(rules_off),
    };
    if on { rogue_reborn::plan::StartRule::live(seed) } else { rogue_reborn::plan::StartRule::Before }
}

/// How a game starts its terrorists (`Session::terrorist_starts`): each rule from the file it
/// replays (`recorded`), off in a server's game (`served`), else the live rules with the card's
/// `rules_off`; the hunt's rules of engagement as `hunt_roe` (`hunt_roe_of`) says
fn terrorist_starts_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String], difficulty: mission::Difficulty, hunt: mission::HuntOptions, asked: Option<usize>, hunt_roe: bool, set_teams: bool) -> sim::characters::TerroristStarts {
    sim::characters::TerroristStarts {
        difficulty,
        scaled_skills: difficulty_skills_of(recorded, served, rules_off),
        node_height_starts: node_height_starts_of(recorded, served, rules_off),
        spacing: mission::Spacing::of(spaced_starts_of(recorded, served, rules_off), scaled_starts_of(recorded, served, rules_off)),
        insertion_facing: insertion_facing_of(recorded, served, rules_off),
        zone_box: zone_box_of(recorded, served, rules_off),
        hunt,
        asked,
        hunt_roe,
        // A server's game starts its teams as its `build_sim` does, by the live rule
        file_starts: match recorded {
            Some(h) => h.rules.file_starts,
            None => recording::live_file_starts(if served { &[] } else { rules_off }),
        },
        // The setting `hunt_teams` as `set_teams` has it; a server's Setup does not carry it
        hunt_teams: match recorded {
            Some(h) => h.rules.hunt_teams,
            None => !served && set_teams && recording::live_hunt_teams(rules_off),
        },
        hunt_hidden: match recorded {
            Some(h) => h.rules.hunt_hidden,
            None => !served && set_teams && recording::live_hunt_teams(rules_off) && recording::live_hunt_hidden(rules_off),
        },
    }
}

/// Whether a game sorts floors and walls by the original's slope rule (`Session::original_slopes`):
/// the file's rule when it replays one (`recorded`), off in a server's game (`served`), else the
/// live rule
fn original_slopes_of(recorded: Option<&recording::Header>, served: bool) -> bool {
    match recorded {
        Some(h) => h.rules.original_slopes,
        None => !served && recording::live_original_slopes(),
    }
}

/// Whether a game's terrorists have the skills the difficulty leaves them (`Session::terrorist_starts`):
/// the file's rule when it replays one (`recorded`), off in a server's game (`served`), else the live
/// rules with the card's `rules_off`
fn difficulty_skills_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.difficulty_skills,
        None => !served && recording::live_difficulty_skills(rules_off),
    }
}

/// Whether a hunt's terrorists face away from the insertion zone (`Session::terrorist_starts`): the
/// file's rule when it is a replay, off on a server's game, the live rule otherwise
fn insertion_facing_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.insertion_facing,
        None => !served && recording::live_insertion_facing(rules_off),
    }
}

/// Whether a hunt's terrorists run their teams' drawn rules of engagement (`Session::hunt_roe`): the
/// file's rule when it is a replay, a test scene's own when one is played again, off on a server's game, the live
/// rule otherwise
fn hunt_roe_of(recorded: Option<&recording::Header>, scene: Option<bool>, served: bool, rules_off: &[String]) -> bool {
    match (recorded, scene) {
        (Some(h), _) => h.rules.hunt_roe,
        (None, Some(on)) => on && recording::live_closed_head_aim(),
        (None, None) => !served && recording::live_hunt_roe(rules_off),
    }
}

/// Whether a hunt's terrorists stand at their point's height (`Session::terrorist_starts`): the
/// file's rule when it is a replay, off on a server's game, the live rule otherwise
fn node_height_starts_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.node_height_starts,
        None => !served && recording::live_node_height_starts(rules_off),
    }
}

/// Whether a hunt's terrorists keep out of the insertion zones' boxes (`Session::terrorist_starts`): the
/// file's rule when it is a replay, off on a server's game, the live rule otherwise
fn zone_box_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.zone_box,
        None => !served && recording::live_zone_box(rules_off),
    }
}

/// Whether a hunt's terrorists start apart (`Session::spaced_starts`): the file's rule when it
/// replays one (`recorded`), off in a server's game (`served`), else the live rules with the card's
/// `rules_off`
fn spaced_starts_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.spaced_starts,
        None => !served && recording::live_spaced_starts(rules_off),
    }
}

/// Whether the gap between a hunt's starts grows with the map and the count (`Session::terrorist_starts`),
/// by the same sources as `spaced_starts_of`
fn scaled_starts_of(recorded: Option<&recording::Header>, served: bool, rules_off: &[String]) -> bool {
    match recorded {
        Some(h) => h.rules.scaled_starts,
        None => !served && recording::live_scaled_starts(rules_off),
    }
}

/// Where the plan's teams start, which a hunt's safe distance keeps its terrorists from (with the
/// player's own feet): every place of the player's team and of each team of the plan. A replay
/// lays them out again by its file's start rule, so what lays them out (`plan::FILE_OFFSETS`,
/// `plan::LEADER_FIRST`, `sim::room_with_floor`) is part of version 27 recordings.
fn hunt_team_places(start: Option<&rogue_reborn::plan::Start>, room_of: impl Fn([f32; 3]) -> Option<u32> + Copy) -> Vec<[f32; 3]> {
    start.map(|s| s.spots(room_of).into_iter().chain(s.teams.iter().flat_map(|t| t.spots(room_of))).collect()).unwrap_or_default()
}

/// Each of a team's `n` members' place in its file (`Start::file`, which gives the member at each
/// place), or, for a team that starts side by side (no file), his place in the team's order
fn file_places_of(file: &[usize], n: usize) -> Vec<Option<usize>> {
    if file.is_empty() {
        return (0..n).map(Some).collect();
    }
    let mut places = vec![None; n];
    for (c, &member) in file.iter().enumerate() {
        if let Some(p) = places.get_mut(member) {
            *p = Some(c);
        }
    }
    places
}

/// The plan's teams in the game as a mission played alone starts them, the player `me` already at
/// his place: `wanted` teammates at the other places of his team (`Start::spots`; those the places
/// lack stand beside him), named as the plan names them, and with `teams` each other team of the
/// plan at its own start, running its plan. A spot of a file in another room than its start's is
/// passed over (`sim::room_with_floor`). Started in file, every member faces the team's heading
/// from the first tick, as the player does. What the start gave each team is kept for the test
/// cards (`Squad::start_file`). Returns the player's teammates' slots.
fn place_plan(squad: &mut Squad, sim: &mut sim::Sim, me: usize, start: &rogue_reborn::plan::Start, wanted: usize, teams: bool, own_plan: bool) -> Vec<usize> {
    let on_floor = |sim: &sim::Sim, p: [f32; 3]| [p[0], sim.world.ground_at(p[0], p[2], p[1] + sim::START_REACH).unwrap_or(p[1]), p[2]];
    let in_file = !start.file.is_empty();
    // The other members' places in the plan, in the team's order
    let spots = start.spots(|p| sim.room_with_floor(p));
    let places = file_places_of(&start.file, spots.len());
    let mates: Vec<usize> = (0..spots.len()).filter(|&k| k != start.place).collect();
    let mate_spots: Vec<[f32; 3]> = mates.iter().map(|&k| spots[k]).collect();
    let took = squad.enlist_at_spots(sim, me, &mate_spots, wanted);
    let slots: Vec<usize> = took.iter().map(|t| t.0).collect();
    if in_file {
        for &slot in &slots {
            sim.players[slot].look.0 = sim::quantize(start.yaw);
        }
    }
    // Where the start put each: the player at his place, each teammate at the spot he took (one
    // put beside the player has none, and no place in the file)
    let mut file = StartFile { at: start.at, heading: start.heading, yaw: start.yaw, ..StartFile::default() };
    file.spots.push((me, on_floor(sim, spots[start.place])));
    file.places.push((me, places[start.place]));
    for &(slot, took) in &took {
        if let Some(i) = took {
            file.spots.push((slot, on_floor(sim, mate_spots[i])));
        }
        file.places.push((slot, took.and_then(|i| places[mates[i]])));
    }
    squad.start_file = Some(file);
    // The plan's names for the caption of a takeover: the team's own characters first, then the others'
    squad.name(me, &start.me);
    for (&slot, name) in slots.iter().zip(start.crew(wanted + 1)) {
        squad.name(slot, &name);
    }
    for &slot in &slots {
        let at = sim.players[slot].player.pos;
        println!("teammate {} at ({:.0}, {:.0}, {:.0})", slot + 1, at[0], at[1], at[2]);
    }
    // The player's team runs its plan only when told to stop following
    if let Some(own) = start.own_team().filter(|_| own_plan) {
        squad.set_plan(own.number, &own.orders, true);
    }
    if teams {
        for plan in start.teams.iter().filter(|t| t.number != start.team) {
            let mut team = squad.sibling();
            let spots = plan.spots(|p| sim.room_with_floor(p));
            let raised = team.raise_team(sim, &spots, plan.yaw);
            team.set_plan(plan.number, &plan.orders, false);
            let places = file_places_of(&plan.file, spots.len());
            team.start_file = Some(StartFile {
                at: plan.at, heading: plan.heading, yaw: plan.yaw,
                spots: raised.iter().zip(&spots).map(|(&slot, &p)| (slot, on_floor(sim, p))).collect(),
                places: raised.iter().zip(places).map(|(&slot, c)| (slot, c)).collect(),
                seen: Vec::new(),
            });
            for (&slot, op) in raised.iter().zip(&plan.members) {
                squad.name(slot, &op.name);
            }
            for &slot in &raised {
                let at = sim.players[slot].player.pos;
                println!("team {}: operative {} at ({:.0}, {:.0}, {:.0}), {} steps in its plan", plan.number, slot + 1, at[0], at[1], at[2], plan.orders.len());
            }
            squad.add_team(team);
        }
    }
    slots
}

/// A scene over, dealt as a game's start is: the old teammates leave, the sim restarts from `seed`,
/// the player carries the plan's kit again, `enlist` makes the team and it is dealt its own.
/// What they all do then counts for the scene's results, as it does from a game's start alone.
#[allow(clippy::too_many_arguments)]
fn redeal(sim: &mut sim::Sim, mut assets: Option<&mut Assets>, me: usize, seed: u64, plan: Option<&rogue_reborn::plan::Start>, kits: Option<&rogue_reborn::plan::Start>, inserted: bool, ammo: Option<u32>, enlist: impl FnOnce(&mut sim::Sim) -> Option<Squad>) -> Option<Squad> {
    for slot in (0..sim.players.len()).filter(|&s| s != me) {
        sim.remove_player(slot);
    }
    sim.restart_scene(seed);
    deal_player(sim, assets.as_deref_mut(), me, kits, ammo);
    let mut squad = enlist(sim);
    deal_team(sim, assets, me, &mut squad, plan, kits, inserted);
    sim.count_alone();
    squad
}

/// The plan's kit for the player in the hand, and the grenades and items among their equipment
/// (`deal::player`). `assets` is none where nothing is drawn. `ammo` is a scripted short magazine.
fn deal_player(sim: &mut sim::Sim, assets: Option<&mut Assets>, me: usize, plan: Option<&rogue_reborn::plan::Start>, ammo: Option<u32>) {
    rogue_reborn::deal::player(sim, assets.map(|a| a as &mut dyn rogue_reborn::deal::Loads), me, plan, ammo);
}

/// What the team carries and wears, and what it is called, once it is enlisted (`deal::team`)
fn deal_team(sim: &mut sim::Sim, assets: Option<&mut Assets>, me: usize, squad: &mut Option<Squad>, plan: Option<&rogue_reborn::plan::Start>, kits: Option<&rogue_reborn::plan::Start>, inserted: bool) {
    rogue_reborn::deal::team(sim, assets.map(|a| a as &mut dyn rogue_reborn::deal::Loads), me, squad, plan, kits, inserted);
}

/// What is said when a level cannot be read: a player with no game yet is told how to name it
fn no_map_says(map: &std::path::Path, why: &str, has_game: bool) -> String {
    match has_game {
        true => format!("The level {} could not be read: {why}", map.display()),
        false => "No game found: copy the game's data folder here, or pass --game-dir with the game's install folder (rrlaunch: OPTIONS, LIBRARY).".to_string(),
    }
}

fn no_map(map: &std::path::Path, why: &anyhow::Error) -> ! {
    let says = no_map_says(map, &format!("{why:#}"), rogue_reborn::gamedata::is_install(&rogue_reborn::gamedata::root_or_here()));
    eprintln!("{says}");
    rogue_reborn::crashlog::note(&says);
    std::process::exit(2);
}

/// The words that give a server the host's difficulty and his own settings of the rules
pub fn host_rules(args: &Args) -> Vec<String> {
    // The host's difficulty, which the server sends every player with the game
    let difficulty = match args.difficulty {
        mission::Difficulty::Easy => "easy",
        mission::Difficulty::Medium => "medium",
        mission::Difficulty::Hard => "hard",
    };
    let mut out = vec!["--difficulty".to_string(), difficulty.to_string()];
    // The host's own climb, lean walk and smoke cloud settings, read before its config is
    // run: the server's game, and every player's copy of it, follows them
    let config = args.config_path();
    out.extend(host_additions(|name| rogue_reborn::config::saved_value(&config, name), &args.exec).into_iter().map(String::from));
    if let Some(speed) = host_fall_speed(|name| rogue_reborn::config::saved_value(&config, name), &args.exec) {
        out.extend(["--death-fall-speed".to_string(), speed.to_string()]);
    }
    if args.couch && args.backup != rogue_reborn::net::seats::Backup::None {
        out.extend(["--backup".to_string(), args.backup.word().to_string()]);
        out.extend(team_words(|name| rogue_reborn::config::saved_value(&config, name), &args.exec));
    }
    out
}

/// The commander's settings of his teams, for a server that runs them
fn team_words(saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> Vec<String> {
    let names = rogue_reborn::sim::squad::TeamSettings::NAMES.into_iter().chain(["team_size"]);
    names.filter_map(|name| Some((name, host_value(name, &saved, exec)?))).flat_map(|(name, v)| ["--team-setting".to_string(), format!("{name}={v}")]).collect()
}

/// par+: rainbow_ai
/// The squad of a game played alone as it begins: its Elite teams wait for the player before they
/// fire
fn starting_squad(nav: Option<Navigation>) -> Squad {
    let mut squad = Squad::new(nav);
    squad.hold_for_players();
    squad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosting_asks_the_server_for_a_hunt_or_a_team_game() {
        let words = |w: &[&str]| hosted_game(&crate::args::parse(w.iter().map(|w| w.to_string())), 99).join(" ");
        assert_eq!(words(&["--host", "--hunt", "rm05_tht", "--terrorists", "12"]), "--hunt 12 --mission rm05_tht --seed 99");
        assert_eq!(words(&["--host", "--hunt", "rm05_tht", "--seed", "3"]), "--hunt 30 --mission rm05_tht --seed 3");
        assert_eq!(words(&["--host", "--level", "arena"]), "--teams --rounds --level arena");
    }

    #[test]
    fn a_couchs_server_is_told_who_comes_along_and_how_they_think() {
        let saved = |name: &str| [("rainbow_ai", "elite"), ("team_size", "6"), ("hud_scale", "2")].iter().find(|s| s.0 == name).map(|s| s.1.to_string());
        let words = team_words(saved, &["team_walk_through 0".to_string()]);
        assert_eq!(words.join(" "), "--team-setting rainbow_ai=elite --team-setting team_walk_through=0 --team-setting team_size=6");
        let args = crate::args::parse(["--couch", "--backup", "partner"].iter().map(|w| w.to_string()));
        assert_eq!(args.backup, rogue_reborn::net::seats::Backup::Partner);
    }

    // What a shot did to a mission's object is in the recording's checksum, so its replay has the objects too
    #[test]
    fn a_replay_has_the_missions_objects_when_its_recording_could_destroy_them() {
        assert!(has_mission_objects(false, None), "played alone");
        assert!(!has_mission_objects(true, None), "a joined game");
        assert!(has_mission_objects(false, Some(true)));
        assert!(!has_mission_objects(false, Some(false)), "an older recording plays as it always has");
    }

    #[test]
    fn a_later_hunt_that_keeps_no_terrorist_is_refused() {
        assert_eq!(kept_terrorists((vec![1, 2], vec![1, 2]), false, true, 0), Ok((vec![1, 2], vec![1, 2])));
        assert_eq!(kept_terrorists((vec![1, 2], vec![1, 2]), true, true, 0), Err("No terrorist could be placed on this level.".to_string()));
        assert_eq!(kept_terrorists((vec![1, 2], vec![1, 2]), true, false, 0), Ok((Vec::<i32>::new(), Vec::<i32>::new())));
    }

    #[test]
    fn the_team_size_is_read_before_the_game_from_exec_then_the_saved_settings() {
        let saved = |name: &str| (name == "team_size").then(|| "5".to_string());
        let none = |_: &str| None;
        assert_eq!(team_size_value(&saved, &[]), "5");
        assert_eq!(team_size_value(&saved, &["team_size 6".to_string()]), "6");
        assert_eq!(team_size_value(&none, &[]), "");
        assert_eq!(rogue_reborn::plan::size_of_setting(&team_size_value(&none, &[])), rogue_reborn::plan::TEAM_SIZE);
    }

    // A live game alone starts its terrorists by the live rules (a card's `rules_off` turning one
    // off), which is what `TerroristStarts::live`, the lab's, says. Needs no game data.
    #[test]
    fn a_live_game_starts_its_terrorists_by_the_rules_the_lab_does() {
        for difficulty in [mission::Difficulty::Easy, mission::Difficulty::Medium, mission::Difficulty::Hard] {
            let none = mission::HuntOptions::default();
            assert_eq!(terrorist_starts_of(None, false, &[], difficulty, none, None, hunt_roe_of(None, None, false, &[]), false), sim::characters::TerroristStarts::live(difficulty, &[]));
            // A game played alone and a server's both start them in file; a recording made without the rule does not
            assert!(terrorist_starts_of(None, true, &[], difficulty, none, None, false, false).file_starts);
            assert!(terrorist_starts_of(None, false, &[], difficulty, none, None, false, false).file_starts);
            let off = vec!["difficulty_skills".to_string(), "zone_box".to_string(), "hunt_roe".to_string()];
            assert_eq!(terrorist_starts_of(None, false, &off, difficulty, none, None, hunt_roe_of(None, None, false, &off), false), sim::characters::TerroristStarts::live(difficulty, &off));
        }
        assert!(sim::characters::TerroristStarts::live(mission::Difficulty::Hard, &[]).scaled_skills, "the live rules scale the skills");
    }

    // A hunt's fire teams start as the file's own rule says, else as the setting does, and never in a server's game.
    // Needs no game data.
    #[test]
    fn a_hunts_fire_teams_follow_the_file_the_setting_and_never_a_server() {
        let none = mission::HuntOptions::default();
        let of = |recorded: Option<&recording::Header>, served, off: &[String], set| terrorist_starts_of(recorded, served, off, mission::Difficulty::Medium, none, None, false, set).hunt_teams;
        assert_eq!([of(None, false, &[], false), of(None, false, &[], true)], [false, true]);
        assert!(!of(None, true, &[], true), "a server's game");
        assert!(!of(None, false, &["hunt_teams".to_string()], true), "a card turns it off");
        let hidden = |served, off: &[String], set| terrorist_starts_of(None, served, off, mission::Difficulty::Medium, none, None, false, set).hunt_hidden;
        assert_eq!([hidden(false, &[], true), hidden(false, &[], false), hidden(true, &[], true), hidden(false, &["hunt_hidden".to_string()], true)], [true, false, false, false]);
    }

    // Whoever plays, the player alone, with AI teammates or watching them, the same seed starts the same hunt
    #[test]
    fn the_player_his_teammates_and_a_watcher_meet_the_same_fire_teams() {
        let starts = |extra: &[&str]| {
            let extra: Vec<String> = extra.iter().map(|w| w.to_string()).collect();
            let (_, game, _) = cl01_hunt(&extra, |a| a.hunt_teams = Some(true))?;
            Some(game.sim.npcs.iter().map(|n| (n.name.clone(), n.pos, n.yaw, n.fire_team)).collect::<Vec<_>>())
        };
        let Some(alone) = starts(&["--team", "1"]) else { return eprintln!("skipping: no game data") };
        assert_eq!(alone.len(), 12);
        assert!(alone.iter().all(|n| n.3.is_some()), "{alone:?}");
        assert_eq!(Some(&alone), starts(&[]).as_ref(), "with AI teammates");
        assert_eq!(Some(&alone), starts(&["--observe"]).as_ref(), "watched");
    }

    // `rrlab campaign` starts a mission's terrorists as a live game alone does, at the difficulty
    // it is played at: the same characters where they start, with the same minds. Needs the game's data.
    #[test]
    fn the_lab_starts_a_missions_terrorists_as_a_live_game_does() {
        use rogue_reborn::score;
        if !Path::new("data/mission").is_dir() || !Path::new("data/character").is_dir() {
            eprintln!("SKIPPED: no game data in data/mission and data/character");
            return;
        }
        let mut seen = Vec::new();
        for difficulty in [mission::Difficulty::Easy, mission::Difficulty::Hard] {
            let file = mission::find(Path::new("tm01"), difficulty).expect("tm01's file");
            let m = score::Mission { label: "tm01".into(), file: file.clone() };
            let game = score::live_mission_game(&m, 1, score::Ai::Original, score::elite_switches("", false).unwrap(), difficulty).unwrap();
            // The live game's: its starts for a game alone, nothing recorded or served
            let starts = terrorist_starts_of(None, false, &[], difficulty, mission::HuntOptions::default(), None, hunt_roe_of(None, None, false, &[]), false);
            let map = mission::map_of(&file).expect("tm01's level");
            let setup = Setup { map: map.display().to_string(), model: "data/character/team_hrt/blue_M_a.CRP".into(), mission: Some(file.display().to_string()), seed: score::mix_seed(1), ..score::rules() };
            let live = rogue_reborn::net::setup::build_sim_placing(&setup, |path, level, world, c| Ok(sim::characters::start_terrorists(path, level, setup.seed, &starts, Vec::new, world, c)?.0)).unwrap();
            // Who stands where, and how alert and skilled each terrorist is (what the difficulty and the
            // live rules change)
            let of = |npcs: &[Npc]| npcs.iter().map(|n| format!("{} {:?} {} {} {:?}", n.name, n.pos, n.floor, n.yaw,
                n.mind.as_ref().map(|m| (m.alertness, m.skill, m.self_control, m.sight, m.team)))).collect::<Vec<_>>();
            assert!(!live.npcs.is_empty());
            assert_eq!(of(&game.sim.npcs), of(&live.npcs), "{difficulty:?}");
            seen.push(of(&live.npcs));
        }
        // What is compared shows the difficulty: a lab at one difficulty for both would differ
        assert_ne!(seen[0], seen[1], "Easy and Hard start their terrorists alike");
    }

    /// What each operative carries and is called, by slot
    fn carried(sim: &sim::Sim, squad: &Option<Squad>, me: usize) -> Vec<String> {
        let slots: Vec<usize> = std::iter::once(me).chain(squad.iter().flat_map(|q| q.members()).map(|m| m.slot)).collect();
        slots.into_iter().map(|s| {
            let p = &sim.players[s];
            format!("{s}: {:?} ammo {} reserve {} grenades {} items {:?} name {:?} armor {:?}", p.arms.weapon().map(|w| w.model.clone()), p.ammo, p.reserve, p.grenades_left, sim.gadgets.loadout_of(s), squad.as_ref().map(|q| q.name_of(s)), p.armor)
        }).collect()
    }

    #[test]
    fn a_game_played_alone_begins_with_the_team_waiting_for_the_player() {
        assert!(starting_squad(None).waits_for_players());
    }

    #[test]
    fn the_member_page_gives_no_kit_line_to_one_lent_by_another_team() {
        let map = Path::new("data/map/rm05/rm05.map");
        if !map.exists() || !Path::new("data/actor").exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let mut plan = mission::insertion(map, mission::Difficulty::Medium, rogue_reborn::plan::StartRule::Before).expect("rm05 has a plan");
        let level = std::rc::Rc::new(rogue_reborn::map::read(map).expect("the level loads"));
        let world = rogue_reborn::collision::CollisionWorld::from_map(&level, rogue_reborn::collision::Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
        let me = sim.add_player(plan.own_spot(|_| None)).unwrap();
        let spots: Vec<[f32; 3]> = plan.spots(|_| None).into_iter().enumerate().filter(|(k, _)| *k != plan.place).map(|(_, p)| p).collect();
        // The player's team cut to him and one mate, so that the others fill it
        let me_look = plan.looks[plan.place].clone();
        let mate = plan.looks.iter().enumerate().find(|(k, _)| *k != plan.place).expect("a mate").1.clone();
        plan.looks = vec![me_look.clone(), mate.clone()];
        plan.place = 0;
        plan.mates.truncate(1);
        assert!(!plan.other_looks.is_empty(), "rm05's plan has other teams");
        let wanted = plan.crew(rogue_reborn::plan::TEAM_SIZE).len();
        let mut squad = Squad::new(None);
        squad.enlist_at(&mut sim, me, &spots, wanted);
        let mut squad = Some(squad);
        // The campaign's roster has the mate tired, and not the player's man
        sim.tired_men = vec![mate.actor.to_ascii_uppercase()];
        deal_team(&mut sim, None, me, &mut squad, Some(&plan), Some(&plan), true);
        let sq = squad.as_ref().unwrap();
        assert!(sim.players[sq.members()[0].slot].fatigued && !sim.players[me].fatigued);
        assert_eq!(sq.card_of(me).expect("the player's card").kit, me_look.kit);
        let members: Vec<usize> = sq.members().iter().map(|m| m.slot).collect();
        assert!(members.len() >= 2, "{members:?}");
        assert_eq!(sq.card_of(members[0]).expect("the mate's card").kit, mate.kit);
        assert!(!mate.kit.is_empty());
        for &slot in &members[1..] {
            let card = sq.card_of(slot).expect("a card for one lent by another team");
            assert!(!card.name.is_empty() && card.kit.is_empty(), "{card:?}");
        }
    }

    // The plan the planning pages write is the one the game deals from: the player gets the kit
    // the written plan holds, which is the kit of the plan it was loaded from
    #[test]
    fn the_player_is_dealt_the_kit_of_the_written_plan() {
        let map = Path::new("data/map/rm05/rm05.map");
        if !map.exists() || !Path::new("data/actor").exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let rule = rogue_reborn::plan::StartRule::Before;
        let file = mission::find(map, mission::Difficulty::Medium).expect("rm05's mission");
        let source = mission::default_plan(&file).expect("rm05 names a plan");
        let plan = rogue_reborn::plan::read(&source).expect("the plan reads");
        let written = std::env::temp_dir().join(format!("rr-written-{}.pln", std::process::id()));
        rogue_reborn::plan::write::save(&plan, &written).unwrap();
        let from_default = mission::insertion(map, mission::Difficulty::Medium, rule).expect("rm05 has a plan");
        let from_written = mission::insertion_from(&written, rule).expect("the written plan has a start");
        let _ = std::fs::remove_file(&written);
        assert_eq!((&from_default.kits, &from_default.gear, &from_default.looks), (&from_written.kits, &from_written.gear, &from_written.looks));
        let dealt = |start: &rogue_reborn::plan::Start| {
            let level = std::rc::Rc::new(rogue_reborn::map::read(map).expect("the level loads"));
            let world = rogue_reborn::collision::CollisionWorld::from_map(&level, rogue_reborn::collision::Params::default());
            let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
            let me = sim.add_player(start.own_spot(|_| None)).unwrap();
            deal_player(&mut sim, None, me, Some(start), None);
            carried(&sim, &None, me)
        };
        let kit = dealt(&from_written);
        assert!(kit[0].contains("Some("), "the player carries a gun: {kit:?}");
        assert_eq!(kit, dealt(&from_default));
    }

    // Alone with no team (Lone Wolf), the player's Stealth and Self-control are his actor's, as a
    // team's would tell the sim
    #[test]
    fn a_player_with_no_team_rolls_and_fears_by_his_own_actor() {
        let map = Path::new("data/map/rm05/rm05.map");
        if !map.exists() || !Path::new("data/actor").exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let plan = mission::insertion(map, mission::Difficulty::Medium, rogue_reborn::plan::StartRule::Before).expect("rm05 has a plan");
        let level = std::rc::Rc::new(rogue_reborn::map::read(map).expect("the level loads"));
        let world = rogue_reborn::collision::CollisionWorld::from_map(&level, rogue_reborn::collision::Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
        let me = sim.add_player(plan.own_spot(|_| None)).unwrap();
        let actor = rogue_reborn::util::find_named(Path::new("data/actor"), &plan.looks[plan.place].actor).and_then(|a| rogue_reborn::actor::read(&a).ok()).expect("the player's actor");
        let mut squad = None;
        deal_team(&mut sim, None, me, &mut squad, Some(&plan), Some(&plan), true);
        let o = sim.players[me].operative.expect("the player's stats");
        assert_eq!((o.stealth, o.self_control, o.alert), (actor.stealth, actor.self_control, None));
        // A restarted scene gives them again
        let restarted = redeal(&mut sim, None, me, 3, Some(&plan), Some(&plan), true, None, |_| None);
        assert!(restarted.is_none());
        assert_eq!(sim.players[me].operative, Some(o));
    }

    #[test]
    fn a_restarted_player_and_team_carry_what_a_fresh_start_gives_them() {
        let map = Path::new("data/map/rm05/rm05.map");
        if !map.exists() || !Path::new("data/kit").exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let plan = mission::insertion(map, mission::Difficulty::Medium, rogue_reborn::plan::StartRule::Before).expect("rm05 has a plan");
        assert!(!plan.kits.is_empty(), "the plan gives kits");
        let level = std::rc::Rc::new(rogue_reborn::map::read(map).expect("the level loads"));
        let world = rogue_reborn::collision::CollisionWorld::from_map(&level, rogue_reborn::collision::Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
        let me = sim.add_player(plan.own_spot(|_| None)).unwrap();
        let wanted = plan.crew(rogue_reborn::plan::TEAM_SIZE).len();
        let enlist = |sim: &mut sim::Sim| {
            let mut squad = Squad::new(None);
            let spots: Vec<[f32; 3]> = plan.spots(|_| None).into_iter().enumerate().filter(|(k, _)| *k != plan.place).map(|(_, p)| p).collect();
            squad.enlist_at(sim, me, &spots, wanted);
            Some(squad)
        };
        // A game's start: the player's kit, the start marked, the team enlisted and dealt
        deal_player(&mut sim, None, me, Some(&plan), None);
        sim.mark_start();
        let mut squad = enlist(&mut sim);
        deal_team(&mut sim, None, me, &mut squad, Some(&plan), Some(&plan), true);
        let fresh = carried(&sim, &squad, me);
        assert!(fresh[0].contains("Some("), "the plan armed the player: {fresh:?}");
        // Each wears the armor of his kit, as the plan gives it
        let worn = |k: usize| rogue_reborn::equipment::read_armor(Path::new("data/kit"), &plan.gear[k]).unwrap_or_default();
        assert_eq!(sim.players[me].armor, worn(plan.place));
        assert!((0..plan.gear.len()).any(|k| worn(k) != rogue_reborn::gfcm::BodyArmor::LIGHT), "rm05's plan puts some in armor");
        // A scene played: guns emptied, the player's kit lost, his armor off
        sim.players[me].ammo = 0;
        sim.players[me].armor = rogue_reborn::gfcm::BodyArmor::LIGHT;
        sim.players[me].arms = Default::default();
        sim.players[me].grenades_left = 0;
        let restarted = redeal(&mut sim, None, me, 3, Some(&plan), Some(&plan), true, None, enlist);
        assert_eq!(carried(&sim, &restarted, me), fresh);
    }

    #[test]
    fn a_restarted_scene_starts_the_score_and_the_results_over() {
        let level = Rc::new(demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
        let me = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        sim.mark_start();
        let enlist = |sim: &mut sim::Sim| {
            sim.add_player([100.0, 0.0, -350.0]).expect("room for a teammate");
            None
        };
        // A game's start alone: the team enlisted, then what they do counts
        let _ = enlist(&mut sim);
        sim.count_alone();
        // The last scene: the player killed twice and fell once, and it was counted
        sim.players[me].kills = 2;
        sim.players[me].deaths = 1;
        sim.round[0].stats = sim::RoundStats { kills: 2, fired: 9, hits: 3, taken: 1 };
        let _ = redeal(&mut sim, None, me, 3, None, None, false, None, enlist);
        assert_eq!((sim.players[me].kills, sim.players[me].deaths), (0, 0), "the score starts over, as a fresh load has it");
        assert!(sim.counting, "what the new scene's operatives do counts for its results");
        assert_eq!(sim.stats_of(me), sim::RoundStats::default());
        let active: Vec<usize> = (0..sim.players.len()).filter(|&s| sim.players[s].active).collect();
        assert_eq!(sim.round.iter().map(|p| p.who.slot).collect::<Vec<_>>(), active, "the team enlisted again plays the results");
    }

    #[test]
    fn a_hunt_recorded_at_twenty_plays_back_at_twenty_with_no_flag() {
        let header = |terrorists: Option<u32>| recording::Header {
            build: "x".into(), map: "data/map/bt02/bt02.map".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: Some("data/mission/BT02_THT.tht".into()), god: false,
            difficulty: rogue_reborn::mission::Difficulty::Medium, rules: recording::Rules::default(), terrorists,
            hunt: mission::HuntOptions::default(),
        };
        // Recorded from the menu at its 20: the file keeps 20, and playing it back with no
        // --terrorists places 20 again
        let rec = recording::Recording { version: recording::VERSION, header: header(Some(20)), inputs: Vec::new(), checks: Vec::new(), radio: None };
        let back = recording::Recording::from_bytes(&rec.to_bytes()).unwrap();
        let mut args = crate::args::parse(["--play", "x.rrd"].into_iter().map(String::from));
        assert_eq!(args.terrorists, None);
        set_up_as_recorded(&mut args, &back.header);
        assert_eq!(args.terrorists, Some(20));
        // Recorded with no count asked for: the default, then as now
        set_up_as_recorded(&mut args, &header(None));
        assert_eq!(args.terrorists, None);
        // Our hunt settings as they were played, whatever the player's are now
        let on = mission::HuntOptions { safe_metres: 20, uncapped: true };
        set_up_as_recorded(&mut args, &recording::Recording { version: recording::VERSION, header: recording::Header { hunt: on, ..header(Some(60)) }, inputs: Vec::new(), checks: Vec::new(), radio: None }.header);
        let saved_off = |_: &str| Some("0".to_string());
        assert_eq!((hunt_options(&args, saved_off, &[]), args.terrorists), (on, Some(60)));
        set_up_as_recorded(&mut args, &header(Some(20)));
        let saved_on = |n: &str| Some(if n == "hunt_uncapped" { "1" } else { "30" }.to_string());
        assert_eq!(hunt_options(&args, saved_on, &[]), mission::HuntOptions::default());
    }

    // A later level's hunt is drawn round its mission's insertion zone, so a replay reads the mission the record names
    #[test]
    fn a_later_recording_never_opens_an_unmarked_mission_field() {
        let header = |later: bool, mission: &str| recording::Header {
            build: "x".into(), map: String::new(), later: later.then(|| rogue_reborn::level::LevelSource { game: "Ghost Recon".into(), mods: Vec::new(), map: "m.map".into() }),
            npcs: u32::MAX, cap_counts_player: false, own_spawn: None, camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None, actor: None, mission: Some(mission.to_string()), god: false,
            difficulty: rogue_reborn::mission::Difficulty::Medium, rules: recording::Rules::default(), terrorists: None, hunt: mission::HuntOptions::default(),
        };
        let marked = format!("{}Mods/a.mis", mission::LATER_HUNT);
        assert_eq!(recorded_mission_file(&header(true, "/etc/passwd")), None);
        assert_eq!(recorded_mission_file(&header(true, &marked)), None);
        assert_eq!(recorded_mission_file(&header(false, "data/mission/a.tht")), Some(PathBuf::from("data/mission/a.tht")));
        assert_eq!(recorded_mission_file(&header(false, &marked)), Some(PathBuf::from(&marked)));
    }

    #[test]
    fn a_replay_of_a_later_hunt_takes_the_mission_its_zone_is_read_from() {
        let mark = |mission: Option<&str>| {
            let mut args = crate::args::parse(std::iter::empty());
            let h = recording::Header {
                build: "x".into(), map: String::new(), later: Some(rogue_reborn::level::LevelSource { game: "Ghost Recon".into(), mods: Vec::new(), map: "m.map".into() }),
                npcs: u32::MAX, cap_counts_player: false, own_spawn: None, camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
                speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None, actor: None, mission: mission.map(str::to_string), god: false,
                difficulty: rogue_reborn::mission::Difficulty::Medium, rules: recording::Rules::default(), terrorists: None, hunt: mission::HuntOptions::default(),
            };
            set_up_as_recorded(&mut args, &h);
            (args.later_hunt, args.later_mission)
        };
        let recorded = format!("{}Mods/a.mis", mission::LATER_HUNT);
        assert_eq!(mark(Some(&recorded)), (true, Some(PathBuf::from("Mods/a.mis"))));
        assert_eq!(mark(None), (false, None));
    }

    #[test]
    fn the_hunt_settings_come_from_the_flags_then_the_settings_and_are_off_by_default() {
        let args = crate::args::parse(std::iter::empty::<String>());
        assert_eq!(hunt_options(&args, |_: &str| None, &[]), mission::HuntOptions::default());
        // Saved, and a later --exec line wins over the saved setting
        let saved = |n: &str| Some(if n == "hunt_uncapped" { "1" } else { "20" }.to_string());
        assert_eq!(hunt_options(&args, saved, &[]), mission::HuntOptions { safe_metres: 20, uncapped: true });
        let exec = ["hunt_safe_distance \"10\"".to_string(), "hunt_uncapped 0".to_string()];
        assert_eq!(hunt_options(&args, saved, &exec), mission::HuntOptions { safe_metres: 10, uncapped: false });
        // The flags win over both
        let flags = crate::args::parse(["--hunt-safe-distance", "30", "--hunt-uncapped"].into_iter().map(String::from));
        assert_eq!(hunt_options(&flags, |_: &str| Some("0".to_string()), &exec), mission::HuntOptions { safe_metres: 30, uncapped: true });
        // Nonsense is off
        assert_eq!(hunt_options(&args, |_: &str| Some("far".to_string()), &[]), mission::HuntOptions::default());
    }

    #[test]
    fn a_hosted_game_has_the_hosts_additions_and_no_others() {
        // (the men kept out of walls are on by default and have a test of their own)
        fn host_additions(saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> Vec<&'static str> {
            super::host_additions(saved, exec).into_iter().filter(|f| *f != "--body-clearance" && *f != "--modern-handling").collect()
        }
        let none = |_: &str| None;
        assert!(host_additions(none, &[]).is_empty());
        // Saved on, or turned on by an --exec line; a later line wins over the saved setting
        let saved = |n: &str| (n == "lean_move" || n == "climb").then(|| "1".to_string());
        let exec = ["smoke_cloud 1".to_string(), "doors_stop_blasts 1".to_string(), "lean_move \"0\"".to_string()];
        // (the climb is no addition: the original's own ledge climb is on for everyone)
        assert_eq!(host_additions(saved, &exec), ["--smoke-cloud", "--doors-stop-blasts"]);
        assert_eq!(host_additions(none, &["footsteps_heard 1".to_string()]), ["--footsteps-heard"]);
        assert_eq!(host_additions(none, &["fluid_doors 1".to_string()]), ["--fluid-doors"]);
        // The terrorists by difficulty, only under the elite team
        let lines = |l: &[&str]| l.iter().map(|l| l.to_string()).collect::<Vec<_>>();
        for all in ["all", "1", "true"] {
            assert_eq!(host_additions(none, &lines(&["rainbow_ai elite", &format!("elite_balance {all}")])), ["--elite-balance"], "{all}");
        }
        for off in ["off", "0", "false"] {
            assert!(host_additions(none, &lines(&["rainbow_ai elite", &format!("elite_balance {off}")])).is_empty(), "{off}");
        }
        assert!(host_additions(none, &lines(&["elite_balance all"])).is_empty(), "not with the original AI");
        // Recruit only unless the host says otherwise
        assert_eq!(host_additions(none, &lines(&["rainbow_ai elite"])), ["--elite-balance-recruit"]);
        assert_eq!(host_additions(none, &lines(&["rainbow_ai elite", "elite_balance recruit"])), ["--elite-balance-recruit"]);
        assert!(host_additions(|n: &str| (n == "climb").then(|| "1".to_string()), &[]).is_empty());
    }

    #[test]
    fn a_hosted_game_keeps_men_out_of_walls_unless_the_host_turned_it_off() {
        let none = |_: &str| None;
        assert_eq!(host_additions(none, &[]), ["--body-clearance"]);
        assert_eq!(host_additions(|n: &str| (n == "body_clearance").then(|| "1".to_string()), &[]), ["--body-clearance"]);
        assert!(host_additions(|n: &str| (n == "body_clearance").then(|| "0".to_string()), &[]).is_empty());
        assert!(host_additions(none, &["body_clearance 0".to_string()]).is_empty());
    }

    #[test]
    fn a_hosted_game_has_the_hosts_handling() {
        // (the men kept out of walls are on by default and have a test of their own)
        fn host_additions(saved: impl Fn(&str) -> Option<String>, exec: &[String]) -> Vec<&'static str> {
            super::host_additions(saved, exec).into_iter().filter(|f| *f != "--body-clearance").collect()
        }
        let original = |n: &str| (n == "handling").then(|| "original".to_string());
        assert!(host_additions(original, &[]).is_empty());
        let modern = |n: &str| (n == "handling").then(|| "modern".to_string());
        assert_eq!(host_additions(modern, &[]), ["--modern-handling"]);
        // A later --exec line wins over the saved setting
        assert!(host_additions(modern, &["handling original".to_string()]).is_empty());
        assert_eq!(host_additions(original, &["handling \"modern\"".to_string()]), ["--modern-handling"]);
        // The elite team brings its own, as in a game played alone, unless that part of it is off
        assert!(host_additions(original, &["rainbow_ai elite".to_string()]).contains(&"--modern-handling"));
        assert!(!host_additions(original, &["rainbow_ai elite".to_string(), "elite_off handling".to_string()]).contains(&"--modern-handling"));
    }

    #[test]
    fn a_hosted_game_has_the_hosts_fall_speed() {
        let none = |_: &str| None;
        assert_eq!(host_fall_speed(none, &[]), None);
        let saved = |n: &str| (n == "death_fall_speed").then(|| "2".to_string());
        assert_eq!(host_fall_speed(saved, &[]), Some("2"));
        // A later --exec line wins over the saved setting; 1 is the server's own default
        assert_eq!(host_fall_speed(saved, &["death_fall_speed \"1.5\"".to_string()]), Some("1.5"));
        assert_eq!(host_fall_speed(saved, &["death_fall_speed 1".to_string()]), None);
        assert_eq!(host_fall_speed(|_: &str| Some("7".to_string()), &[]), None);
    }

    #[test]
    fn a_test_run_restart_says_where_it_goes_on() {
        let words = ["--testrun", "--testrun-at", "a/b@0", "--god"].map(std::ffi::OsString::from).to_vec();
        assert_eq!(resume_args(words, "a/c@1"), ["--testrun", "--god", "--testrun-at", "a/c@1"]);
        assert_eq!(resume_args(Vec::new(), "x@0"), ["--testrun-at", "x@0"]);
    }

    #[test]
    fn a_restart_of_a_launcher_game_starts_with_its_plan_again() {
        // The launcher starts a game with its squad's plan file and --exit-after
        let words = ["--mission", "RM06_THT", "--difficulty", "medium", "--plan", "/data/launch-plans/squad-rm06_tht.1-1.pln", "--exit-after", "--exec", "god 1"];
        let args = crate::args::parse(words.iter().map(|w| w.to_string()));
        let again = restart_words(words.map(std::ffi::OsString::from).into_iter(), &args.once, None);
        let restarted = crate::args::parse(again.iter().map(|w| w.to_string_lossy().to_string()));
        assert_eq!(restarted.plan, args.plan, "the same plan file");
        assert!(restarted.exit_after);
    }

    #[test]
    fn a_plan_file_the_game_cannot_read_stops_it_with_a_message() {
        let dir = tempfile::tempdir().unwrap();
        let with = |path: &std::path::Path| crate::args::parse(["--mission", "RM06_THT", "--plan", &path.to_string_lossy()].iter().map(|w| w.to_string()));
        // Missing: the game says so, naming the file, and does not start a squad it was not given
        let gone = dir.path().join("squad-rm06_tht.1-1.pln");
        let said = plan_problem(&with(&gone)).expect("a missing plan is a problem");
        assert!(said.contains("squad-rm06_tht.1-1.pln") && said.contains("plan"), "{said}");
        // Unreadable as a plan: the same
        std::fs::write(&gone, "not a plan").unwrap();
        assert!(plan_problem(&with(&gone)).is_some());
        // A plan that reads is no problem, nor a game with no plan named
        std::fs::write(&gone, "cl01.map\ncl01\nCL01.MIS\n0\n\"CL01.MIS\"\n\n2\n\n0\n1\n100 50 200 0\n\n1\n1\n1 2 3 0\n").unwrap();
        assert!(rogue_reborn::plan::read(&gone).is_ok(), "the test's plan reads");
        assert_eq!(plan_problem(&with(&gone)), None);
        assert_eq!(plan_problem(&crate::args::parse(["--mission", "RM06_THT"].iter().map(|w| w.to_string()))), None);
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

    use rogue_reborn::plan::StartRule;

    /// The embassy's plan (the campaign's first mission's) started as a game played
    /// alone starts it under `rule`: the player at his place facing the start's way, as
    /// `start_game` puts him, and the plan's teams placed by `place_plan`. None without the data.
    fn embassy_started(rule: StartRule) -> Option<(sim::Sim, Squad, usize, rogue_reborn::plan::Start)> {
        let map = Path::new("data/map/cl01/cl01.map");
        let plan = Path::new("data/plan/cl01_hrc.pln");
        if !map.exists() || !plan.exists() {
            return None;
        }
        let start = rogue_reborn::plan::read(plan).unwrap().start(rule).expect("a start for the player");
        let level = Rc::new(map::read(map).expect("the level loads"));
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = sim::Sim::new(level, world, config, None, Vec::new());
        let feet = Navigation::insertion_floor(&sim.world, &start, |p| sim.room_with_floor(p)).expect("a floor at the player's place");
        let me = sim.add_player(feet).unwrap();
        sim.players[me].look.0 = sim::quantize(start.yaw);
        let mut squad = Squad::new(None);
        place_plan(&mut squad, &mut sim, me, &start, start.mates.len(), true, true);
        Some((sim, squad, me, start))
    }

    fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// Every operative of every team stands where the start put him and faces its way (before the
    /// start in file, the player's teammates face it only once the squad first moves them, as
    /// before: `mates_facing` false)
    fn stands_as_started(sim: &sim::Sim, squad: &Squad, start: &rogue_reborn::plan::Start, mates_facing: bool) {
        assert_eq!(squad.teams().count(), start.teams.len());
        for (k, team) in squad.teams().enumerate() {
            let file = team.start_file.as_ref().unwrap_or_else(|| panic!("team {} has its start", team.team.number));
            let plan = start.teams.iter().find(|t| t.number == team.team.number).unwrap();
            assert_eq!(file.spots.len(), plan.members.len(), "team {}: every member placed", plan.number);
            assert_eq!(file.yaw, plan.yaw);
            for (i, &(slot, spot)) in file.spots.iter().enumerate() {
                let p = &sim.players[slot];
                assert!(flat(p.player.pos, spot) < 1.0 && (p.player.pos[1] - spot[1]).abs() < 1.0, "team {} slot {slot} at {:?}, not {spot:?}", plan.number, p.player.pos);
                if k == 0 && i > 0 && !mates_facing {
                    continue;
                }
                let off = (sim::dequantize(p.look.0) - file.yaw).rem_euclid(360.0);
                assert!(off.min(360.0 - off) < 0.1, "team {} slot {slot} faces {}, not {}", plan.number, sim::dequantize(p.look.0), file.yaw);
            }
        }
    }

    #[test]
    fn on_cl01_every_plan_team_stands_in_its_file_facing_plus_z() {
        let Some((sim, squad, me, start)) = embassy_started(StartRule::live(7)) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert_eq!(start.teams.len(), 4, "the embassy's four teams");
        let room_of = |p: [f32; 3]| sim.room_with_floor(p);
        for plan in &start.teams {
            // Every start of the embassy has heading 0: the file runs along -z and all face +z
            assert_eq!((plan.heading, plan.yaw), (0, 0.0), "team {}", plan.number);
            let spots = plan.spots(room_of);
            for (c, &member) in plan.file.iter().enumerate() {
                let want = [plan.at[0], plan.at[1], plan.at[2] - 80.0 * c as f32];
                assert!(flat(spots[member], want) < 0.01, "team {}: place {c} at {:?}, not {want:?}", plan.number, spots[member]);
            }
            // The embassy's teams list their leader first: he is on the point
            assert_eq!(plan.file[0], 0, "team {}", plan.number);
        }
        // Where the original puts the red and gold teams: the first on the point, the second 80
        // behind along -z
        let red = start.teams.iter().find(|t| t.number == 1).unwrap().spots(room_of);
        assert!(flat(red[0], [24200.3, 0.0, 30049.6]) < 0.1 && flat(red[1], [24200.3, 0.0, 29969.6]) < 0.1, "{red:?}");
        let gold = start.teams.iter().find(|t| t.number == 3).unwrap().spots(room_of);
        assert!(flat(gold[0], [23979.3, 0.0, 30031.8]) < 0.1 && flat(gold[1], [23979.3, 0.0, 29951.8]) < 0.1, "{gold:?}");
        // The player leads his team and stands on its point, facing +z, as the camera does
        assert_eq!(start.place, 0);
        assert!(flat(sim.players[me].player.pos, start.at) < 0.01);
        assert_eq!(start.yaw, 0.0);
        stands_as_started(&sim, &squad, &start, !start.file.is_empty());
        // The first tick sees every team so, which the cards' team_file lines read
        let (mut sim, mut squad) = (sim, squad);
        squad.tick(&mut sim, me, sim::Input::default());
        let facts = rogue_reborn::testrun_expect::Facts { files: rogue_reborn::live::start_files(&squad), ..Default::default() };
        let lines: Vec<_> = start.teams.iter().map(|t| rogue_reborn::testrun_expect::Expect::parse(&format!("team_file {}", t.number)).unwrap()).collect();
        let mut tracker = rogue_reborn::testrun_expect::Tracker::new(&lines);
        tracker.update(&facts);
        assert_eq!(tracker.summary(), "team_file 0=pass;team_file 1=pass;team_file 2=pass;team_file 3=pass");
    }

    #[test]
    fn with_the_rule_off_the_cl01_teams_start_side_by_side_as_before() {
        let Some((sim, squad, me, start)) = embassy_started(StartRule::Before) else {
            eprintln!("skipping: no game data");
            return;
        };
        let plan = rogue_reborn::plan::read(Path::new("data/plan/cl01_hrc.pln")).unwrap();
        for t in &start.teams {
            // The first place, side by side 70 apart across the way of the first move, in slot order
            let file = plan.teams.iter().find(|p| p.number == t.number).unwrap();
            let at = file.starts[0].0;
            let to = file.first_move().unwrap();
            let yaw = (at[0] - to[0]).atan2(to[2] - at[2]).to_degrees().rem_euclid(360.0);
            assert_eq!((t.at, t.yaw), (at, yaw));
            assert!(t.file.is_empty());
            let (sin, cos) = yaw.to_radians().sin_cos();
            let n = t.members.len();
            let spots = t.spots(|p| sim.room_with_floor(p));
            for (k, s) in spots.iter().enumerate() {
                let across = (k as f32 - (n - 1) as f32 / 2.0) * 70.0;
                assert!(flat(*s, [at[0] + cos * across, at[1], at[2] + sin * across]) < 0.01);
            }
        }
        assert!(flat(sim.players[me].player.pos, start.spots(|_| None)[start.place]) < 0.01);
        stands_as_started(&sim, &squad, &start, !start.file.is_empty());
        // Side by side is no file: every team_file line fails on the old start
        let (mut sim, mut squad) = (sim, squad);
        squad.tick(&mut sim, me, sim::Input::default());
        let facts = rogue_reborn::testrun_expect::Facts { files: rogue_reborn::live::start_files(&squad), ..Default::default() };
        assert_eq!(facts.files.len(), 4);
        let lines: Vec<_> = start.teams.iter().map(|t| rogue_reborn::testrun_expect::Expect::parse(&format!("team_file {}", t.number)).unwrap()).collect();
        let mut tracker = rogue_reborn::testrun_expect::Tracker::new(&lines);
        tracker.update(&facts);
        assert_eq!(tracker.summary(), "team_file 0=fail;team_file 1=fail;team_file 2=fail;team_file 3=fail");
    }

    /// Where a version 27 game lays the embassy hunt's team places out (`hunt_team_places`), to a
    /// tenth of a unit, and what a 20 m hunt then starts: pinned, so that a change to how teams
    /// start (the file's table, who stands on the point, the room test) fails here rather than
    /// making the hunts of version 27 recordings replay apart
    const EMBASSY_HUNT_PLACES: &[[i32; 3]] = &[[241858, 327406, 301854], [241858, 327406, 301054], [241858, 327406, 301854], [241858, 327406, 301054], [241943, 326927, 300431],
        [241943, 326927, 299631], [239440, 327106, 301767], [239440, 327106, 300967], [239223, 326927, 299926], [239223, 326927, 299126]];
    const EMBASSY_HUNT_STARTS: (usize, i64) = (20, 18453619);

    #[test]
    fn a_version_27_hunt_keeps_its_terrorists_from_the_team_places_pinned_here() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(file) = mission::named("cl01_tht", mission::Difficulty::Medium).filter(|_| map.exists()) else {
            eprintln!("skipping: no game data");
            return;
        };
        let start = mission::insertion_of(&file, StartRule::live(4)).expect("the hunt's plan");
        let level = map::read(map).unwrap();
        let world = CollisionWorld::from_map(&level, Params::default());
        let room_of = |p: [f32; 3]| sim::room_with_floor(&level, &world, p);
        let places = hunt_team_places(Some(&start), room_of);
        let tenths: Vec<[i32; 3]> = places.iter().map(|p| p.map(|c| (c * 10.0).round() as i32)).collect();
        println!("places {tenths:?}");
        let mut teams = mission::read(&file).unwrap();
        let hunt = mission::HuntOptions { safe_metres: 20, uncapped: false };
        let placed = mission::place_hunt_with(&mut teams, 20, &level, 4, &hunt, &places, mission::Spacing::Off, &[], None).unwrap();
        let sum: i64 = teams.iter().flat_map(|t| &t.starts).map(|(p, _)| p.iter().map(|c| (c * 10.0).round() as i64).sum::<i64>()).sum();
        println!("starts ({placed}, {sum})");
        assert_eq!(tenths, EMBASSY_HUNT_PLACES);
        assert_eq!((placed, sum), EMBASSY_HUNT_STARTS);
    }

    // The embassy hunt: no terrorist starts inside the insertion zone's grown box when its room is
    // the room of the area under the zone's centre or carries the mission's RoomFlags bit value 2;
    // with the rule off, some do.
    #[test]
    fn embassy_hunt_terrorists_keep_out_of_the_insertion_zones_grown_box() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(file) = mission::named("cl01_tht", mission::Difficulty::Medium).filter(|_| map.exists()) else {
            eprintln!("skipping: no game data");
            return;
        };
        let level = map::read(map).unwrap();
        let sht = rogue_reborn::sht::read(map, level.portals.portals.len()).unwrap();
        let zones = mission::layout(&file).insertions;
        let flags = mission::room_flags(&file);
        assert_eq!(zones.len(), 1);
        let centre = zones[0].center();
        let (zone_room, _) = sht.area_at(centre).expect("an area under the zone's centre");
        assert_eq!(sht.rooms[zone_room].number(), Some(1), "the yard is under the zone");
        assert!(flags[&1] & 2 != 0, "and the mission flags it");
        let grown = sim::rules::ZoneBox::grown(zones[0].min, zones[0].max, Some(zone_room));
        let room_of = |p: [f32; 3]| sht.rooms.iter().position(|r| r.areas.iter().any(|a| a.nodes.iter().any(|n| n.pos == p))).unwrap();
        let qualifies = |r: usize| r == zone_room || sht.rooms[r].number().and_then(|n| flags.get(&n)).is_some_and(|f| f & 2 != 0);
        let hunt = mission::HuntOptions::default();
        let in_box = |p: [f32; 3]| (0..3).all(|k| p[k] >= grown.min[k] && p[k] <= grown.max[k]);
        // The box holds 69 of the yard's 366 points and the draw picks a room first, so few seeds
        // start anyone there: seeds 1 to 10 are the ones reported, the rest make the rule meet it
        let (mut moved, mut inside_without) = (0, 0);
        for seed in 1..=300u64 {
            let place = |refused: Option<(&[mission::Zone], &std::collections::HashMap<u32, u32>)>| {
                let mut teams = mission::read(&file).unwrap();
                let placed = mission::place_hunt_with(&mut teams, 20, &level, seed, &hunt, &[], mission::Spacing::Off, &[], refused).unwrap();
                assert_eq!(placed, 20, "seed {seed}");
                teams.iter().flat_map(|t| t.starts.iter().map(|s| s.0)).collect::<Vec<_>>()
            };
            let with = place(Some((&zones, &flags)));
            let without = place(None);
            for p in &with {
                let r = room_of(*p);
                assert!(!(qualifies(r) && in_box(*p)), "seed {seed}: {p:?} in room {r} starts in the zone's box");
            }
            inside_without += without.iter().filter(|p| qualifies(room_of(**p)) && in_box(**p)).count();
            if seed <= 10 {
                moved += with.iter().zip(&without).filter(|(a, b)| a != b).count();
            }
        }
        println!("zone box: {moved} of 200 starts moved over seeds 1-10; {inside_without} starts of seeds 1-300 would have been in the box");
        assert!(inside_without > 0, "the box matters on this map");
    }

    // The embassy hunt: every terrorist faces straight away from the insertion zone's centre (to
    // the 256ths of a turn), and with the rule off they face as the draw gives them
    #[test]
    fn embassy_hunt_terrorists_face_away_from_the_insertion_zone() {
        let map = Path::new("data/map/cl01/cl01.map");
        let Some(file) = mission::named("cl01_tht", mission::Difficulty::Medium).filter(|_| map.exists()) else {
            eprintln!("skipping: no game data");
            return;
        };
        let level = map::read(map).unwrap();
        let zones = mission::layout(&file).insertions;
        assert_eq!(zones.len(), 1);
        let centre = [(zones[0].min[0] + zones[0].max[0]) / 2.0, (zones[0].min[2] + zones[0].max[2]) / 2.0];
        let hunt = mission::HuntOptions::default();
        let heads = |zones: &[mission::Zone]| {
            let mut teams = mission::read(&file).unwrap();
            let placed = mission::place_hunt_with(&mut teams, 20, &level, 4, &hunt, &[], mission::Spacing::Off, zones, None).unwrap();
            assert_eq!(placed, 20);
            teams.iter().flat_map(|t| t.starts.clone()).collect::<Vec<_>>()
        };
        let faced = heads(&zones);
        assert_eq!(faced.len(), 20);
        for (p, h) in &faced {
            let (vx, vz) = (p[0] - centre[0], p[2] - centre[1]);
            let len = (vx * vx + vz * vz).sqrt();
            let turn = *h * std::f32::consts::TAU / 256.0;
            let cos = (turn.sin() * vx + turn.cos() * vz) / len;
            assert!(cos.clamp(-1.0, 1.0).acos().to_degrees() < 1.5, "{p:?} faces {h}");
        }
        // Off, they face a random way
        let random = heads(&[]);
        assert!(random.iter().zip(&faced).any(|(a, b)| a.1 != b.1));
    }

    // Ours (spaced starts): a hunt's terrorists do not start on top of each other. The game's own
    // pick (a room, an area, a point) only refuses the very same point, and rm10's points lie about
    // 50 units apart, so pairs under 3 m are the rule there, not the exception: version 31 clumps.
    fn rm10_hunt_closest_pairs(spaced: bool) -> Option<(f32, Vec<Vec<[f32; 3]>>)> {
        hunt_closest_pairs("rm10", 20, if spaced { mission::Spacing::Fixed } else { mission::Spacing::Off })
    }

    fn hunt_closest_pairs(name: &str, count: usize, spacing: mission::Spacing) -> Option<(f32, Vec<Vec<[f32; 3]>>)> {
        let map_file = format!("data/map/{name}/{name}.map");
        let map = Path::new(&map_file);
        let file = mission::named(&format!("{name}_tht"), mission::Difficulty::Easy).filter(|_| map.exists())?;
        let level = map::read(map).unwrap();
        let hunt = mission::HuntOptions::default();
        let mut closest = f32::MAX;
        let mut all = Vec::new();
        for seed in 1..60u64 {
            let mut teams = mission::read(&file).unwrap();
            let placed = mission::place_hunt_with(&mut teams, count, &level, seed, &hunt, &[], spacing, &[], None).unwrap();
            assert_eq!(placed, count, "seed {seed}: the level has room for {count} terrorists");
            let at: Vec<[f32; 3]> = teams.iter().flat_map(|t| t.starts.iter().map(|s| s.0)).collect();
            for i in 0..at.len() {
                for j in 0..i {
                    closest = closest.min(((at[i][0] - at[j][0]).powi(2) + (at[i][1] - at[j][1]).powi(2) + (at[i][2] - at[j][2]).powi(2)).sqrt());
                }
            }
            all.push(at);
        }
        Some((closest, all))
    }

    #[test]
    fn spaced_starts_keep_no_two_hunt_terrorists_within_three_metres() {
        let Some((closest, _)) = rm10_hunt_closest_pairs(true) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert!(closest >= mission::HUNT_APART, "two terrorists started {closest} units apart");
    }

    #[test]
    fn the_original_draw_clumps_hunt_terrorists_as_recordings_before_version_32_replay_them() {
        let Some((closest, _)) = rm10_hunt_closest_pairs(false) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert!(closest < mission::HUNT_APART, "no clumping found ({closest}): the old rule is not reproduced");
    }

    // The gap a scaled hunt of `count` uses on `name`'s level for `seed`, and how many it started
    fn scaled_gap(name: &str, count: usize, seed: u64) -> Option<(f32, Vec<([f32; 3], f32)>, usize)> {
        let map_file = format!("data/map/{name}/{name}.map");
        let map = Path::new(&map_file);
        if !map.exists() {
            return None;
        }
        let level = map::read(map).unwrap();
        let graph = rogue_reborn::sht::read(map, level.portals.portals.len()).unwrap();
        let hunt = mission::HuntOptions { safe_metres: 0, uncapped: count > mission::HUNT_MENU_MOST };
        let rules = hunt.start_rules(&[]);
        let want = rogue_reborn::sim::rules::hunt_starts_with(&graph, count, &mut mission::hunt_rng(seed), &rules).len();
        let (starts, gap) = rogue_reborn::sim::rules::hunt_starts_scaled(&graph, count, &mut mission::hunt_rng(seed), &rules);
        println!("{name}: {count} terrorists, seed {seed}: {} started, gap {gap:.0} units", starts.len());
        Some((gap, starts, want))
    }

    #[test]
    fn the_scaled_gap_places_every_terrorist_on_real_maps() {
        for name in ["rm10", "rm01"] {
            for count in [10usize, 30, 120] {
                for seed in 1..6u64 {
                    let Some((gap, starts, want)) = scaled_gap(name, count, seed) else {
                        eprintln!("skipping: no game data");
                        return;
                    };
                    assert_eq!(starts.len(), want, "{name} {count} seed {seed}: no terrorist is dropped for spacing");
                    for i in 0..starts.len() {
                        for j in 0..i {
                            let d: f32 = (0..3).map(|k| (starts[i].0[k] - starts[j].0[k]).powi(2)).sum::<f32>().sqrt();
                            assert!(d >= gap - 0.01, "{name} {count} seed {seed}: {d} apart under the gap {gap}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_small_count_gets_a_wider_gap_than_a_big_one_and_the_same_seed_the_same_starts() {
        let (Some((few, a, _)), Some((many, _, _)), Some((again, b, _))) = (scaled_gap("rm10", 10, 3), scaled_gap("rm10", 120, 3), scaled_gap("rm10", 10, 3)) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert!(few > many, "10 terrorists got {few}, 120 got {many}");
        assert_eq!((few, a), (again, b));
    }

    #[test]
    fn a_version_32_file_keeps_the_fixed_gap_and_a_live_game_scales_it() {
        let header = |spaced_starts: bool, scaled_starts: bool| recording::Header {
            build: "x".into(), map: "m".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: None, god: false, difficulty: mission::Difficulty::Medium,
            rules: recording::Rules { spaced_starts, scaled_starts, ..recording::Rules::default() }, terrorists: None, hunt: mission::HuntOptions::default(),
        };
        let spacing = |h: Option<&recording::Header>, served: bool, off: &[String]| mission::Spacing::of(spaced_starts_of(h, served, off), scaled_starts_of(h, served, off));
        // A file of version 32 or 33 has the first and not the second: the fixed 3 m
        assert_eq!(spacing(Some(&header(true, false)), false, &[]), mission::Spacing::Fixed);
        assert_eq!(spacing(Some(&header(true, true)), false, &["scaled_starts".to_string()]), mission::Spacing::Scaled);
        assert_eq!(spacing(Some(&header(false, false)), false, &[]), mission::Spacing::Off);
        // Live, alone or on a server: the original's placement, without either rule
        assert_eq!(spacing(None, false, &[]), mission::Spacing::Off);
        assert_eq!(spacing(None, false, &["scaled_starts".to_string()]), mission::Spacing::Off);
        assert_eq!(spacing(None, true, &[]), mission::Spacing::Off);
    }

    #[test]
    fn the_same_seed_spaces_the_same_starts() {
        let (Some((_, a)), Some((_, b))) = (rm10_hunt_closest_pairs(true), rm10_hunt_closest_pairs(true)) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert_eq!(a, b);
    }

    #[test]
    fn spaced_starts_are_the_replays_own_and_off_in_new_games() {
        let header = |spaced_starts: bool| recording::Header {
            build: "x".into(), map: "m".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: None, god: false, difficulty: mission::Difficulty::Medium,
            rules: recording::Rules { spaced_starts, ..recording::Rules::default() }, terrorists: None, hunt: mission::HuntOptions::default(),
        };
        assert!(!spaced_starts_of(Some(&header(false)), false, &[]));
        assert!(spaced_starts_of(Some(&header(true)), false, &["spaced_starts".to_string()]));
        assert!(!spaced_starts_of(None, true, &[]));
        // New games start without it
        assert!(!spaced_starts_of(None, false, &[]));
    }

    #[test]
    fn the_start_rule_is_the_replays_own_off_on_a_server_and_live_alone() {
        let header = |plan_execution: bool| recording::Header {
            build: "x".into(), map: "m".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: None, god: false, difficulty: mission::Difficulty::Medium,
            rules: recording::Rules { plan_execution, ..recording::Rules::default() }, terrorists: None, hunt: mission::HuntOptions::default(),
        };
        // A file from before the rule (any of version 26 and older) replays as before, whatever is live
        assert_eq!(start_rule_of(Some(&header(false)), false, &[], 4), StartRule::Before);
        assert_eq!(start_rule_of(Some(&header(true)), false, &["plan_execution".to_string()], 4), StartRule::live(4));
        // A server's game never has it; alone it is on unless a card turns it off
        assert_eq!(start_rule_of(None, true, &[], 4), StartRule::Before);
        assert_eq!(start_rule_of(None, false, &[], 9), StartRule::live(9));
        assert_eq!(start_rule_of(None, false, &["plan_execution".to_string()], 9), StartRule::Before);
    }

    #[test]
    fn the_terrorists_skills_are_the_replays_own_off_on_a_server_and_live_alone() {
        let header = |difficulty_skills: bool| recording::Header {
            build: "x".into(), map: "m".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: None, god: false, difficulty: mission::Difficulty::Medium,
            rules: recording::Rules { difficulty_skills, ..recording::Rules::default() }, terrorists: None, hunt: mission::HuntOptions::default(),
        };
        let off = ["difficulty_skills".to_string()];
        assert!(!difficulty_skills_of(Some(&header(false)), false, &[]));
        assert!(difficulty_skills_of(Some(&header(true)), false, &off));
        assert!(!difficulty_skills_of(None, true, &[]));
        assert!(difficulty_skills_of(None, false, &[]));
        assert!(!difficulty_skills_of(None, false, &off));
    }

    /// The shipped cl01 hunt (12 terrorists, seed 4), started as the game starts one from its command line
    /// (`Session::start`, then `start_game`), with `extra` words; none without the game's data
    fn cl01_hunt(extra: &[String], before: impl FnOnce(&mut Args)) -> Option<(Session, Game, Args)> {
        mission::named("cl01_tht", mission::Difficulty::Medium)?;
        let words = ["--level", "cl01", "--mission", "cl01_tht", "--terrorists", "12", "--seed", "4", "--no-telemetry"];
        let mut args = crate::args::parse(words.iter().map(|w| w.to_string()).chain(extra.iter().cloned()));
        before(&mut args);
        let (mut session, world) = Session::start(&mut args)?;
        let game = session.start_game(&args, world);
        Some((session, game, args))
    }

    #[test]
    fn a_change_of_gamma_relights_the_level_as_a_fresh_start_with_it_would() {
        let Some((mut session, game, _)) = cl01_hunt(&[], |_| {}) else { return };
        let Some((fresh, _, _)) = cl01_hunt(&["--gamma".to_string(), "1.8".to_string()], |_| {}) else { return };
        let corners = |s: &Session| {
            let b = s.baked.as_ref().expect("lit");
            (b.colors.clone(), b.doors.clone(), b.objects.clone())
        };
        assert!(corners(&session) != corners(&fresh), "the two differ to begin with");
        let seen = game.sim.lights.clone().map(|l| (l.ambient, l));
        let start = std::time::Instant::now();
        assert!(session.relight(1.8));
        println!("relit in {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        assert!(corners(&session) == corners(&fresh), "every corner as a fresh start's");
        let (now, then) = (session.lighting.as_ref().unwrap(), fresh.lighting.as_ref().unwrap());
        assert_eq!(now.ambient, then.ambient);
        for slot in game.sim.players.iter().filter(|p| p.active) {
            let man = |l: &Lighting| crate::render::characters::man_light(l, &session.level, &game.sim, slot.player.pos);
            assert_eq!(man(now), man(then), "a man's light follows");
        }
        // What the AI's eyes go by is the simulation's own, which stays as the mission loaded it
        if let Some((ambient, lights)) = seen {
            assert!(std::rc::Rc::ptr_eq(&lights, game.sim.lights.as_ref().unwrap()));
            assert_eq!(lights.ambient, ambient);
        }
        assert!(session.relight(args_gamma_default()), "and back");
        assert!(!session.relight(args_gamma_default()));
    }

    fn args_gamma_default() -> f32 {
        rogue_reborn::lighting::DEFAULT_GAMMA
    }

    fn modes(sim: &sim::Sim) -> Vec<sim::original_ai::Mode> {
        sim.npcs.iter().filter_map(|n| n.mind.as_ref()).map(|m| m.mode()).collect()
    }

    /// How many of the hunt's 12 drew Investigate, by `mission::hunt`'s draws from seed 4
    fn drawn_investigators() -> usize {
        let file = mission::named("cl01_tht", mission::Difficulty::Medium).unwrap();
        let roster = mission::read(&file).unwrap();
        mission::hunt(&roster, 12, &mut mission::hunt_rng(4)).iter().filter(|t| t.plan.roe == mission::Roe::Investigate).count()
    }

    /// Plays `session`'s game `seconds`, each tick's rules as a frame takes them (`frame::rules_for_tick`), the player
    /// firing for the first second (a game being played) or its recording's inputs (one played back). Whether any
    /// Defend terrorist ever went to see a sound, and whether any terrorist reacted to one; the replay's desync.
    fn play_hunt(session: &mut Session, game: &mut Game, args: &Args, seconds: f32) -> (bool, bool, Option<String>) {
        use rogue_reborn::sim::terrorist::HeardStep;
        let mut toggles = crate::state::Toggles::new(args, session.level.planning_levels().levels.len());
        // A setting on by default that the older versions recorded here have no place for
        toggles.body_clearance = false;
        let (mut defender_went, mut reacted) = (false, false);
        for k in 0..(seconds / sim::TICK) as usize {
            let rules = crate::frame::rules_for_tick(&toggles, None, session);
            rules.apply(&mut game.sim);
            let input = match session.playback.as_mut() {
                Some(p) => match p.next_input() {
                    Some(i) => i,
                    None => break,
                },
                None => sim::Input { fire: k < (1.0 / sim::TICK) as usize, ..sim::Input::default() },
            };
            game.sim.tick(&[input], sim::TICK);
            if let Some(r) = session.recorder.as_mut() {
                r.after_tick(&input, &game.sim);
            }
            if let Some(p) = session.playback.as_mut() {
                if let Some(d) = p.after_tick(&game.sim) {
                    return (defender_went, reacted, Some(format!("{d}")));
                }
            }
            for m in game.sim.npcs.iter().filter_map(|n| n.mind.as_ref()) {
                reacted |= !m.heard_steps.is_empty();
                defender_went |= m.mode() == sim::original_ai::Mode::Defend && m.heard_steps.iter().any(|h| matches!(h, HeardStep::Investigate { .. } | HeardStep::Wait { .. }));
            }
        }
        (defender_went, reacted, session.playback.as_ref().and_then(|p| p.desync()).map(|d| format!("{d}")))
    }

    // The shipped cl01 hunt started as a game starts it, recorded and played back: the live rules (version 96) give each
    // terrorist its team's drawn mode, a card with the hunt's rule off (95) and a v94 scene played again (94) give all
    // Investigate; the player's shots are reacted to, no Defend terrorist goes to see them, and each tape replays exact
    #[test]
    fn a_hunt_started_as_the_game_starts_it_runs_its_drawn_modes_and_replays_exactly() {
        use sim::original_ai::Mode;
        let Some(investigators) = mission::named("cl01_tht", mission::Difficulty::Medium).map(|_| drawn_investigators()) else {
            eprintln!("skipping: no game data");
            return;
        };
        assert!(investigators > 0 && investigators < 12, "{investigators} of 12 drew Investigate");
        let dir = tempfile::tempdir().unwrap();
        let v94_scene = {
            let log = rogue_reborn::testrun_replay::SceneLog::new(rogue_reborn::testrun_replay::Header { list: "hunts".into(), test: "cl01-hunt-twelve".into(), seed: 4, exact: true, rules: 94, ..Default::default() });
            rogue_reborn::testrun_replay::SceneReplay::new(log)
        };
        for (version, rules_off, scene) in [(rogue_reborn::recording::VERSION, Vec::new(), None), (95, vec!["hunt_roe".to_string()], None), (94, Vec::new(), Some(v94_scene))] {
            let tape = dir.path().join(format!("v{version}.rrd"));
            let scene_rule = scene.as_ref().map(|s: &rogue_reborn::testrun_replay::SceneReplay| s.header.hunt_rule());
            let Some((mut session, mut game, args)) = cl01_hunt(&["--record".to_string(), tape.display().to_string()], |a| {
                a.rules_off = rules_off.clone();
                a.scene_hunt_roe = scene_rule;
            }) else { return };
            session.scene_replay = scene;
            let made = modes(&game.sim);
            assert_eq!(made.len(), 12, "version {version}");
            let defenders = made.iter().filter(|&&m| m == Mode::Defend).count();
            if version >= 96 {
                assert_eq!((made.len() - defenders, defenders), (investigators, 12 - investigators), "{made:?}");
            } else {
                assert!(made.iter().all(|&m| m == Mode::Investigate), "version {version}: {made:?}");
            }
            let (defender_went, reacted, _) = play_hunt(&mut session, &mut game, &args, 10.0);
            assert!(reacted, "version {version}: nobody reacted to the shots");
            assert!(!defender_went, "version {version}: a defender went to see a shot");
            let rec = session.recorder.take().expect("recording").finish(&game.sim);
            rec.write(&tape).unwrap();
            assert_eq!(std::fs::read(&tape).unwrap()[7], version);
            let sum = game.sim.checksum();
            // Played back as the game plays a tape (`--play`): its own rule, whatever is live
            let Some((mut session, mut game, args)) = cl01_hunt(&["--play".to_string(), tape.display().to_string()], |_| {}) else { return };
            assert_eq!(modes(&game.sim), made, "version {version}");
            let (_, _, desync) = play_hunt(&mut session, &mut game, &args, 11.0);
            assert_eq!(desync, None, "version {version}");
            assert_eq!(game.sim.checksum(), sum, "version {version}");
        }
    }

    // A test scene of version 94 played again (`--testrun-replay`) makes its hunt's terrorists all Investigate, though
    // the live rules give them their drawn modes: its rule is read before the game starts
    #[test]
    fn replaying_a_version_94_hunt_scene_makes_every_terrorist_investigate() {
        use sim::original_ai::Mode;
        if mission::named("cl01_tht", mission::Difficulty::Medium).is_none() {
            eprintln!("skipping: no game data");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("scene.rrs");
        let log = rogue_reborn::testrun_replay::SceneLog::new(rogue_reborn::testrun_replay::Header { list: "hunts".into(), test: "cl01-hunt-twelve".into(), seed: 4, exact: true, rules: 94, ..Default::default() });
        std::fs::write(&file, log.to_text()).unwrap();
        let mut args = crate::args::parse(["--testrun-replay".to_string(), file.display().to_string(), "--no-telemetry".to_string(), "--dump".to_string()].into_iter());
        let _client = crate::testrun_client::TestRunClient::start(&mut args);
        assert_eq!(args.scene_hunt_roe, Some(false));
        let Some((_, game, _)) = cl01_hunt(&[], |a| a.scene_hunt_roe = args.scene_hunt_roe) else { return };
        let made = modes(&game.sim);
        assert_eq!(made.len(), 12);
        assert!(made.iter().all(|&m| m == Mode::Investigate), "{made:?}");
        // The same hunt with nothing played again has its defenders
        let Some((_, game, _)) = cl01_hunt(&[], |_| {}) else { return };
        assert!(modes(&game.sim).contains(&Mode::Defend));
    }

    // A hunt's drawn rules of engagement: the replay's own rule, off on a server's game, live alone
    // unless a card turns it off
    #[test]
    fn a_hunts_drawn_roe_is_the_replays_own_off_on_a_server_and_live_alone() {
        let header = |hunt_roe: bool| recording::Header {
            build: "x".into(), map: "m".into(), later: None, npcs: u32::MAX, cap_counts_player: false, own_spawn: None,
            camera: [0.0; 3], yaw: 0.0, pitch: 0.0, seed: 4, magazine: 30, ammo: 30, reserve: 90, grenades: 3,
            speed_scale: 1.0, culling: true, doors_open: None, model: "m".into(), no_models: false, model_yaw: None,
            actor: None, mission: None, god: false, difficulty: mission::Difficulty::Medium,
            rules: recording::Rules { hunt_roe, ..recording::Rules::default() }, terrorists: None, hunt: mission::HuntOptions::default(),
        };
        let off = ["hunt_roe".to_string()];
        assert!(!hunt_roe_of(Some(&header(false)), None, false, &[]));
        assert!(hunt_roe_of(Some(&header(true)), None, false, &off));
        assert!(!hunt_roe_of(None, None, true, &[]));
        assert!(hunt_roe_of(None, None, false, &[]));
        assert!(!hunt_roe_of(None, None, false, &off));
        // A test scene played again goes by its own, whatever the card says now
        assert!(!hunt_roe_of(None, Some(false), false, &[]));
        assert!(hunt_roe_of(None, Some(true), false, &off));
    }

    // Every walking-graph point of every hunt level: standing a start at its own height keeps it on
    // the floor the point is on, where the old reach of 100 units lifted some onto what stands over
    // them (a table, a bunk)
    #[test]
    fn a_hunt_start_stands_at_the_height_of_its_walking_graph_point() {
        use rogue_reborn::sim::characters::start_floor;
        let mut levels = 0;
        let (mut points, mut lifted_before, mut lifted_now) = (0, 0, 0);
        let mut names: Vec<String> = std::fs::read_dir("data/map").map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()).unwrap_or_default();
        names.sort();
        names.dedup();
        for name in names {
            let map_file = format!("data/map/{name}/{name}.map");
            let map = Path::new(&map_file);
            if !map.exists() || mission::named(&format!("{name}_tht"), mission::Difficulty::Easy).is_none() {
                continue;
            }
            let level = map::read(map).unwrap();
            let world = CollisionWorld::from_map(&level, Params::default());
            let Ok(sht) = rogue_reborn::sht::read(map, level.portals.portals.len()) else { continue };
            levels += 1;
            for p in sht.rooms.iter().flat_map(|r| r.areas.iter().flat_map(|a| a.nodes.iter().map(|n| n.pos))) {
                points += 1;
                lifted_before += (start_floor(&world, p, false) - p[1] > 20.0) as usize;
                let now = start_floor(&world, p, true);
                lifted_now += (now - p[1] > 20.0) as usize;
                assert!(now - p[1] <= 20.0, "{name}: a start at {p:?} is lifted to {now}");
            }
        }
        if levels == 0 {
            eprintln!("skipping: no game data");
            return;
        }
        println!("{levels} hunt levels, {points} points: {lifted_before} lifted more than 20 units by the old reach, {lifted_now} now");
        assert!(lifted_before > 0, "the old reach lifted none: the rule has nothing to mend");
        assert_eq!(lifted_now, 0);
    }

    // BT02's ping-pong table: the walking graph itself has a point on its top (the room's floor is
    // 90 units lower), so a start there is on the table whichever reach it takes
    #[test]
    fn bt02_has_a_walking_graph_point_on_the_ping_pong_table() {
        use rogue_reborn::sim::characters::start_floor;
        let map = Path::new("data/map/bt02/bt02.map");
        if !map.exists() {
            eprintln!("skipping: no game data");
            return;
        }
        let level = map::read(map).unwrap();
        let world = CollisionWorld::from_map(&level, Params::default());
        let sht = rogue_reborn::sht::read(map, level.portals.portals.len()).unwrap();
        let table = [33451.1f32, 32504.5, 34401.56];
        assert!(sht.rooms.iter().any(|r| r.areas.iter().any(|a| a.nodes.iter().any(|n| n.pos == table))));
        assert!(world.ground_at(table[0], table[2], 32414.5 + 5.0).is_some_and(|f| f < 32420.0), "the room's floor");
        assert_eq!(start_floor(&world, table, true), table[1]);
        assert_eq!(start_floor(&world, table, false), table[1]);
    }

    // A card that turns the double doors off has the mission's locks set without the rule too, as its replay will
    #[test]
    fn a_games_first_door_states_go_by_the_rules_it_has_off() {
        let level = Rc::new(rogue_reborn::demo::map());
        for (off, rule) in [(vec![], true), (vec!["double_doors".to_string()], false)] {
            let world = CollisionWorld::from_map(&level, Params::default());
            let mut sim = sim::Sim::new(level.clone(), world, sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 1, culling: true }, None, Vec::new());
            Session::apply_initial_rules(&mut sim, None, None, None, &off);
            assert_eq!(sim.double_doors, rule);
        }
    }

    #[test]
    fn a_joined_client_matches_the_hosts_rules_not_them_off() {
        let mut setup = rogue_reborn::net::lab::demo_setup();
        setup.lean_move = true;
        setup.smoke_cloud = true;
        setup.doors_stop_blasts = true;
        setup.climb = true;
        setup.friendly_fire = false;
        setup.respawn = false;
        let host = rogue_reborn::net::setup::build_sim(&setup).unwrap();
        let level = Rc::new(rogue_reborn::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let mut client = sim::Sim::new(level, world, sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 1, culling: true }, None, Vec::new());
        Session::apply_joined_setup(&mut client, &setup);
        Session::apply_initial_rules(&mut client, None, Some(&setup), None, &[]);
        assert_eq!(client.locked_doors, host.locked_doors, "locked_doors");
        assert_eq!(client.mission_objects, host.mission_objects, "mission_objects");
        assert_eq!(client.weapon_zooms, host.weapon_zooms, "weapon_zooms");
        assert_eq!(client.shot_one_room, host.shot_one_room, "shot_one_room");
        assert_eq!(client.zoom_steps, host.zoom_steps, "zoom_steps");
        assert_eq!(client.floor_bound, host.floor_bound, "floor_bound");
        assert_eq!(client.hostage_follow, host.hostage_follow, "hostage_follow");
        assert_eq!(client.track_loops, host.track_loops, "track_loops");
        assert_eq!(client.plan_steps, host.plan_steps, "plan_steps");
        assert_eq!(client.animated_doors, host.animated_doors, "animated_doors");
        assert_eq!(client.plan_steps_more, host.plan_steps_more, "plan_steps_more");
        assert_eq!(client.floor_stand_safe, host.floor_stand_safe, "floor_stand_safe");
        assert_eq!(client.auto_doors, host.auto_doors, "auto_doors");
        assert_eq!(client.lean_move, host.lean_move, "lean_move");
        assert_eq!(client.smoke_cloud, host.smoke_cloud, "smoke_cloud");
        assert!(client.doors_stop_blasts && host.doors_stop_blasts, "doors_stop_blasts");
        assert!(client.launched_rounds && host.launched_rounds, "launched_rounds");
        assert_eq!(client.climb, host.climb, "climb");
        assert_eq!(client.friendly_fire, host.friendly_fire, "friendly_fire");
        assert_eq!(client.respawn, host.respawn, "respawn");
        assert_eq!(client.ledge_climb, host.ledge_climb, "ledge_climb");
        assert_eq!(client.door_sounds, host.door_sounds, "door_sounds");
        assert_eq!(client.eye_rooms, host.eye_rooms, "eye_rooms");
    }

    #[test]
    fn a_recording_plays_back_with_the_mission_rules_it_was_made_with() {
        // Made (alone, in a mission with characters) or played back: the same rules; a net game, the demo and a game with none have none
        assert!(super::starts_mission_rules(true, false, false, true));
        assert!(!super::starts_mission_rules(false, false, false, true));
        assert!(!super::starts_mission_rules(true, true, false, true));
        assert!(!super::starts_mission_rules(true, false, true, true));
        assert!(!super::starts_mission_rules(true, false, false, false));
    }
}

#[cfg(test)]
mod no_map_tests {
    #[test]
    fn a_start_with_no_game_says_how_to_name_one() {
        let path = std::path::Path::new("data/map/a.map");
        assert!(super::no_map_says(path, "gone", false).starts_with("No game found: "));
        assert_eq!(super::no_map_says(path, "gone", true), "The level data/map/a.map could not be read: gone");
    }
}
