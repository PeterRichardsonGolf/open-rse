use std::time::Instant;
use rogue_reborn::shell::pages::LOOK_WORDS;
use rogue_reborn::strip::layout::{LAYOUT_ALIASES, LAYOUT_NAMES, OPACITY_RANGE, SCALE_RANGE};
use rogue_reborn::console::Console;
use rogue_reborn::cvar::Cvar;
#[cfg(feature = "viewmodel")]
use rogue_reborn::fov::{GunClass, Pose};
use rogue_reborn::fov::{look_scale, zoomed};
use rogue_reborn::gesture::{Gestures, TapKind};
use crate::args::Args;
use crate::SPRITE_MODES;
use rogue_reborn::sim::characters::DEATH_FALL_SPEEDS;
use rogue_reborn::sim::aim::HANDLINGS;
use rogue_reborn::console::{ClientCommand, SpeedStep};

/// A SOUND page row that is unchecked stores a volume of 0, as the original's page does (so its
/// slider reads 0 until it is moved)
fn sound_off_stores_zero(t: &mut Toggles) -> Option<String> {
    let l = &mut t.sound_levels;
    for row in [&mut l.master, &mut l.ambient, &mut l.gunshot, &mut l.footstep, &mut l.radio, &mut l.interface] {
        if !row.on {
            row.volume = 0.0;
        }
    }
    None
}

// Settings that keys and console commands change, and requests such as a dump or a restart
pub struct Toggles {
    pub textured: bool,
    pub sky: bool,
    pub first_person: bool,
    pub third_person: bool,
    /// The third view of a replay: the camera left standing (`fixed_cam`), and the width its view has now
    pub fixed_camera: bool,
    pub fixed_width: f32,
    /// How the third-person camera follows: classic or close (see `follow_cam`)
    pub camera_follow: &'static str,
    // How many planning levels the level has, and which one is shown
    pub planning_levels: usize,
    pub planning_level_index: usize,
    pub lag_meter: bool,
    pub show_portals: bool,
    pub show_collisions: bool,
    pub sprite_mode: usize,
    pub room_debug: bool,
    pub last_rooms: Vec<String>,
    pub dump_requested: bool,
    /// The saved settings' changes and who made each (see `settinglog`), for the events file
    pub setting_log: crate::settinglog::SettingLog,
    // A test run's mark: where to write the dump (without its extension), and the AI events to put beside it
    pub mark: Option<(String, String)>,
    /// What of the mark under way could not be written, and the session log's lines about it
    pub mark_failed: Vec<String>,
    pub mark_lines: Vec<String>,
    // The presses of the keys that give team orders, and what became of each
    pub order_presses: rogue_reborn::telemetry::OrderPresses,
    // F4: a dump of every frame for CLIP_SECONDS, in debug/clip-<time>/: when it started, the folder, the frames so far
    pub clip: Option<(std::time::Instant, String, u32)>,
    // A test run keeps its last seconds as small pictures, for the clip a mark writes
    pub ring: Option<crate::clipring::Ring>,
    // A scene played through for a check (--clip DIR) is kept picture by picture for a QA agent
    pub recorder: Option<crate::clipring::Recorder>,
    // --frames: the game time the next picture is due, and how many are written
    pub frames_due: (f32, u32),
    /// The next game time RR_FRAME_SEQ writes a picture at, and how many it has written
    pub seq_next: f32,
    /// RR_FRAME_SEQ, read at start: the folder and the seconds between pictures
    pub seq: Option<(String, f32)>,
    pub seq_count: u32,
    // F3 closes the window and starts the viewer again with the same options
    pub reload: bool,
    pub blink_enabled: bool,
    pub show_hitboxes: bool,
    // Where the third-person view sits round the player: with --cinematic, Shift and the mouse
    // move it, and it stays put when Shift is let go
    pub orbit: (f32, f32),
    // Mouse look, in degrees per cursor unit
    pub sensitivity: f32,
    // The world's FOV, in degrees across at 4:3 (see fov.rs), and the held gun's own
    pub fov: f32,
    #[cfg(feature = "viewmodel")]
    pub viewmodel_fov: f32,
    // How far the gun is moved from its class's pose: right, up and forward in view units (about
    // a centimetre), and its turn inward and its lift in degrees
    #[cfg(feature = "viewmodel")]
    pub viewmodel_x: f32,
    #[cfg(feature = "viewmodel")]
    pub viewmodel_y: f32,
    #[cfg(feature = "viewmodel")]
    pub viewmodel_z: f32,
    #[cfg(feature = "viewmodel")]
    pub viewmodel_yaw: f32,
    #[cfg(feature = "viewmodel")]
    pub viewmodel_pitch: f32,
    // Holding +walk narrows both FOVs to this much of themselves, taking this many seconds
    pub aim_fov_scale: f32,
    pub aim_time: f32,
    // The HUD's size, 1 being the proportion of the original at 640x480
    pub hud_scale: f32,
    // Which HUD is drawn: 0 the modern one, 1 the original's (see hud_modern.rs)
    pub hud_style: usize,
    // The classic HUD's strip (par+: hud_strip): under a smaller view (0) or over the whole view
    // (1 overlay, 2 split, 3 compact), and its size and how solid it is there
    /// The HUD LOOK last picked on the settings pages (`shell::pages::LOOK_WORDS`)
    pub hud_look: &'static str,
    pub hud_strip: &'static str,
    pub hud_strip_scale: f32,
    pub hud_strip_opacity: f32,
    // Whether our round heartbeat-sensor screen is drawn: 0 auto (with the modern HUD), 1 on, 2 off
    pub sensor_panel: usize,
    // The 3D view's size level, stored 0 to 8 for levels 1 to 9 (see viewport.rs)
    pub view_level: usize,
    /// The strip's page: 0 the member page, 1 the teams' maps (not saved)
    pub action_page: usize,
    /// The orders page as it stands: its input, its pointer and its buttons
    pub orders: rogue_reborn::strip::orders::OrdersPage,
    // How large the menus over a game are drawn: 0 as the original at its own video mode; 1 as large
    // as the shell is drawn
    pub menu_scale: usize,
    pub quick_restart: bool,
    // The test run card's size, a choice of testrun_card::SIZES: 100% unless asked for larger
    pub testrun_card_size: usize,
    // The frame rate readout of both HUDs, a choice of perf_panel::MODE_NAMES: off unless asked for
    pub hud_dev: &'static str,
    // The modern HUD's coloured boxes behind its blocks
    pub hud_panels: bool,
    // The next point of the team's plan, as a dot or an arrow, and the action word with it
    pub hud_waypoints: bool,
    pub hud_waypoint_action: bool,
    // The same marker over the classic HUD's view
    pub hud_classic_waypoints: bool,
    // The icon of what the use key would do, in the bottom middle box
    pub hud_context_icon: bool,
    // The strip's small map drawn with the modern HUD (and full map toggle / zoom keys)
    pub hud_map: bool,
    // The stance the operator box's figure shows: 0 the player's own, 1 stand, 2 crouch, 3 prone (the
    // game has no prone yet, so this is how it is looked at)
    pub hud_stance: usize,
    // The widest the modern HUD's side blocks spread, as width over height; 0 puts them at the window's corners
    pub hud_max_aspect: f32,
    // Whether aiming brings the gun to the middle of the view (aim down the sights)
    #[cfg(feature = "viewmodel")]
    pub viewmodel_ads: bool,
    // Our addition beyond the original: first-person arms holding the gun, from the converted addon
    // folder (see viewarms.rs). Off draws the bare gun as before.
    #[cfg(feature = "viewmodel")]
    pub viewmodel_arms: bool,
    // The field of view the pack's arms and gun are drawn in, as fov is given
    #[cfg(feature = "viewmodel")]
    pub viewmodel_arms_fov: f32,
    // The aim assist's level for pad play, 0 (off) to 3 (see sim/assist.rs)
    pub aim_assist: f32,
    // Whether the player's last look or press came from a pad: only then does the assist act
    pub pad_active: bool,
    // The inputs held now that are bound to fire, in the order they went down: the aim assist is a pad's, so it belongs to a shot a
    // pad fires, whatever else the pad is doing this frame
    pub attack_held: Vec<rogue_reborn::binds::Input>,
    // A pad's +speed click latches running until the player stops moving or aims
    pub run_latch: bool,
    // The quick menu (Esc in a mission) is open: it has the keys and the pointer
    pub menu_open: bool,
    // The original's map windows: the full-screen map open or not, their shared scale, whom each watches
    pub map: crate::map_window::MapWindow,
    // A new mission played alone waits behind the original's start prompt (on to begin with, as the
    // original's own setting is; the prompt's never-show box turns it off)
    pub start_prompt: bool,
    // The planning pages' EXECUTE question "Do you wish to continue on to action phase?" asks (on
    // to begin with, as the original's PromptForExecutePlan is; its box turns it off)
    pub prompt_execute: bool,
    // The planning pages' question "Would you like to use HQ's plan for this mission?" asks, going
    // on from INTEL (on to begin with, as the original's PromptForDefaultPlan is; its box turns it off)
    pub prompt_default_plan: bool,
    // The first waypoint of a team goes only inside an insertion zone, when the mission has any (on
    // to begin with, as the original's RequireInsertionPoint is)
    pub require_insertion_point: bool,
    // The planning map's 3D view shows every route, marker and sign (the original's shows the selected waypoint alone)
    pub plan_3d_routes: bool,
    // Walking while leaning (newer tactical shooters' way; the original stands a peek still)
    pub lean_move: bool,
    /// How far the pad's left stick is pushed sets the walk speed (the `pad_analog_walk` setting)
    pub pad_analog_walk: bool,
    /// How far the left stick is pushed now, in the steps of `Input::stick` (0: no stick)
    pub pad_push: u8,
    // A pad is read whose stick looks up and down (`PadInput::turns_pitch`)
    pub stick_pitch: bool,
    // Whether your bullets and grenades, and your teammates', hurt teammates (the sim's `friendly_fire`)
    pub friendly_fire: bool,
    // The game stopped by the `pause` command, the `speed` it runs at (1: its own) and the reticle
    // hidden by `reticle`: none of them saved
    pub stopped: bool,
    pub speed: f32,
    pub reticle_hidden: bool,
    // par+: man_down. What is said when an operative falls, one of `MAN_DOWN`: see `says_falls` and
    // `calls_man_down`
    pub man_down: &'static str,
    // The soundtrack: whether it plays, and how loud next to the master volume
    pub music: bool,
    pub music_volume: f32,
    // The menus' music (the original's MENU MUSIC), apart from the action music above, and how
    // loud it is (ours: the original has no slider for it, so full)
    pub menu_music: bool,
    pub menu_music_volume: f32,
    /// The movies are drawn as large as the display takes them
    pub movie_fit: bool,
    // The SOUND page's rows (MASTER, AMBIENT, GUNSHOT, FOOTSTEP, RADIO CHATTER, SHELL SOUND)
    pub sound_levels: rogue_reborn::sound::Levels,
    // Ours, off by default: how 3D sounds are heard beyond what the original does
    pub sound_extras: rogue_reborn::sound::Extras,
    // Whether each room has the reverb its mission names for it
    pub room_reverb: bool,
    // How loud the rooms' echo is, one of `reverb::ECHO_LEVELS` (full: as the game ships it)
    pub room_echo_level: &'static str,
    // 3D HEADPHONE SOUND: 3D sounds heard through the ears' responses in addons/hrtf, as Black
    // Ops ships its sound (on), or panned between the ears (off)
    pub sound_hrtf: bool,
    /// How far below ear level, in degrees, 3D headphone sound takes a sound (`hrtf_low_angle`)
    pub hrtf_low_angle: f32,
    // USE MAXIMAL SOUNDS: twice the 3D voices, read when a mission starts
    pub max_sounds: bool,
    // What plays in a mission: 0 par (the original: no soundtrack, a sting when the player goes down),
    // 1 plus (the soundtrack as well)
    pub music_mission: usize,
    // Whether a smoke grenade's cloud stops sight (the sim's `smoke_cloud`)
    pub smoke_cloud: bool,
    // Whether a shut door that still stands stops a blast and a flash on their way to a man (`Sim::doors_stop_blasts`)
    pub doors_stop_blasts: bool,
    // Whether the player's hand moves a door by any amount (`Input::door`, `Sim::free_doors`)
    // par+: fluid_doors
    pub fluid_doors: bool,
    // The right stick moves a pointer in the menus (`pad::pointer`)
    // par+: pad_pointer
    pub pad_pointer: bool,
    // The over-the-shoulder third-person camera (render and input only): the player's setting, its
    // tuning, the shoulder it sits over, and whether it is in use this frame (the setting on and the
    // host, when there is one, allowing it)
    pub cam3p_modern: bool,
    pub cam3p_back: f32,
    pub cam3p_up: f32,
    pub cam3p_side: f32,
    pub cam3p_left: bool,
    pub cam3p_active: bool,
    // Whether the aim button's zoom lasts only while it is held (input feel, client side only)
    pub zoom_hold: bool,
    // Whether the first gun comes back by itself after a grenade is thrown (input feel, client side only)
    pub throw_to_gun: bool,
    // With the aim input held, the pad's d-pad up and down step the zoom in and out (input feel, client side only)
    pub pad_dpad_zoom: bool,
    // The scope steps the player left his guns at with the aim button down
    pub aim_steps: AimSteps,
    // Whether the menus show a pop-up tip over a control (the original's ShowTooltips)
    pub show_tooltips: bool,
    // The MODS page's four boxes (the original's DisableDefault...Items): a kit list is read from
    // the active mods only, not from the game's own folders; order: primary, secondary, special, uniforms
    pub disable_default: [bool; 4],
    // How many times as fast as its motion a terrorist's death fall plays, one of
    // `DEATH_FALL_SPEEDS` (the sim's `death_fall_speed`): see `fall_speed`
    pub death_fall_speed: &'static str,
    // How many times as far as the mission says the fog starts and ends (the setting `fog_distance`,
    // one of `FOG_DISTANCES`; ours: the original draws the mission's own distances)
    // par+: fog_distance
    pub fog_distance: &'static str,
    // How the players' and operatives' guns handle, one of `HANDLINGS` (the sim's
    // `modern_handling`): see `modern_handling`
    pub handling: &'static str,
    // Whether the game in view plays by modern handling (the sim's `modern_handling`, so a host's or a recording's): set each
    // frame. Then the aim blend, the optic and the look share one transition (`fov::AimMotion`, `fov::view_gain`).
    pub modern_view: bool,
    // par+: fire_mode_announce (the sim's `fire_mode_announce`)
    pub fire_mode_announce: bool,
    // Ours, for the next hunt started (read as it starts, see session::hunt_options): how many
    // metres from the team's start its terrorists start at least, one of `mission::SAFE_DISTANCES`
    // ("0" off), and whether it may take more terrorists than the original's limits
    pub hunt_safe_distance: &'static str,
    // How many bullet holes a level keeps (the original's BulletNumber, 0 to 400 in steps of 20 on
    // its slider; read when a mission starts)
    pub bullet_holes: f32,
    // The original's DetailLevel (0 low, 1 medium, 2 high): its preset is written into the rows below
    // when the options window's list is picked (`shell::DETAIL_PRESETS`); the value itself counts
    // the pieces a destroyed door throws, as a mission starts
    pub detail_level: usize,
    // The original's PreferredRateOfFire: what the player's guns start in (0 full auto, 1 three round
    // burst, 2 single round, 3 safety), see `start_modes`
    pub rate_of_fire: usize,
    // The original's AlwaysRun: the player runs unless the run key is held
    pub always_run: bool,
    /// The original's AUTO-TARGETING (`sim::autoaim`)
    pub auto_targeting: bool,
    /// What the key (`autoaim`, F4) chose for the man the player plays; none, the option stands
    pub auto_aim_key: Option<bool>,
    // The original's MOUSE LOOK: the mouse turns the view
    pub mouse_look: bool,
    // The original's InvertMouse: the mouse pushed forward looks down (the mouse only)
    pub invert_mouse: bool,
    // The original's PreferredMapZoom: the scale the map starts a mission at, by its choice's place
    // in `map_view::ZOOM_CHOICES`
    pub map_zoom: usize,
    // The original's PreferredActionDisplay: how many view sizes past the usual one a mission
    // starts at (0 the action bar, 1 the map and ammo alone, 2 neither)
    pub action_display: usize,
    pub view_started: bool,
    // The original's UnlimitedPractice: a mission alone goes on past its end while a man stands
    pub unlimited_practice: bool,
    // Leaves hide a man but stop no bullet (`Sim::set_leaf_concealment`)
    pub leaf_concealment: bool,
    // A hostage who has closed up stays till his man is well off (`Sim::hostages_hold_back`)
    // par+: hostages_hold_back
    pub hostages_hold_back: bool,
    // Living men stand clear of walls and are not hit past them (`Sim::body_clearance`)
    pub body_clearance: bool,
    // The original's UseActionGamma: with it off the 3D world is lit with no gamma
    pub use_action_gamma: bool,
    // The original's ProjectedTextures: gates the pool of blood under a corpse
    pub projected_textures: bool,
    /// The mission's own file has gore off (`mission::gore_disabled`): no blood in it, whatever BLOOD says
    pub mission_gore_off: bool,
    // The original's ShowWeatherFX: rain and snow, and the rain rooms' loops (read as a mission starts)
    pub show_weatherfx: bool,
    // What the original's other ADVANCED rows and DETAIL LEVEL presets store, which this engine
    // does not use yet (see ENGINE GAPS in the notes): kept as the original keeps them
    pub retain_gun_models: bool,
    pub lod_skip: bool,
    pub mip_skip: bool,
    pub texture_filtering: usize,
    // The size the window opens at, "1920x1080"; empty for the usual one (read as the window opens)
    pub video_resolution: &'static str,
    pub particle_fountains: usize,
    pub darkmaps: bool,
    pub antialiased_fonts: bool,
    pub hunt_uncapped: bool,
    /// The fire teams of a hunt's terrorists (`sim::hunt_spawn`)
    pub hunt_teams: bool,
    // Whether the team goes into the room after a flashbang, frag or breach order of the player's
    // (the squad's `room_entry`)
    pub team_room_entry: bool,
    // Whether terrorists also hear through walls, faintly, within half a sound's range (ours, the
    // rule `hear_through_walls`); off, a sound reaches them along the rooms only, as the original's
    pub hear_through_walls: bool,
    // Whether terrorists go to see any sound they hear and give the walk up after 10 seconds (ours,
    // the rule `walk_to_any_sound`); off, they react as the original's do: a look, cover and a hold
    pub walk_to_any_sound: bool,
    // Whether the terrorists hear the operatives' footsteps (`Sim::footsteps_heard`)
    pub footsteps_heard: bool,
    // Whether a terrorist panicking badly runs to the nearest cover away from the threat (ours, the
    // rule `panic_to_cover`); off, it runs to the level's one panic point, as the original's does
    pub panic_to_cover: bool,
    // Whether terrorists patrolling their zones walk to each room's centre and pause there (ours,
    // the rule `room_centre_patrol`); off, they patrol as the original's do: from spot to spot of
    // each room's floor, stopping to glance about
    pub room_centre_patrol: bool,
    // Whether a teammate with nothing to look at faces the fixed arcs of its rank (the squad's
    // `wait_arcs`); off, it keeps the way it faces, as the original's does
    pub team_wait_arcs: bool,
    // Whether the Snipe order needs no point to aim at, and a "snipe here" order takes a post covering what
    // the leader sees (the squad's `snipe_anywhere`); off, a Snipe order needs a point to aim at
    pub snipe_anywhere: bool,
    // How much help a team's search gets (`sim::squad::search_help`): rough areas to clear first once it has
    // found nothing or cannot reach an area, and at exact where the last two terrorists are
    pub team_search_help: &'static str,
    // Whether the AI's teammates walk through each other (the squad's `walk_through`)
    pub team_walk_through: bool,
    // Whether the teams finish a mission that is only watched once their plans are over (the squad's `late_finish`)
    pub watch_late_finish: bool,
    // Whether the squad builds the nav mesh, cover and door maps and keeps the team's record of
    // what it sensed (the squad's `tactical_on`): nothing reads them yet
    pub tactical_maps: bool,
    // How the teammates think (`rainbow_ai`): "original" (the game's own bot) or "elite" (ours),
    // which parts of elite to leave out (`elite_off`, a list of names, not saved), and whether
    // what the player sees and hears feeds the elite team's record (`elite_player_senses`)
    pub rainbow_ai: &'static str,
    // How many operatives a team holds (`team_size`): "4", the original's, to "6"
    pub team_size: &'static str,
    // Whether a mission's plan lists also offer the plans of the same map made for other kinds of mission (`map_plans`)
    pub map_plans: bool,
    // Whether the LOAD/SAVE window knows the plan being worked on (`plan_names`)
    pub plan_names: bool,
    pub elite_off: &'static str,
    pub elite_player_senses: bool,
    // The setting `elite_balance`: one of `balance::SETTINGS`
    // par+: elite_balance
    pub elite_balance: &'static str,
    // Under elite, how dark a place must be for a man to put his night vision on by himself (his light's
    // mean colour below it), and for how many seconds the place must ask for a change first (par+ settings)
    pub elite_night_dark: f32,
    pub elite_night_hold: f32,
    // The debug views of the tactical maps (not saved): the nav mesh (1: its polygons and links;
    // 2: also the way from the player's feet to `nav_goal`), the cover points and door edges, and
    // the team's contacts
    pub r_navmesh: usize,
    pub r_cover: bool,
    pub r_sightings: bool,
    // Where `r_navmesh 2` finds a way to, set by the `navgoal` command
    pub nav_goal: Option<[f32; 3]>,
    // The taps and holds of the smart-command buttons (LB, the mouse's forward side button)
    pub gestures: Gestures,
    // How much a scope or the binoculars magnify the view now, set each frame (1 for none)
    pub zoom_factor: f32,
    // The mission's distance fog (its Is fog on? line); the original's ShowFog
    pub fog: bool,
    // Night vision is on for the view being drawn, set each frame: the level is then drawn
    // fullbright (no baked light) and unfogged, and the picture is turned green (gadget::night_tint)
    pub night: bool,
    // The original's DynamicLighting: characters lit by the level's lights; off, a flat half grey
    pub dynamic_lighting: bool,
    // The original's CharacterShadows: the foot shadows under characters
    pub character_shadows: bool,
    // The original's GoreOn: blood (the pool under a corpse)
    pub blood: bool,
    // Our addition: a blast or a muzzle flash that lights the world and the characters near it (the
    // original relights nothing; its flashes are sprites)
    pub dynamic_blast_light: bool,
    // An addition (the setting `flash_wash`): a flashbang not looked at, but in sight, also washes
    // the view pale for a moment
    pub flash_wash: bool,
    // Our addition (the setting `hostage_flash`): a flashbang stuns a conscious hostage as it does a
    // terrorist; the original's flash leaves one alone
    pub hostage_flash: bool,
    // Our addition (the setting `effective_flashes`): a flashed terrorist is blind, deaf and holds fire
    // while its stun lasts; the original's fires on, less straight
    pub effective_flashes: bool,
    // Whether blasts and bullet hits also throw what is ours and not the original's: a blast's wave
    // of dust, fragments, embers, chips and glints of casing; a hit's splinters, chips, sparks and
    // dust (the setting `fx_extras`)
    pub fx_extras: bool,
    // Our addition (the setting `blast_whiteout`): a near blast shakes, squints and whites out the
    // view, knocks the head and rings and thumps in the ears, on top of the original's
    pub blast_whiteout: bool,
    // Our addition (the setting `near_miss_whiz`): a terrorist's bullet passing close by the
    // player, without a hit, whizzes
    pub near_miss_whiz: bool,
    // Our addition (the setting `corpse_wounds`): a bullet that crosses a dead body leaves a wound on
    // it where it went in
    pub corpse_wounds: bool,
    // Which spent casings are drawn (the setting `casings`): off, the original's; on, the ones that
    // bounce and lie a while
    pub casings: bool,
    // The results file also holds each man's extra stats and the mission's timeline (the setting
    // `results_stats`, an addition, off to begin with)
    pub results_stats: bool,
    // par+ (lan_hunt): the count of terrorists left in a hunt played together
    pub lan_hunt: bool,
    // A frame longer than this many milliseconds is written to the events file as a `hitch` with where its
    // time went (the setting `hitch_ms`, an addition: 0 writes none)
    pub hitch_ms: f32,
    // ACTION GAMMA: the level is lit with it, and again when it changes
    pub gamma: f32,
    // The language (an index into gamedata::LANGUAGES) and the reticle set (its folder's name, or
    // "default" for the game's own; see gamedata::reticle_choices): Black Ops's language and
    // reticle tools, read at run time
    pub language: usize,
    pub reticle_set: &'static str,
    // How a crosshair made in the launcher opens with the spread (an index into reticle::BLOOMS)
    pub crosshair_bloom: usize,
}

// No offset from the class's pose
// The pack's arms and gun are drawn in a view of their own (see viewmodel_arms_fov)
#[cfg(feature = "viewmodel")]
pub const ARMS_FOV: f32 = 100.0;
#[cfg(feature = "viewmodel")]
pub const VIEWMODEL_OFFSET: Pose = Pose { x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, pitch: 0.0 };

/// par+: handling
/// Whether the guns handle as ours, from the settings `handling`, `rainbow_ai` and `elite_off`: the setting is "modern", or the
/// elite team is on with its own handling. A game played alone and the server of one played together both ask this
pub fn handles_modern(handling: &str, rainbow_ai: &str, elite_off: &str) -> bool {
    handling == "modern" || (rainbow_ai == "elite" && rogue_reborn::sim::squad::Switches::parse(elite_off).is_ok_and(|s| s.handling))
}

impl Toggles {
    // Whether the squad builds the tactical maps when the mission starts: the setting asks for
    // them, or the elite team needs them, so that it does not hitch on its first tick
    pub fn wants_tactical_maps(&self) -> bool {
        self.tactical_maps || self.rainbow_ai == "elite"
    }

    // Whether the game says in lines when an operative falls (a kill feed line, a status line):
    // always in a server's game (`net`), alone only with `man_down` at lines
    pub fn says_falls(&self, net: bool) -> bool {
        net || self.man_down == "lines"
    }

    /// `pause`, `speed`, `status` and `reticle`. All but the reticle are for a player alone (`joined`: a
    /// server's game). True when STATUS DISPLAY is to open, which a replay does not do
    pub fn game_key(&mut self, command: ClientCommand, joined: bool, replaying: bool) -> bool {
        match command {
            ClientCommand::Reticle => self.reticle_hidden = !self.reticle_hidden,
            _ if joined => {}
            ClientCommand::Pause => self.stopped = !self.stopped,
            ClientCommand::Speed(SpeedStep::Double) => self.speed *= 2.0,
            ClientCommand::Speed(SpeedStep::Half) => self.speed *= 0.5,
            ClientCommand::Speed(SpeedStep::Normal) => self.speed = 1.0,
            ClientCommand::Status => return !replaying,
            _ => {}
        }
        false
    }

    /// Whether the game stands still: alone, under the quick menu or stopped by `pause`
    pub fn stands(&self, joined: bool) -> bool {
        (self.menu_open || self.stopped) && !joined
    }

    /// Whether the view says it waits: stopped by `pause`, with no menu over it
    pub fn waiting_shown(&self, joined: bool) -> bool {
        self.stopped && !self.menu_open && !joined
    }

    /// How many times as fast as real time the game's ticks come. A server's game keeps its own
    pub fn speed_now(&self, joined: bool) -> f32 {
        if joined { 1.0 } else { self.speed }
    }

    // Whether a teammate calls man down when another falls, alone and in a server's game
    pub fn calls_man_down(&self) -> bool {
        self.man_down != "off"
    }

    // How many times as fast as its motion a terrorist's death fall plays (the sim's
    // `death_fall_speed`): the setting, which is always one of `DEATH_FALL_SPEEDS`
    pub fn fall_speed(&self) -> f32 {
        self.death_fall_speed.parse().unwrap_or(1.0)
    }

    // How many times as far as the mission says its fog starts and ends: the setting, which is
    // always one of `FOG_DISTANCES`
    pub fn fog_scale(&self) -> f32 {
        self.fog_distance.parse().unwrap_or(1.0)
    }

    // Whether the guns handle as ours (the sim's `modern_handling`): the setting is "modern"
    pub fn modern_handling(&self) -> bool {
        handles_modern(self.handling, self.rainbow_ai, self.elite_off)
    }

    // The settings the rules of a game played alone read (`recording::Rules::live`)
    pub fn live_settings(&self) -> rogue_reborn::recording::LiveSettings {
        rogue_reborn::recording::LiveSettings {
            lean_move: self.lean_move,
            smoke_cloud: self.smoke_cloud,
            doors_stop_blasts: self.doors_stop_blasts,
            fluid_doors: self.fluid_doors,
            unlimited_practice: self.unlimited_practice,
            leaf_concealment: self.leaf_concealment,
            body_clearance: self.body_clearance,
            hostages_hold_back: self.hostages_hold_back,
            hunt_teams: self.hunt_teams,
            friendly_fire: self.friendly_fire,
            room_entry: self.team_room_entry,
            death_fall_speed: self.fall_speed(),
            modern_handling: self.modern_handling(),
            analog_walk: self.pad_analog_walk,
            hear_through_walls: self.hear_through_walls,
            walk_to_any_sound: self.walk_to_any_sound,
            room_centre_patrol: self.room_centre_patrol,
            panic_to_cover: self.panic_to_cover,
            hostage_flash: self.hostage_flash,
            effective_flashes: self.effective_flashes,
            start_modes: self.start_modes(),
            start_global: self.start_global(),
            detail_level: self.detail_level.min(2) as u8,
            footsteps_heard: self.footsteps_heard,
        }
    }

    // The PREFERRED RATE OF FIRE itself, for the guns of the classes with no row of their own (the sim's `start_global`)
    pub fn start_global(&self) -> rogue_reborn::sim::arms::StartPref {
        rogue_reborn::sim::arms::StartPref::of_rate_of_fire(self.rate_of_fire)
    }

    // What the player's guns start in (the sim's `start_modes`)
    // Whether there is blood at all: the original's GoreOn, unless the mission's file turns gore off
    pub fn blood_on(&self) -> bool {
        self.blood && !self.mission_gore_off
    }

    // Whether the pool of blood under a corpse spreads: blood, and with it PROJECTED TEXTURES
    pub fn blood_pools(&self) -> bool {
        self.blood_on() && self.projected_textures
    }

    // Every class of gun starts in the PREFERRED RATE OF FIRE (`rogue_reborn::sim::arms::StartPref::of_rate_of_fire`)
    pub fn start_modes(&self) -> rogue_reborn::sim::arms::StartModes {
        rogue_reborn::sim::arms::StartModes([self.start_global(); 4])
    }

    // The pose the gun is held in now: its class's, moved by the settings (or --viewmodel-offset
    // for the place), and toward the aimed pose as far as the aim has come
    #[cfg(feature = "viewmodel")]
    pub fn gun_pose(&self, args: &Args, class: GunClass, aim: f32) -> Pose {
        let [x, y, z] = args.viewmodel_offset.unwrap_or([self.viewmodel_x, self.viewmodel_y, self.viewmodel_z]);
        let by = Pose { x, y, z, yaw: self.viewmodel_yaw, pitch: self.viewmodel_pitch };
        // Aiming moves the gun to the middle only with viewmodel_ads; otherwise it stays at the hip
        // and only the view narrows
        class.pose().offset(by).aimed(if self.viewmodel_ads { aim } else { 0.0 })
    }

    // The world's FOV now, and the gun's, narrowed by the aim
    pub fn world_fov(&self, aim: f32) -> f32 {
        let fov = rogue_reborn::gadget::zoomed_fov(zoomed(self.fov, self.aim_fov_scale, aim), self.zoom_factor);
        if self.fixed_view() { fov * self.fixed_width } else { fov }
    }

    #[cfg(feature = "viewmodel")]
    pub fn gun_fov(&self, aim: f32) -> f32 {
        zoomed(self.viewmodel_fov, self.aim_fov_scale, aim)
    }

    // The pack's arms are drawn in their own view
    #[cfg(feature = "viewmodel")]
    pub fn arms_fov(&self, aim: f32) -> f32 {
        zoomed(self.viewmodel_arms_fov, self.aim_fov_scale, aim)
    }

    // An input bound to fire went down or came up
    pub fn attack_input(&mut self, input: rogue_reborn::binds::Input, down: bool) {
        self.attack_held.retain(|&i| i != input);
        if down {
            self.attack_held.push(input);
        }
    }

    // Whether the fire held now is a pad's alone: a mouse or a key held with it, or in its place, keeps the shot a hand's own
    pub fn pad_fires(&self) -> bool {
        !self.attack_held.is_empty() && self.attack_held.iter().all(|i| i.is_pad())
    }

    /// Whether the view is drawn from behind the man: the view key's third person, except with a scope
    /// up, which shows his eyes
    /// The view key: first person and third; in a replay on to the fixed camera, then first person again
    pub fn view_key(&mut self, replaying: bool) {
        if replaying && self.third_person && !self.fixed_camera {
            self.fixed_camera = true;
            return;
        }
        self.third_person = !self.third_person;
        self.fixed_camera = false;
    }

    /// Whether the fixed camera draws the view now
    pub fn fixed_view(&self) -> bool {
        self.fixed_camera && self.behind()
    }

    pub fn behind(&self) -> bool {
        self.third_person && self.zoom_factor <= 1.0
    }

    /// The field of view now over the one set: a look turns that much less
    pub fn view_ratio(&self, aim: f32) -> f32 {
        if self.modern_view && self.fov > 0.0 {
            return rogue_reborn::fov::view_gain(self.world_fov(aim), self.fov);
        }
        look_scale(self.aim_fov_scale, aim) / self.zoom_factor.max(1.0)
    }

    // Mouse and pad look, in degrees per cursor unit: finer as the view narrows
    pub fn look_sensitivity(&self, aim: f32) -> f32 {
        self.sensitivity * self.view_ratio(aim)
    }

    // The `navgoal` command's point (None: `navgoal off`), in map units
    pub fn set_nav_goal(&mut self, goal: Option<[i32; 3]>) {
        self.nav_goal = goal.map(|g| g.map(|v| v as f32));
    }
}

impl Toggles {
    /// The 3D view's rectangle in a window of `size`: the whole window, whichever HUD is drawn over it
    pub fn view_rect(&self, size: [i32; 2]) -> [i32; 4] {
        [0, 0, size[0], size[1]]
    }

    /// As a mission starts: the view takes the size of the action display chosen, unless another
    /// was asked for
    pub fn start_view(&mut self) {
        use rogue_reborn::viewport::{DEFAULT_LEVEL, setting_of_level, start_level};
        if !std::mem::replace(&mut self.view_started, true) && self.view_level == setting_of_level(DEFAULT_LEVEL) {
            self.view_level = setting_of_level(start_level(self.action_display));
        }
    }

    pub fn new(args: &Args, planning_levels: usize) -> Toggles {
        Toggles {
            textured: args.textured,
            sky: !args.no_sky,
            first_person: args.first_person,
            third_person: args.third_person,
            fixed_camera: false,
            fixed_width: 1.0,
            camera_follow: "classic",
            planning_levels,
            planning_level_index: 0,
            lag_meter: args.lag_meter,
            show_portals: args.portals,
            show_collisions: args.collisions,
            sprite_mode: args.sprite_mode as usize % SPRITE_MODES.len(),
            room_debug: args.rooms,
            last_rooms: Vec::new(),
            dump_requested: args.dump,
            setting_log: Default::default(),
            mark: None,
            mark_failed: Vec::new(),
            mark_lines: Vec::new(),
            order_presses: Default::default(),
            clip: None,
            ring: None,
            recorder: None,
            frames_due: (args.frames.as_ref().map_or(0.0, |f| f.2), 0),
            seq_next: 0.0,
            seq: std::env::var("RR_FRAME_SEQ").ok().and_then(|v| v.rsplit_once(':').map(|(d, s)| (d.to_string(), s.parse::<f32>().ok().filter(|s| *s > 0.0).unwrap_or(0.1)))),
            seq_count: 0,
            reload: false,
            blink_enabled: !args.no_blink,
            show_hitboxes: false,
            orbit: (args.view_orbit, 0.0),
            sensitivity: 0.1,
            fov: 90.0,
            #[cfg(feature = "viewmodel")]
            viewmodel_fov: 54.0,
            #[cfg(feature = "viewmodel")]
            viewmodel_x: VIEWMODEL_OFFSET.x,
            #[cfg(feature = "viewmodel")]
            viewmodel_y: VIEWMODEL_OFFSET.y,
            #[cfg(feature = "viewmodel")]
            viewmodel_z: VIEWMODEL_OFFSET.z,
            #[cfg(feature = "viewmodel")]
            viewmodel_yaw: VIEWMODEL_OFFSET.yaw,
            #[cfg(feature = "viewmodel")]
            viewmodel_pitch: VIEWMODEL_OFFSET.pitch,
            aim_fov_scale: 1.0,
            aim_time: 0.15,
            hud_scale: 1.0,
            hud_style: 0,
            hud_look: "auto",
            hud_strip: "overlay",
            hud_strip_scale: 1.0,
            hud_strip_opacity: 1.0,
            sensor_panel: 0,
            view_level: rogue_reborn::viewport::setting_of_level(rogue_reborn::viewport::DEFAULT_LEVEL),
            action_page: 0,
            orders: Default::default(),
            menu_scale: 0,
            quick_restart: false,
            testrun_card_size: 0,
            hud_dev: "off",
            hud_panels: true,
            hud_waypoints: true,
            hud_waypoint_action: true,
            hud_classic_waypoints: false,
            hud_context_icon: true,
            hud_map: false,
            hud_stance: 0,
            hud_max_aspect: rogue_reborn::hud_modern::DEFAULT_MAX_ASPECT,
            #[cfg(feature = "viewmodel")]
            viewmodel_ads: false,
            #[cfg(feature = "viewmodel")]
            viewmodel_arms: false,
            #[cfg(feature = "viewmodel")]
            viewmodel_arms_fov: ARMS_FOV,
            aim_assist: 2.0,
            pad_active: false,
            attack_held: Vec::new(),
            run_latch: false,
            menu_open: false,
            map: Default::default(),
            start_prompt: true,
            prompt_execute: true,
            prompt_default_plan: true,
            require_insertion_point: true,
            plan_3d_routes: false,
            lean_move: false,
            pad_analog_walk: false,
            pad_push: 0,
            stick_pitch: false,
            friendly_fire: true,
            man_down: "off",
            stopped: false,
            speed: 1.0,
            reticle_hidden: false,
            music: true,
            music_volume: 1.0,
            menu_music: true,
            menu_music_volume: 1.0,
            movie_fit: false,
            sound_levels: rogue_reborn::sound::Levels::default(),
            sound_extras: rogue_reborn::sound::Extras::default(),
            room_reverb: true,
            room_echo_level: "full",
            sound_hrtf: true,
            hrtf_low_angle: rogue_reborn::sound::HRTF_LOW_ANGLE,
            max_sounds: false,
            music_mission: 0,
            smoke_cloud: false,
            doors_stop_blasts: false,
            fluid_doors: false,
            pad_pointer: true,
            cam3p_modern: false,
            cam3p_back: rogue_reborn::cam3p::DEFAULT_BACK,
            cam3p_up: rogue_reborn::cam3p::DEFAULT_UP,
            cam3p_side: rogue_reborn::cam3p::DEFAULT_SIDE,
            cam3p_left: false,
            cam3p_active: false,
            zoom_hold: false,
            throw_to_gun: false,
            pad_dpad_zoom: false,
            aim_steps: AimSteps::default(),
            show_tooltips: true,
            disable_default: [false; 4],
            death_fall_speed: "1",
            fog_distance: "1",
            handling: "original",
            modern_view: false,
            fire_mode_announce: false,
            hunt_safe_distance: "0",
            bullet_holes: rogue_reborn::impact::MOST_HOLES,
            detail_level: 2,
            rate_of_fire: 0,
            always_run: false,
            auto_targeting: true,
            auto_aim_key: None,
            mouse_look: true,
            invert_mouse: false,
            action_display: 0,
            view_started: false,
            unlimited_practice: false,
            leaf_concealment: false,
            body_clearance: true,
            hostages_hold_back: true,
            map_zoom: rogue_reborn::map_view::NORMAL_ZOOM,
            use_action_gamma: true,
            projected_textures: true,
            mission_gore_off: false,
            show_weatherfx: true,
            retain_gun_models: true,
            lod_skip: false,
            mip_skip: false,
            texture_filtering: rogue_reborn::texture_options::DEFAULT_FILTERING,
            video_resolution: "",
            particle_fountains: 12,
            darkmaps: false,
            antialiased_fonts: true,
            hunt_uncapped: false,
            hunt_teams: false,
            team_room_entry: false,
            hear_through_walls: false,
            walk_to_any_sound: false,
            footsteps_heard: false,
            panic_to_cover: false,
            room_centre_patrol: false,
            team_wait_arcs: false,
            snipe_anywhere: false,
            team_search_help: "exact",
            team_walk_through: true,
            watch_late_finish: true,
            tactical_maps: false,
            rainbow_ai: "original",
            team_size: "4",
            map_plans: true,
            plan_names: false,
            elite_off: "",
            elite_player_senses: false,
            elite_balance: "recruit",
            elite_night_dark: rogue_reborn::elite_night::DARK_DEFAULT,
            elite_night_hold: 1.0,
            r_navmesh: 0,
            r_cover: false,
            r_sightings: false,
            nav_goal: None,
            gestures: Gestures::default(),
            zoom_factor: 1.0,
            fog: true,
            night: false,
            dynamic_lighting: true,
            character_shadows: true,
            blood: true,
            dynamic_blast_light: false,
            flash_wash: false,
            hostage_flash: false,
            effective_flashes: false,
            fx_extras: false,
            blast_whiteout: false,
            near_miss_whiz: false,
            corpse_wounds: false,
            casings: false,
            results_stats: false,
            lan_hunt: true,
            hitch_ms: rogue_reborn::hitch::DEFAULT_BUDGET_MS,
            gamma: rogue_reborn::lighting::DEFAULT_GAMMA,
            language: 0,
            reticle_set: "default",
            crosshair_bloom: rogue_reborn::reticle::BLOOM_SPLIT,
        }
    }
}

// Builds the console. It registers a cvar for each setting in Toggles and installs the
// default bindings.
/// The choices of `menu_scale`
pub const MENU_SCALE_NAMES: [&str; 2] = ["original", "large"];
/// How the options window shows each of `death_fall_speed`'s values (`DEATH_FALL_SPEEDS`)
pub const DEATH_FALL_SPEED_NAMES: [&str; 4] = ["1x", "1.5x", "2x", "3x"];
/// The values of `fog_distance`: how many times as far as the mission says the fog starts and ends
pub const FOG_DISTANCES: [&str; 4] = ["1", "1.5", "2", "3"];
/// How the options window shows each of `fog_distance`'s values (`FOG_DISTANCES`)
pub const FOG_DISTANCE_NAMES: [&str; 4] = ["1x", "1.5x", "2x", "3x"];
/// How the options window shows each of `room_echo_level`'s values (`reverb::ECHO_LEVELS`)
pub const ROOM_ECHO_LEVEL_NAMES: [&str; 3] = ["full", "half", "quarter"];
/// The original's DETAIL LEVEL list
pub const DETAIL_LEVEL_NAMES: [&str; 3] = ["low", "medium", "high"];
/// The names of what a mission starts with on screen
const ACTION_DISPLAY_NAMES: [&str; 3] = ["bar", "map_ammo", "none"];
/// The names of the map's starting scales, in the order of `map_view::ZOOM_CHOICES`
const MAP_ZOOM_NAMES: [&str; 5] = ["max_in", "in", "normal", "out", "max_out"];
/// The original's PREFERRED RATE OF FIRE list
pub const RATE_OF_FIRE_NAMES: [&str; 4] = ["auto", "burst", "single", "safety"];
/// The original's TEXTURE FILTERING list
pub const TEXTURE_FILTERING_NAMES: [&str; 6] = ["nearest", "linear", "mip_nearest", "mip_linear", "linear_mip_nearest", "linear_mip_linear"];
/// How the options window shows each of `hunt_safe_distance`'s values (`mission::SAFE_DISTANCES`)
// par+: elite_balance, how its values are shown
pub const ELITE_BALANCE_NAMES: [&str; 3] = ["off", "Recruit only", "all levels"];
pub const HUNT_SAFE_DISTANCE_NAMES: [&str; 4] = ["off", "10 m", "20 m", "30 m"];

pub fn console(toggles: &mut Toggles) -> Console<Toggles> {
    let mut c = Console::default();
    c.add_cvar(Cvar::bool("r_textured", "draw the textures, or only the wireframe", true, |t: &mut Toggles| &mut t.textured));
    c.add_cvar(Cvar::bool("r_fog", "the mission's distance fog (the original's ShowFog)", true, |t: &mut Toggles| &mut t.fog).archived().original());
    c.add_cvar(Cvar::bool("r_dynamiclighting", "light the characters by the level's lights (the original's DynamicLighting); off, they are a flat half grey", true, |t: &mut Toggles| &mut t.dynamic_lighting).archived().original());
    c.add_cvar(Cvar::bool("blood", "blood: the wound on a body that is hit, the drops it sheds and the pool that spreads under a corpse (the original's GoreOn, on by default)", true, |t: &mut Toggles| &mut t.blood).archived().original());
    c.add_cvar(Cvar::bool("character_shadows", "the foot shadows under the characters (the original's CharacterShadows)", true, |t: &mut Toggles| &mut t.character_shadows).archived().original());
    c.add_cvar(Cvar::bool("fx_extras", "extra debris that is ours: a blast also throws a wave of dust, burning fragments, embers, chips and glints of casing, a bullet hit splinters, chips, sparks and dust in place of the original's smoke, grains, chips and sparks, and a hit on a body stains the wall behind it (an addition, off by default; the original's own blast effects show either way)", false, |t: &mut Toggles| &mut t.fx_extras).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("lan_hunt", "a terrorist hunt played together on a network shows the terrorists left at the top of the view, and says when the hunt is won (ours)", true, |t: &mut Toggles| &mut t.lan_hunt).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("results_stats", "the results file the launcher reads also holds each man's hits by body part, first contact, time alive, flashbangs and the men they stunned, charges set and doors breached, and the mission's timeline of kills, wounds, objectives and deaths (an addition, off by default: the game's own results show none of it)", false, |t: &mut Toggles| &mut t.results_stats).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("casings", "spent casings: 0 draws the original's (thrown from the hand, gone within a second and a half), 1 ours (from the gun's ejector, bouncing and lying on the floor a while); none at DETAIL LEVEL low", false, |t: &mut Toggles| &mut t.casings).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("flash_wash", "a flashbang not looked at that goes off in sight washes the view pale for a moment (an addition, off by default)", false, |t: &mut Toggles| &mut t.flash_wash).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hostage_flash", "a flashbang also stuns a hostage who is up, as it does a terrorist (an addition, off by default: in the original a flash leaves a conscious hostage unaffected; a game played alone only)", false, |t: &mut Toggles| &mut t.hostage_flash).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("effective_flashes", "a terrorist a flashbang reaches can neither see, hear nor fire until it wears off, 3 to 5 seconds (an addition, off by default: in the original it goes on firing with a wider spread; a game played alone only)", false, |t: &mut Toggles| &mut t.effective_flashes).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("blast_whiteout", "a near blast shakes, dazzles and rings more than the original's: the view shakes, squints and whites out, the head is knocked, the ears ring and thump and the sound dulls (an addition, off by default)", false, |t: &mut Toggles| &mut t.blast_whiteout).archived().enhancement("0", "0"));
    c.add_cvar(Cvar::bool("near_miss_whiz", "a bullet from a terrorist that passes close by you without hitting you whizzes (an addition: the original plays no sound for a near miss; off by default)", false, |t: &mut Toggles| &mut t.near_miss_whiz).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("corpse_wounds", "a bullet that crosses a dead body leaves a wound on it where it went in (an addition, off by default)", false, |t: &mut Toggles| &mut t.corpse_wounds).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("dynamic_blast_light", "blasts and muzzle flashes light the world and the characters near them (an addition: the original relights nothing, its flashes are sprites)", false, |t: &mut Toggles| &mut t.dynamic_blast_light).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::float("hitch_ms", "Log frames longer than this many milliseconds, with where their time went. Set to 0 to turn off hitch events. Frame summaries continue.", rogue_reborn::hitch::DEFAULT_BUDGET_MS, (0.0, 10000.0), false, |t: &mut Toggles| &mut t.hitch_ms).archived().enhancement("0", "50"));
    c.add_cvar(Cvar::float("gamma", "ACTION GAMMA, how bright the 3D world is drawn: below 1 darkens, above 1 brightens", rogue_reborn::lighting::DEFAULT_GAMMA, (0.1, 3.0), false, |t: &mut Toggles| &mut t.gamma).archived().original());
    c.add_cvar(Cvar::int("language", "the language, as Black Ops's language tool sets it: the game reads that language's fonts (fontsXX.fdf; English the plain file, and English where a language has none)", 0, |_| rogue_reborn::gamedata::LANGUAGES.len(), |t: &mut Toggles| &mut t.language).choices(&rogue_reborn::gamedata::LANGUAGE_NAMES).archived().original()
        .on_change(|t| {
            rogue_reborn::gamedata::set_language(t.language);
            Some(format!("language {}: the game's fonts follow it", rogue_reborn::gamedata::LANGUAGE_NAMES[t.language]))
        }));
    c.add_cvar(Cvar::pick("reticle_set", "the reticle set, as Black Ops's reticle tool sets it: default (the game's own files) or the name of a set in the install's rets folder, whose files replace the game's reticles and their pictures; a saved name the install no longer has is left at default", "default", rogue_reborn::gamedata::reticle_choices, |t: &mut Toggles| &mut t.reticle_set).archived().original()
        .on_change(|t| {
            rogue_reborn::gamedata::set_reticle_set(Some(t.reticle_set).filter(|n| *n != "default"));
            Some(format!("reticle set {}", t.reticle_set))
        }));
    c.add_cvar(Cvar::int("crosshair_bloom", "how a crosshair made in the launcher (Kenney or Custom) shows the spread as you move and fire: 0 or markers (its picture stays and only its moving markers open, as the game's own), 1 or split (it comes apart into its pieces, each moving out). The game's own reticles and the sets in rets always keep their markers", rogue_reborn::reticle::BLOOM_SPLIT, |_| rogue_reborn::reticle::BLOOMS.len(), |t: &mut Toggles| &mut t.crosshair_bloom).choices(&rogue_reborn::reticle::BLOOMS).archived().enhancement("markers", "split"));
    c.add_cvar(Cvar::bool("r_sky", "draw the level's sky (the original's ShowSky)", true, |t: &mut Toggles| &mut t.sky).archived().original());
    c.add_cvar(Cvar::bool("cl_lagmeter", "show the lag meter on a server", false, |t: &mut Toggles| &mut t.lag_meter));
    c.add_cvar(Cvar::bool("r_portals", "outline the portals between rooms", false, |t: &mut Toggles| &mut t.show_portals));
    c.add_cvar(Cvar::int("r_spritemode", "how the soft sprites are drawn", 0, |_| SPRITE_MODES.len(), |t: &mut Toggles| &mut t.sprite_mode)
        .on_change(|t| Some(format!("sprite mode {}: {}", t.sprite_mode, SPRITE_MODES[t.sprite_mode]))));
    c.add_cvar(Cvar::bool("r_rooms", "color each room and report the rooms the player is in", false, |t: &mut Toggles| &mut t.room_debug).on_change(|t| {
        t.last_rooms.clear();
        None
    }));
    c.add_cvar(Cvar::bool("r_collisions", "draw the collision geometry", false, |t: &mut Toggles| &mut t.show_collisions));
    c.add_cvar(Cvar::bool("r_hitboxes", "draw the characters' hitboxes", false, |t: &mut Toggles| &mut t.show_hitboxes));
    c.add_cvar(Cvar::bool("r_blink", "let the characters blink", true, |t: &mut Toggles| &mut t.blink_enabled));
    c.add_cvar(Cvar::int("r_planlevel", "the planning level shown", 0, |t| t.planning_levels, |t: &mut Toggles| &mut t.planning_level_index));
    c.add_cvar(Cvar::float("sensitivity", "mouse look, in degrees per cursor unit", 0.1, (0.0, 10.0), true, |t: &mut Toggles| &mut t.sensitivity).archived().original());
    c.add_cvar(Cvar::float("fov", "the world's field of view in degrees across at 4:3; a wider screen sees more across", rogue_reborn::fov::DEFAULT_FOV, rogue_reborn::fov::FOV_RANGE, false, |t: &mut Toggles| &mut t.fov).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_fov", "the held gun's own field of view, as fov is given", 54.0, (30.0, 110.0), false, |t: &mut Toggles| &mut t.viewmodel_fov).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_x", "moves the gun to the right of its place, in view units (about a centimetre)", VIEWMODEL_OFFSET.x, (-60.0, 60.0), false, |t: &mut Toggles| &mut t.viewmodel_x).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_y", "moves the gun up from its place, in view units", VIEWMODEL_OFFSET.y, (-60.0, 60.0), false, |t: &mut Toggles| &mut t.viewmodel_y).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_z", "moves the gun forward from its place, in view units", VIEWMODEL_OFFSET.z, (-30.0, 200.0), false, |t: &mut Toggles| &mut t.viewmodel_z).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::bool("viewmodel_ads", "aiming brings the gun to the middle of the view (off: it stays at the hip)", false, |t: &mut Toggles| &mut t.viewmodel_ads).archived().enhancement("0", "0"));
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::bool("viewmodel_arms", "draw first-person arms holding a gun from the gun catalog in place of the Black Ops model (an addition: the original has none; needs the converted addons/arms folder, and any weapon the catalog does not map keeps its Black Ops model; off by default until the models have proper hand rigs)", false, |t: &mut Toggles| &mut t.viewmodel_arms).archived().enhancement("0", "0")
        .on_change(|t| (t.viewmodel_arms && !rogue_reborn::viewarms::Addon::present()).then(|| format!("viewmodel_arms: there is no {} folder, so the bare gun is drawn", rogue_reborn::viewarms::ADDON_DIR))));
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_arms_fov", "the field of view the pack's arms and gun are drawn in with viewmodel_arms, as fov is given", ARMS_FOV, (30.0, 130.0), false, |t: &mut Toggles| &mut t.viewmodel_arms_fov).archived().enhancement("100", "100"));
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_yaw", "turns the gun in toward the middle from its place, in degrees", VIEWMODEL_OFFSET.yaw, (-45.0, 45.0), false, |t: &mut Toggles| &mut t.viewmodel_yaw).archived().original());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_pitch", "lifts the gun's barrel from its place, in degrees", VIEWMODEL_OFFSET.pitch, (-45.0, 45.0), false, |t: &mut Toggles| &mut t.viewmodel_pitch).archived().original());
    c.add_cvar(Cvar::float("aim_fov_scale", "how much of both fields of view is left when aiming (holding +walk)", 1.0, (0.25, 1.0), false, |t: &mut Toggles| &mut t.aim_fov_scale).archived().enhancement("1", "0.8"));
    c.add_cvar(Cvar::float("aim_time", "seconds to bring the gun up to aim, and to lower it", 0.15, (0.0, 2.0), true, |t: &mut Toggles| &mut t.aim_time).archived().enhancement("0.15", "0.15"));
    c.add_cvar(Cvar::float("aim_assist", "aim assist on a pad: 0 off, 1 low, 2 medium, 3 high; a shot near a terrorist goes to his chest", 2.0, (0.0, 3.0), false, |t: &mut Toggles| &mut t.aim_assist).archived().enhancement("0", "2"));
    c.add_cvar(Cvar::float("hud_scale", "the HUD's size, 1 being the original's proportion at 640x480", 1.0, rogue_reborn::hud_modern::HUD_SIZES, false, |t: &mut Toggles| &mut t.hud_scale).archived().original());
    c.add_cvar(Cvar::bool("movie_fit", "the movies are drawn as large as the display takes them, their shape kept (off: at their own size in the middle, as the original)", false, |t: &mut Toggles| &mut t.movie_fit).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::int("menu_scale", "how large the quick menu and the windows over a game are: 0 or original (as large as in the original at its VIDEO RESOLUTION, shown on this display), 1 or large (as large as the main menu is drawn)", 0, |_| MENU_SCALE_NAMES.len(), |t: &mut Toggles| &mut t.menu_scale).choices(&MENU_SCALE_NAMES).archived().enhancement("original", "large"));
    c.add_cvar(Cvar::bool("quick_restart", "the quick menu (Esc) gets a RESTART MISSION button below ABORT MISSION: after its confirm the mission starts again from its start with the same plan, team and kit, as the debriefing's RETRY ACTION does (an addition: the original's quick menu has no such button; off by default)", false, |t: &mut Toggles| &mut t.quick_restart).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::int("testrun_card_size", "how large the test run's card is drawn: 100%, 125% or 150% (by its number, 0 to 2, or its name)", 0, |_| crate::testrun_card::SIZES.len(), |t: &mut Toggles| &mut t.testrun_card_size).choices(&crate::testrun_card::SIZE_NAMES).archived().enhancement("100%", "100%"));
    c.add_cvar(Cvar::int("view_level", "the size of the 3D view, 0 to 8 for the original's levels 1 to 9 (8 is level 9, the whole window with the map and the ammo in its corners and no panel) and 9 for the whole window alone; the view starts at level 8, or where action_display puts it; viewsize steps it by levels; with the modern HUD the view is the whole window", rogue_reborn::viewport::setting_of_level(rogue_reborn::viewport::DEFAULT_LEVEL), |_| rogue_reborn::viewport::MAX_LEVEL as usize, |t: &mut Toggles| &mut t.view_level).original());
    c.add_cvar(Cvar::int("action_page", "which page the original's strip shows: 0 or member (the small map, the inventory window and the member page), 1 or maps (the teams' maps in their place), 2 or orders (the orders page's buttons in their place); the actionbar command flips it, and it starts on the member page each mission", 0, |_| rogue_reborn::strip::page::PAGE_NAMES.len(), |t: &mut Toggles| &mut t.action_page).choices(&rogue_reborn::strip::page::PAGE_NAMES).original());
    c.add_cvar(Cvar::pick("camera_follow", "how the third-person camera follows the man: classic (the slow glide, the same at any frame rate) or close (it keeps up with him)", "classic", || &["classic", "close"], |t: &mut Toggles| &mut t.camera_follow).archived().enhancement("classic", "close"));
    c.add_cvar(Cvar::int("hud_style", "which HUD is drawn: 0 or modern (corner panels, drawn at the screen's height), 1 or original (the original's text lines)", 0, |_| rogue_reborn::hud_modern::STYLE_NAMES.len(), |t: &mut Toggles| &mut t.hud_style).choices(&rogue_reborn::hud_modern::STYLE_NAMES).archived().enhancement("original", "modern"));
    c.add_cvar(Cvar::pick("hud_look", "the HUD LOOK last picked on the settings pages: modern, original or large (auto: none picked, it is worked out from the HUD's settings)", "auto", || &LOOK_WORDS, |t: &mut Toggles| &mut t.hud_look).archived().enhancement("auto", "auto"));
    c.add_cvar(Cvar::pick("hud_strip", "how the original HUD's strip stands over the view: overlay (in one piece), split (the map at the left, the teams at the right, the rest in the middle) or compact (without the member page)", "overlay", || &LAYOUT_NAMES, |t: &mut Toggles| &mut t.hud_strip).aliases(&LAYOUT_ALIASES).archived().enhancement("overlay", "overlay"));
    c.add_cvar(Cvar::float("hud_strip_scale", "the size of the strip over a full view (hud_strip overlay, split or compact), 1 being as large as the original's strip on this screen", 1.0, SCALE_RANGE, false, |t: &mut Toggles| &mut t.hud_strip_scale).archived().enhancement("1", "1"));
    c.add_cvar(Cvar::float("hud_strip_opacity", "how solid the strip over a full view is (hud_strip overlay, split or compact), 1 hiding the view behind it", 1.0, OPACITY_RANGE, false, |t: &mut Toggles| &mut t.hud_strip_opacity).archived().enhancement("1", "1"));
    c.add_cvar(Cvar::int("sensor_panel", "the round heartbeat-sensor screen (ours): auto shows it with the modern HUD only; the original shows the sensor's finds on its map", 0, |_| rogue_reborn::hud_modern::SENSOR_PANEL_NAMES.len(), |t: &mut Toggles| &mut t.sensor_panel).choices(&rogue_reborn::hud_modern::SENSOR_PANEL_NAMES).archived().enhancement("off", "auto"));
    c.add_cvar(Cvar::bool("hud_panels", "draw coloured team boxes behind the modern HUD's blocks (off: the bare text and pictures)", true, |t: &mut Toggles| &mut t.hud_panels).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hud_waypoints", "show the next point of your team's plan on the modern HUD: a dot on the point, an arrow at the screen's edge when it is out of view", true, |t: &mut Toggles| &mut t.hud_waypoints).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hud_waypoint_action", "say the point's action with its dot (WAIT ALPHA, BREACH; an addition: the stock game draws none)", true, |t: &mut Toggles| &mut t.hud_waypoint_action).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hud_classic_waypoints", "show the next point of your team's plan over the original HUD's view as well, as the modern HUD does (hud_waypoint_action says its action; an addition: the stock game draws none)", false, |t: &mut Toggles| &mut t.hud_classic_waypoints).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hud_context_icon", "show what the use key would do (open a door, climb a ladder, take a hostage along) in the bottom middle box of the modern HUD", true, |t: &mut Toggles| &mut t.hud_context_icon).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hud_map", "show the strip's small tactical map on the modern HUD, with its zoom and full-map keys (off by default)", false, |t: &mut Toggles| &mut t.hud_map).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::int("hud_stance", "the stance the modern HUD's figure shows: 0 or auto (yours), stand, crouch, prone (the game has no prone yet: this is how its figure is looked at)", 0, |_| 4, |t: &mut Toggles| &mut t.hud_stance).choices(&["auto", "stand", "crouch", "prone"]));
    c.add_cvar(Cvar::pick("hud_dev", "the frame rate readout at the top right of either HUD: off, fps (the number alone), compact (average and slowest frame) or full (every row)", "off", || &rogue_reborn::perf_panel::MODE_NAMES, |t: &mut Toggles| &mut t.hud_dev).choices(&rogue_reborn::perf_panel::MODE_CHOICES).aliases(&rogue_reborn::perf_panel::MODE_ALIASES).archived().enhancement("off", "off"));
    c.add_cvar(Cvar::float("hud_max_aspect", "how wide the modern HUD's side blocks may spread, as width over height: 1.778 keeps them in a centred 16:9 area on an ultrawide window, 6 puts them at the window's real corners", rogue_reborn::hud_modern::DEFAULT_MAX_ASPECT, rogue_reborn::hud_modern::MAX_ASPECT_RANGE, false, |t: &mut Toggles| &mut t.hud_max_aspect).archived().enhancement("1.7777778", "1.7777778"));
    c.add_cvar(Cvar::bool("music", "play music: the mission's tracks and the sting of your operative going down (data/sound/music), the debrief's CD track, and with music_mission soundtrack the CD tracks of the music folder", true, |t: &mut Toggles| &mut t.music).archived().original());
    c.add_cvar(Cvar::float("music_volume", "how loud the music is, 0 to 1, next to the master volume", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.music_volume).archived().original());
    c.add_cvar(Cvar::bool("menu_music", "play the menus' music (the original's MENU MUSIC)", true, |t: &mut Toggles| &mut t.menu_music).archived().original());
    c.add_cvar(Cvar::float("menu_music_volume", "how loud the CD tracks are (the menus', the debriefing's, the soundtrack's), 0 to 1 (an addition: the original plays them at full, with no slider)", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.menu_music_volume).archived().enhancement("1", "1"));
    c.add_cvar(Cvar::bool("master_sound", "play sound at all (the original's MASTER SOUND, with master_sound_volume)", true, |t: &mut Toggles| &mut t.sound_levels.master.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("master_sound_volume", "how loud sound is overall, 0 to 1 (MASTER SOUND's slider)", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.master.volume).archived().original());
    c.add_cvar(Cvar::bool("ambient_sound", "play the rooms' ambient loops and spot sounds (the original's AMBIENT SOUND)", true, |t: &mut Toggles| &mut t.sound_levels.ambient.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("ambient_sound_volume", "how loud the ambient sound is, 0 to 1", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.ambient.volume).archived().original());
    c.add_cvar(Cvar::bool("gunshot_sound", "play the guns' shots (the original's GUNSHOT SOUND)", true, |t: &mut Toggles| &mut t.sound_levels.gunshot.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("gunshot_sound_volume", "how loud the gunshots are, 0 to 1", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.gunshot.volume).archived().original());
    c.add_cvar(Cvar::bool("footstep_sound", "play footsteps (the original's FOOTSTEP SOUND)", true, |t: &mut Toggles| &mut t.sound_levels.footstep.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("footstep_sound_volume", "how loud footsteps are, 0 to 1", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.footstep.volume).archived().original());
    c.add_cvar(Cvar::bool("radio_sound", "play your team's radio chatter (the original's RADIO CHATTER SOUND)", true, |t: &mut Toggles| &mut t.sound_levels.radio.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("radio_sound_volume", "how loud the radio chatter is, 0 to 1", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.radio.volume).archived().original());
    c.add_cvar(Cvar::bool("shell_sound", "play the sounds of the menus, the briefing and the quick menu (the original's SHELL SOUND)", true, |t: &mut Toggles| &mut t.sound_levels.interface.on).archived().on_change(sound_off_stores_zero).original());
    c.add_cvar(Cvar::float("shell_sound_volume", "how loud the menus' sounds are, 0 to 1", 1.0, (0.0, 1.0), false, |t: &mut Toggles| &mut t.sound_levels.interface.volume).archived().original());
    c.add_cvar(Cvar::bool("max_sounds", "USE MAXIMAL SOUNDS: twice as many 3D voices at once, 12 and 12 in the two pools instead of 6 and 6 (read when a mission starts, not when it is changed)", false, |t: &mut Toggles| &mut t.max_sounds).archived().original());
    c.add_cvar(Cvar::bool("room_reverb", "each room has the reverb its mission names for it (EAXRooms), from the preset table in addons/sound; without the table there is none", true, |t: &mut Toggles| &mut t.room_reverb).archived().original());
    c.add_cvar(Cvar::bool("sound_hrtf", "3D headphone sound: each 3D sound is heard as a head hears it from where it is (each ear its own filter and delay, from the data set in addons/hrtf), as Black Ops ships its sound for stereo output; off, or without the data set, it is panned between the ears", true, |t: &mut Toggles| &mut t.sound_hrtf).archived().original());
    c.add_cvar(Cvar::float("hrtf_low_angle", "with 3D headphone sound, how far below ear level (in degrees) a sound is heard from: lower sounds are heard from this angle, as loud and as clear, so a blast at your feet keeps its highs (an addition: the original takes every sound from where it is, 90; on by default at 20)", rogue_reborn::sound::HRTF_LOW_ANGLE, (0.0, 90.0), false, |t: &mut Toggles| &mut t.hrtf_low_angle).archived().enhancement("90", "20"));
    c.add_cvar(Cvar::bool("sound_soft_edge", "a sound eases out over the last quarter of its range instead of stopping at its end (an addition: the original mutes it there; off by default)", false, |t: &mut Toggles| &mut t.sound_extras.soft_edge).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("sound_doppler", "a sound moving toward or away from you rises or falls in pitch (an addition: the original has no Doppler shift; off by default)", false, |t: &mut Toggles| &mut t.sound_extras.doppler).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::pick("room_echo_level", "how loud the rooms' echo is: full (as the game ships it), half (half as loud) or quarter (a quarter as loud); only the echo changes, not the sounds (an addition: the original plays it full)", "full", || &rogue_reborn::reverb::ECHO_LEVELS, |t: &mut Toggles| &mut t.room_echo_level).choices(&ROOM_ECHO_LEVEL_NAMES).archived().enhancement("full", "full"));
    c.add_cvar(Cvar::bool("room_reverb_fade", "the room's reverb fades over a second and a half when you move to another room instead of switching (an addition: the original switches; off by default)", false, |t: &mut Toggles| &mut t.sound_extras.room_fade).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::int("music_mission", "what plays in a mission: 0 or original (a short track now and then, a sting when your operative goes down), 1 or soundtrack (the CD as well, one track after another)", 0, |_| rogue_reborn::music::MISSION_MUSIC_NAMES.len(), |t: &mut Toggles| &mut t.music_mission).choices(&rogue_reborn::music::MISSION_MUSIC_NAMES).archived().enhancement("original", "soundtrack"));
    c.add_cvar(Cvar::bool("pad_analog_walk","how far the pad's left stick is pushed sets how fast you walk: a light push creeps, a full one walks, and run stays on its button (the original walks at one pace)", false, |t: &mut Toggles| &mut t.pad_analog_walk).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("lean_move","walk while leaning, as newer tactical shooters let you (the original stands you still)", false, |t: &mut Toggles| &mut t.lean_move).archived().enhancement("0", "1"));
    // par+: hostages_hold_back
    c.add_cvar(Cvar::bool("hostages_hold_back", "a hostage who has closed up on the man he follows stays where he is until that man is 225 units off; off, he follows again beyond 120 once the man stands (on by default)", true, |t: &mut Toggles| &mut t.hostages_hold_back).archived().enhancement("0", "1"));
    // par+: body_clearance
    c.add_cvar(Cvar::bool("body_clearance", "living men stand clear of walls, and a bullet does not count on a limb or gun that a wall or a shut door cuts off from its man (an addition; on by default)", true, |t: &mut Toggles| &mut t.body_clearance).archived().enhancement("0", "1"));
    // par+: leaf_concealment
    c.add_cvar(Cvar::bool("leaf_concealment", "bullets go through leaves and bushes, which still hide a man: both sides see through their gaps; trunks stop bullets as ever (an addition; off by default)", false, |t: &mut Toggles| &mut t.leaf_concealment).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("friendly_fire", "bullets and grenades hurt and kill your teammates, as in the original (off: they pass through)", true, |t: &mut Toggles| &mut t.friendly_fire).archived().original());
    // par+: man_down
    c.add_cvar(Cvar::pick("man_down", "when an operative falls: off, voice (a teammate calls man down) or lines (the call, and playing alone a kill feed line that names him, A TERRORIST SHOT ..., and a status line, KILLED BY ..., Friendly fire: ... down); an addition: the original has no such call, and playing alone only the team status lights, OUT OF ACTION and the debriefing show a fall; a server's game says its own lines either way", "off", || &MAN_DOWN, |t: &mut Toggles| &mut t.man_down).choices(&MAN_DOWN_NAMES).archived().enhancement("off", "lines"));
    c.add_cvar(Cvar::bool("team_room_entry", "after a flashbang, frag or breach order the team goes into the room, each operative to a sector of it, as the original's room clear does (an addition: the original's order ends with the bang and the team goes back to what it did before; off by default)", false, |t: &mut Toggles| &mut t.team_room_entry).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hear_through_walls", "terrorists also hear gunfire, blasts and hits through walls, faintly, within half of how far each carries (an addition: the original's sound reaches them only along the rooms, through doorways; footsteps and doors never go through walls; off by default)", false, |t: &mut Toggles| &mut t.hear_through_walls).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("walk_to_any_sound", "terrorists go to see any sound they hear, and give the walk up after 10 seconds (an addition: the original's look toward a sound first, then take cover and hold, or go to see it only when their orders say to investigate inside their zones; off by default)", false, |t: &mut Toggles| &mut t.walk_to_any_sound).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("footsteps_heard", "terrorists hear the footsteps of you and your teammates, and take notice of them (an addition; off by default)", false, |t: &mut Toggles| &mut t.footsteps_heard).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("panic_to_cover", "a terrorist panicking badly runs to the nearest cover that hides him from the threat, away from it (an addition: the original sends every such terrorist on a level to one fixed spot; off by default)", false, |t: &mut Toggles| &mut t.panic_to_cover).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("room_centre_patrol", "terrorists patrolling their zones walk to the middle of one room after another and pause there 3 seconds (an addition: the original's walk from spot to spot of each room's floor, up to four spots an area, and stop to glance about where the way is clear; off by default)", false, |t: &mut Toggles| &mut t.room_centre_patrol).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("snipe_anywhere", "a Snipe order with no point to aim at, and the \"snipe here\" order, send the team to take its post where the leader stands and cover what it sees along the way you face, with the scope up on anyone in sight (an addition: the original's Snipe needs a point to aim at; off by default)", false, |t: &mut Toggles| &mut t.snipe_anywhere).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("team_wait_arcs", "a teammate with nothing to look at faces the arc of its rank (the squad's front, the roomier side, the rear) instead of keeping the way it faces, as the original's does (an addition; off by default)", false, |t: &mut Toggles| &mut t.team_wait_arcs).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::pick("team_search_help", "help for a team that searches for the last terrorists: off, rough (once it has gone round again with five or fewer up, or cannot reach an area, it is told each one's room and the rooms next to it, and clears those first) or exact (rough, and with two or fewer up it knows where each is and goes to him first); an addition: the original's search has no such help; the search says when it uses it", "exact", || &rogue_reborn::sim::squad::SEARCH_HELP, |t: &mut Toggles| &mut t.team_search_help).choices(&rogue_reborn::sim::squad::SEARCH_HELP_NAMES).archived().enhancement("off", "exact"));
    c.add_cvar(Cvar::bool("team_walk_through", "teammates the AI plays walk through each other, so that large squads do not jam in doors and halls, and step apart where two stop on one spot (an addition: the original's men are solid to each other)", true, |t: &mut Toggles| &mut t.team_walk_through).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("watch_late_finish", "in watch mode, once every team has carried out its plan and the mission is not over, the teams go on by themselves: they search for the terrorists left, fetch the hostages and take them to the extraction zone (an addition: the original's teams stand where their plans end)", true, |t: &mut Toggles| &mut t.watch_late_finish).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::pick("rainbow_ai", "how your teammates think: original (the game's own bot, as before) or elite (ours: they see by the terrorists' own rules, choose the most dangerous terrorist first, fire when a shot can hit, watch doorways and corners on the move, take cover, reload covered, clear rooms as a team; each operative's stats from the game's files shape them; off by default)", "original", || &rogue_reborn::sim::squad::RAINBOW_AI_NAMES, |t: &mut Toggles| &mut t.rainbow_ai).archived().enhancement("original", "elite"));
    c.add_cvar(Cvar::bool("map_plans", "on: a mission's plan lists also offer the plans of the same map made for its other mission types; off: only the mission's own plans (an addition: the original lists a mission's own only; on by default)", true, |t: &mut Toggles| &mut t.map_plans).archived().enhancement("0", "1")
        .on_change(|t| {
            rogue_reborn::plan::maps::set_on(t.map_plans);
            None
        }));
    c.add_cvar(Cvar::bool("plan_names", "on: the planning's LOAD/SAVE window opens on the plan being worked on, or on a ready name for a new one; SAVE asks before it writes over another plan, X or Insert gives a new name, and the version before a save is kept in plan-backups (an addition: the original starts on the first plan of the list and writes over any plan with no question; off by default)", false, |t: &mut Toggles| &mut t.plan_names).archived().enhancement("0", "1")
        .on_change(|t| {
            rogue_reborn::shell::plan_pages::set_names_on(t.plan_names);
            None
        }));
    c.add_cvar(Cvar::pick("team_size", "how many operatives a team holds: 4 (as the original), 5 or 6; with 5 or 6 the mission roster holds four teams of that size, and the planning pages and the team member page share the four's room among them (an addition: the original's teams hold four)", "4", || &rogue_reborn::plan::TEAM_SIZES, |t: &mut Toggles| &mut t.team_size).choices(&rogue_reborn::plan::TEAM_SIZES).archived().enhancement("4", "6")
        .on_change(|t| {
            rogue_reborn::plan::set_team_size(t.team_size);
            None
        }));
    c.add_cvar(Cvar::text("elite_off", "elite behaviours to leave out, for measuring (ours): any of sight hearing targets fire watch react cover reload mate lanes roles entries shooter stun friends push handling clearwait reach farstop doorguard alert coverlead routeentry searchentry; fire off gives the original's burst rhythm and fire modes; stun off lets a flash stun operatives as the original's does; push off lets an engaged member stop to fire again; handling off lets the handling setting decide (elite is otherwise modern); clearwait off lets a team go on at once after an entry; reach off stops the contacts beyond the terrorists' sight under the open sky; farstop off keeps a team on its plan from stopping for them; doorguard off leaves a room step's thrower at his grenade with a man in the doorway; alert off stops mates looking where a man of ours was hit from; coverlead off sends a room entry in by the team's list, with no one man watching the opening; routeentry is off unless named as +routeentry: a team on its plan then takes each doorway from the plan's points and enters rooms of any size under a roof", "", |list| rogue_reborn::sim::squad::Switches::parse(list).map(|_| ()), |t: &mut Toggles| &mut t.elite_off));
        c.add_cvar(Cvar::pick("elite_balance", "which difficulties have terrorists by the difficulty under the elite team: off (none), recruit (Recruit only) or all. On Recruit and Veteran a terrorist takes a moment to notice a man he sees far off and his first shots spread wider, on Recruit he also answers later, and on the hardest difficulty nothing changes (ours; recruit by default)", "recruit", || &rogue_reborn::sim::brain::balance::SETTINGS, |t: &mut Toggles| &mut t.elite_balance).aliases(&[("1", "all"), ("true", "all"), ("0", "off"), ("false", "off")]).choices(&ELITE_BALANCE_NAMES).archived().enhancement("off", "recruit"));
    c.add_cvar(Cvar::bool("elite_player_senses", "whether the player's own sight and hearing feed what the elite team knows (ours; only read under elite; off by default)", false, |t: &mut Toggles| &mut t.elite_player_senses).archived().enhancement("0", "0"));
    c.add_cvar(Cvar::float("elite_night_dark", "under elite, how dark a place must be for an operative to put his night vision on by himself: the mean colour of the light on him is below this, on a level with a night sky or no sky (0 never; under a day sky, never whatever it measures; 0.4 is just above the dark street of the night level CL11, which measures 0.37; ours; the view shows it when you watch him)", 0.4, (0.0, 1.0), false, |t: &mut Toggles| &mut t.elite_night_dark).archived().enhancement("0", "0.4"));
    c.add_cvar(Cvar::float("elite_night_hold", "seconds a place must ask for night vision to change before an elite operative changes it, so a light's edge does not flicker it (ours)", 1.0, (0.0, 10.0), false, |t: &mut Toggles| &mut t.elite_night_hold).archived().enhancement("1", "1"));
    c.add_cvar(Cvar::bool("tactical_maps", "build the nav mesh, cover and door maps and keep the team's record of what it sensed, for the coming elite AI and its debug views (ours; changes no play yet; off by default)", false, |t: &mut Toggles| &mut t.tactical_maps).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::int("r_navmesh", "draw the nav mesh of tactical_maps: 0 off, 1 its polygons (coloured by the part of the level they join) and its doorway, ladder, glass and probed links, 2 also the way from your feet to the navgoal point", 0, |_| 3, |t: &mut Toggles| &mut t.r_navmesh));
    c.add_cvar(Cvar::bool("r_cover", "draw the cover points tactical_maps has scanned (green: walls high on two sides or more, yellow: less) and the door edges (frame, wall traces, near corners)", false, |t: &mut Toggles| &mut t.r_cover));
    c.add_cvar(Cvar::bool("r_sightings", "draw the team's contacts from tactical_maps: red seen, orange heard, purple shot from, grey once lost", false, |t: &mut Toggles| &mut t.r_sightings));
    c.add_cvar(Cvar::bool("doors_stop_blasts", "a shut door that still stands keeps a blast and a flash from the men behind it, unless it is blown away by a charge set on it (an addition: in the original only a door that cannot be destroyed, or one the mission jammed, stops a blast; off by default)", false, |t: &mut Toggles| &mut t.doors_stop_blasts).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("fluid_doors", "open doors by any amount: at a door, hold the use key and turn the wheel or move the mouse up and down, or tap the d-pad's up and down; a plain press still opens or shuts it (an addition: off by default)", false, |t: &mut Toggles| &mut t.fluid_doors).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("pad_pointer", "the controller's right stick (and a finger on a Steam Controller's right trackpad) moves a pointer in the menus: RT is the left mouse button and LT the right one; the d-pad, the left stick or a face button brings the ring back (an addition: on by default)", true, |t: &mut Toggles| &mut t.pad_pointer).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("smoke_cloud", "a smoke grenade's cloud also stops the sight of terrorists and teammates, about 6 m across for 30 s (an addition: the original's cloud is drawn only, and blocks nobody's sight; off by default)", false, |t: &mut Toggles| &mut t.smoke_cloud).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("cam3p_modern", "the third-person view (F1, watching) sits over the man's shoulder: the view's middle is what he aims at, aiming brings it closer, walls pull it in (an addition: off keeps the original's camera; a hosted game needs the host to turn it on too)", false, |t: &mut Toggles| &mut t.cam3p_modern).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::float("cam3p_back", "how far behind the head the over-the-shoulder camera sits, in units (at least 30)", rogue_reborn::cam3p::DEFAULT_BACK, (30.0, 400.0), false, |t: &mut Toggles| &mut t.cam3p_back).archived().enhancement("125", "125"));
    c.add_cvar(Cvar::float("cam3p_up", "how far above the head the over-the-shoulder camera sits, in units", rogue_reborn::cam3p::DEFAULT_UP, (-50.0, 150.0), false, |t: &mut Toggles| &mut t.cam3p_up).archived().enhancement("36", "36"));
    c.add_cvar(Cvar::float("cam3p_side", "how far to the side of the head the over-the-shoulder camera sits, in units", rogue_reborn::cam3p::DEFAULT_SIDE, (0.0, 60.0), false, |t: &mut Toggles| &mut t.cam3p_side).archived().enhancement("12", "12"));
    c.add_cvar(Cvar::bool("cam3p_left", "the over-the-shoulder camera sits over the left shoulder (bound to a key with `toggle cam3p_left`; leaning puts it over the leaning side)", false, |t: &mut Toggles| &mut t.cam3p_left).archived().enhancement("0", "0"));
    c.add_cvar(Cvar::pick("death_fall_speed", "how many times as fast as its motion a terrorist's death fall plays: 1, 1.5, 2 or 3, so a body lies still sooner (an addition: the original plays it at 1; hostages and operatives always fall at 1; off by default; a hosted game follows the host's)", "1", || &DEATH_FALL_SPEEDS, |t: &mut Toggles| &mut t.death_fall_speed).choices(&DEATH_FALL_SPEED_NAMES).archived().enhancement("1", "2"));
    c.add_cvar(Cvar::pick("fog_distance", "how many times as far as the mission says its fog starts and ends: 1, 1.5, 2 or 3, so a foggy level is less thick (an addition: the original draws the mission's own distances; 1 by default)", "1", || &FOG_DISTANCES, |t: &mut Toggles| &mut t.fog_distance).choices(&FOG_DISTANCE_NAMES).archived().enhancement("1", "1"));
    c.add_cvar(Cvar::bool("pad_dpad_zoom", "with the pad's aim trigger held, the d-pad's up and down step the zoom in and out, in place of what they do alone (an addition: the original's pad has no such steps; off by default; only your own input)", false, |t: &mut Toggles| &mut t.pad_dpad_zoom).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("throw_to_gun", "after you throw a grenade your primary weapon comes back by itself (an addition: in the original you stay on the grenades, and with none left your hands are empty until you pick something; off by default; only your own input)", false, |t: &mut Toggles| &mut t.throw_to_gun).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("zoom_hold", "the aim button's zoom lasts only while you hold it: pressing steps to the scope's first zoom and letting go returns to the normal view (only the first: a key bound to the zoom command steps on while the aim button is held; the binoculars keep their own zoom) (an addition: the original's button steps on a press and stays zoomed until pressed again; off by default; only your own input)", false, |t: &mut Toggles| &mut t.zoom_hold).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::pick("handling", "how your and your team's guns handle: original (as each gun's file has it) or modern (ours: the spread stays tight up to a walk and only a sprint blooms it, by speed over the ground; a shot opens it half as much and it closes in 0.6 of the time; a wound doubles it; quiet 5.56 and 7.62 rifles hit as the loud ones; frags reach as real ones; terrorists aim as the original; rainbow_ai elite is modern unless elite_off handling; a hosted game follows the host)", "original", || &HANDLINGS, |t: &mut Toggles| &mut t.handling).archived().enhancement("original", "modern"));
    c.add_cvar(Cvar::bool("start_prompt", "a new mission played alone, and a restart, waits, paused, behind the original's prompt \"Press OK to start the mission.\" until OK (as the original's Prompt for Game Start; its DISABLE THIS DIALOG box turns this off). Never in a network game; not in a replay either, where whether the original shows it is not known", true, |t: &mut Toggles| &mut t.start_prompt).archived().original());
    c.add_cvar(Cvar::bool("prompt_execute", "going on from the planning pages' EXECUTE page asks \"Do you wish to continue on to action phase?\" first (the original's Prompt for Execute Plan; the question's DISABLE THIS DIALOG box turns this off)", true, |t: &mut Toggles| &mut t.prompt_execute).archived().original());
    c.add_cvar(Cvar::bool("prompt_default_plan", "going on from the planning pages' INTEL page asks \"Would you like to use HQ's plan for this mission?\" first (the original's Prompt for Default Plan; the question's DISABLE THIS DIALOG box turns this off)", true, |t: &mut Toggles| &mut t.prompt_default_plan).archived().original());
    c.add_cvar(Cvar::bool("require_insertion_point", "on the planning map a team's first waypoint can only be placed inside an insertion zone, when the mission has any (the original's Require Insertion Point option; off: anywhere)", true, |t: &mut Toggles| &mut t.require_insertion_point).archived().original());
    c.add_cvar(Cvar::bool("plan_3d_routes", "the planning map's 3D view shows every team's route, the markers and the recon signs of the shown floor (an addition, off by default: the original's 3D view shows the selected waypoint alone)", false, |t: &mut Toggles| &mut t.plan_3d_routes).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::float("bullet_holes", "how many bullet holes a level keeps before the oldest is replaced (the original's BulletNumber: its BULLET HOLES slider steps it by 20, 0 to 400; 240 as shipped, here 400 to begin with; read when a mission starts, not when it is changed)", rogue_reborn::impact::MOST_HOLES, (0.0, rogue_reborn::impact::MOST_HOLES), false, |t: &mut Toggles| &mut t.bullet_holes).archived().original());
    c.add_cvar(Cvar::int("detail_level", "the original's DETAIL LEVEL: 0 or low, 1 or medium, 2 or high. The options window's list writes that level's preset into the ADVANCED rows when it is picked; the number also counts a destroyed door's pieces (2, 4 or 5) from the next mission start", 2, |_| DETAIL_LEVEL_NAMES.len(), |t: &mut Toggles| &mut t.detail_level).choices(&DETAIL_LEVEL_NAMES).archived().original());
    c.add_cvar(Cvar::int("rate_of_fire", "the original's PREFERRED RATE OF FIRE: what every gun starts in when the mission begins, the player's, the teammates' and the terrorists': 0 or auto (full auto), 1 or burst (three round burst), 2 or single (single round), 3 or safety (the trigger does nothing until the fire mode key steps it); a gun without the chosen mode starts in the fastest it has, and a safety is set on any gun; the men the AI plays then press the key themselves until their gun is in auto, else burst, else single. The gun of a man you take over goes to it too (with auto it keeps the mode it has), or to the mode you left that gun in when you played him before (an addition: in the original it keeps the mode the man's own presses gave it)", 0, |_| RATE_OF_FIRE_NAMES.len(), |t: &mut Toggles| &mut t.rate_of_fire).choices(&RATE_OF_FIRE_NAMES).archived().enhancement("auto", "single"));
    c.add_cvar(Cvar::bool("fire_mode_announce", "say FIRE MODE: and the mode on the screen when the fire mode key steps a gun (an addition: the original says nothing, the strip's frame shows the mode; off by default)", false, |t: &mut Toggles| &mut t.fire_mode_announce).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("auto_targeting", "the original's AUTO-TARGETING: the nearest enemy in sight close to where you look is taken as your target, and the crosshair and your shots swing onto him; not on HARD, and not in a game online", true, |t: &mut Toggles| &mut t.auto_targeting).archived().original());
    c.add_cvar(Cvar::bool("always_run", "the original's ALWAYS RUN: you run unless the run key (Speed) is held, which walks; aiming walks as before", false, |t: &mut Toggles| &mut t.always_run).archived().original());
    c.add_cvar(Cvar::bool("mouse_look", "the original's MOUSE LOOK: the mouse turns the view; off, only the keys and the pad do. Your key bindings stay as they are", true, |t: &mut Toggles| &mut t.mouse_look).archived().original());
    c.add_cvar(Cvar::int("action_display", "the original's PREFERRED ACTION DISPLAY: what is on screen as a mission starts, 0 or bar (the whole action bar), 1 or map_ammo (the view takes the whole window, with the map and the ammo in its corners), 2 or none (the view alone); viewsize changes it from there. The modern HUD does not use it", 0, |_| ACTION_DISPLAY_NAMES.len(), |t: &mut Toggles| &mut t.action_display).choices(&ACTION_DISPLAY_NAMES).archived().original());
    c.add_cvar(Cvar::bool("unlimited_practice", "the original's UNLIMITED PRACTICE: alone in a game the mission goes on after it is won or lost, until you leave it or the whole team is down", false, |t: &mut Toggles| &mut t.unlimited_practice).archived().original());
    c.add_cvar(Cvar::bool("invert_mouse", "the original's INVERT MOUSE: moving the mouse forward looks down and back looks up (the pad's stick is not changed)", false, |t: &mut Toggles| &mut t.invert_mouse).archived().original());
    c.add_cvar(Cvar::int("map_zoom", "the original's PREFERRED MAP ZOOM: how close the small map starts each mission, 0 or max_in, 1 or in, 2 or normal, 3 or out, 4 or max_out (the zoom keys change it from there)", rogue_reborn::map_view::NORMAL_ZOOM, |_| MAP_ZOOM_NAMES.len(), |t: &mut Toggles| &mut t.map_zoom).choices(&MAP_ZOOM_NAMES).archived().original());
    c.add_cvar(Cvar::bool("use_action_gamma", "USE ACTION GAMMA: the 3D world is drawn with the ACTION GAMMA setting; off, with no gamma at all", true, |t: &mut Toggles| &mut t.use_action_gamma).archived().original());
    c.add_cvar(Cvar::bool("projected_textures", "the original's PROJECTED TEXTURES: off, no pool of blood under a corpse (which also needs blood) and no light patch or scorch mark from a blast", true, |t: &mut Toggles| &mut t.projected_textures).archived().original());
    c.add_cvar(Cvar::bool("show_weatherfx", "the original's SHOW WEATHER FX: rain and snow in the mission's weather rooms, and the rain rooms' loops (read as the mission starts)", true, |t: &mut Toggles| &mut t.show_weatherfx).archived().original());
    c.add_cvar(Cvar::bool("retain_gun_models", "the original's SHOW WEAPONS AFTER DEATH (RetainGunModels): off, the gun goes from the hand of a dead man when his fall is over (a mine, a door charge and the binoculars stay)", true, |t: &mut Toggles| &mut t.retain_gun_models).archived().original());
    c.add_cvar(Cvar::bool("lod_skip", "the original's LOD SKIP: the men are drawn with a model of less detail, and with a coarser one still farther off; off, the finest at any distance", false, |t: &mut Toggles| &mut t.lod_skip).archived().original());
    c.add_cvar(Cvar::bool("mip_skip", "the original's MIP SKIP: the textures of the level and its people are loaded at half size, but for those that forbid it (read as the level loads, so from the next start)", false, |t: &mut Toggles| &mut t.mip_skip).archived().original()
        .on_change(|_| Some("mip_skip applies from the next start".to_string())));
    c.add_cvar(Cvar::int("texture_filtering", "the original's TEXTURE FILTERING: 0 nearest, 1 linear, 2 mip nearest, 3 mip linear, 4 linear mip nearest, 5 linear mip linear. The mip choices change the textures that have smaller levels; nearest changes all of them (read as the level loads, so from the next start)", rogue_reborn::texture_options::DEFAULT_FILTERING, |_| TEXTURE_FILTERING_NAMES.len(), |t: &mut Toggles| &mut t.texture_filtering).choices(&TEXTURE_FILTERING_NAMES).archived().original()
        .on_change(|_| Some("texture_filtering applies from the next start".to_string())));
    c.add_cvar(Cvar::text("video_resolution", "the original's RESOLUTION: the size the window opens at, as 1920x1080; empty for the usual size (the monitor's own in fullscreen). --resolution goes before it (read as the window opens, so from the next start)", "", |v| if v.is_empty() || crate::args::size_of(v).is_some() { Ok(()) } else { Err("it is a size such as 1920x1080, or nothing".to_string()) }, |t: &mut Toggles| &mut t.video_resolution).archived().original()
        .on_change(|_| Some("video_resolution applies from the next start".to_string())));
    c.add_cvar(Cvar::int("particle_fountains", "the original's ParticleFountains (4, 8 or 12 by its detail level, 0 to 12 kept): kept as the original keeps it; no row has it", 12, |_| 13, |t: &mut Toggles| &mut t.particle_fountains).archived().original());
    c.add_cvar(Cvar::bool("darkmaps", "the original's Darkmaps: kept as the original keeps it; no row has it", false, |t: &mut Toggles| &mut t.darkmaps).archived().original());
    c.add_cvar(Cvar::bool("antialiased_fonts", "the original's AntialiasedFonts: kept as the original keeps it; no row has it", true, |t: &mut Toggles| &mut t.antialiased_fonts).archived().original());
    c.add_cvar(Cvar::pick("hunt_safe_distance", "a Terrorist Hunt's or Lone Wolf's terrorists start at least this many metres (0, 10, 20 or 30; 0 is off) in a straight line from where your team starts: its insertion point and yours; when the level has too few points that far, fewer terrorists start, and the game says how many (an addition: the original's own rule near the team is not known in single player and is left as it is; off by default; from the next hunt started; a replay keeps the one it was played with; not in a server's game)", "0", || &rogue_reborn::mission::SAFE_DISTANCES, |t: &mut Toggles| &mut t.hunt_safe_distance).choices(&HUNT_SAFE_DISTANCE_NAMES).archived().enhancement("0", "20"));
    c.add_cvar(Cvar::bool("hunt_uncapped", "a Terrorist Hunt or Lone Wolf may take more terrorists than the original's limits (its menu's 30 and its 99 starting places), up to 120 (ours); past the hunt's own list of terrorists it goes round the list again (an addition, off by default; from the next hunt started; a replay keeps the one it was played with; not in a server's game)", false, |t: &mut Toggles| &mut t.hunt_uncapped).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("hunt_teams", "a Terrorist Hunt's or Lone Wolf's terrorists start in fire teams of one to four (Lone Wolf: one or two) spread over the map, away from every insertion zone (an addition, off by default, turned on and off with hunt_uncapped in the options; from the next hunt started; a replay keeps the one it was played with; not in a server's game)", false, |t: &mut Toggles| &mut t.hunt_teams).archived().enhancement("0", "1"));
    c.add_cvar(Cvar::bool("show_tooltips", "the menus' pop-up tips: a line on what a control does, shortly after the pointer or the focus comes onto it (the original's ShowTooltips, on by default)", true, |t: &mut Toggles| &mut t.show_tooltips).archived().original());
    for (k, (name, what)) in [("primary", "PRIMARY"), ("secondary", "SECONDARY"), ("special", "SPECIAL"), ("uniforms", "UNIFORM")].into_iter().enumerate() {
        let help: &'static str = Box::leak(format!("the MODS page's DISABLE DEFAULT {what} ITEMS box (the original's DisableDefault{}Items): the {name} kit list is read from the active mods only, not from the game's own folders; it can be on only while an active mod has that list, and the page clears it when none has", ["Primary", "Secondary", "Special", "Uniform"][k]).into_boxed_str());
        let field: fn(&mut Toggles) -> &mut bool = match k {
            0 => |t| &mut t.disable_default[0],
            1 => |t| &mut t.disable_default[1],
            2 => |t| &mut t.disable_default[2],
            _ => |t| &mut t.disable_default[3],
        };
        c.add_cvar(Cvar::bool(["disable_default_primary", "disable_default_secondary", "disable_default_special", "disable_default_uniforms"][k], help, false, field).archived().original());
    }
    let mut out = Vec::new();
    c.install_defaults(toggles, &mut out);
    assert!(out.is_empty(), "the default bindings failed: {out:?}");
    c
}

// The frame clock and the count of frames
pub struct Timing {
    pub start_time: Instant,
    pub last_step: Instant,
    // A scripted run, or a replay, takes one tick a frame instead of keeping time
    pub fixed_step: bool,
    // Time the sim has yet to run
    pub tick_budget: f32,
    pub frames_drawn: u32,
    // Ticks a frame run while a test scene fast-forwards a long wait (1 or 0: one as usual)
    pub fast: u32,
    // Frames timed, summed render ms and summed whole-frame ms
    pub bench: (u32, f64, f64),
    // The game stands still: the quick menu is open in a game played alone
    pub paused: bool,
}

impl Timing {
    // The frame clock starts before the level's tables and the sound load, and the game clock after
    pub fn new(fixed_step: bool, last_step: Instant) -> Timing {
        Timing { start_time: Instant::now(), last_step, fixed_step, tick_budget: 0.0, frames_drawn: 0, fast: 1, bench: (0, 0.0, 0.0), paused: false }
    }
}

// Keys pressed since the sim last ticked, which counts once
#[derive(Default)]
pub struct Pressed {
    pub use_key: bool,
    // Inputs bound to `use` that are currently held down
    pub use_held: Vec<rogue_reborn::binds::Input>,
    pub reload: bool,
    pub gun: bool,
    pub grenade: bool,
    pub firemode: bool,
    // A kit the `arm` command asks for
    pub arm: Option<(rogue_reborn::sim::arms::Preset, bool)>,
    // Grenades the `gear` command asks for
    pub gear: Option<(rogue_reborn::sim::arms::GearPreset, bool)>,
    // Gadgets the `kit` command asks for
    pub kit: Option<(rogue_reborn::gadget::KitPreset, bool)>,
    // Pressed since the last tick: the item key, night vision, a zoom step, the detonator, the lock command
    pub item: bool,
    pub night: bool,
    // The `autoaim` key
    pub auto_aim: bool,
    // The `status` command: STATUS DISPLAY is to open
    pub status: bool,
    pub zoom: bool,
    // The aim button went down with hold-to-zoom on: the scope's first step is asked for
    pub zoom_first: bool,
    // The scope edges in the order they came, each one bit of `sim::Input::zoom`; a tick takes one (`take_zoom_edge`)
    pub zoom_log: Vec<u8>,
    // The scope was stepped in or out while the aim button was down: letting it go is no tap
    pub zoom_stepped: bool,
    // The hand on the door ahead: the use key held with the wheel or the mouse, and the d-pad's notches
    pub door: rogue_reborn::sim::door_hand::DoorControl,
    // The zoom button let go with hold-to-zoom on
    pub zoom_release: bool,
    // One step in or out of the zoom list (the wheel, the d-pad with the trigger held)
    pub zoom_in: bool,
    pub zoom_out: bool,
    pub detonate: bool,
    /// The last of the five keys for weapons and items, as `sim::Input::select` has it
    pub select: u8,
    pub lock_door: bool,
    pub puck: bool,
    pub quiet_room: bool,
    // When the aim button (MOUSE2) went down: a short press is a tap of the zoom button
    pub zoom_down: Option<std::time::Instant>,
    pub culling: bool,
    // An order for the teammates, which the next frame gives
    pub squad: Option<rogue_reborn::sim::squad::Command>,
    // Orders pressed in the same frame after the first: the following frames give them, in order
    pub squad_later: Vec<rogue_reborn::sim::squad::Command>,
    // Where the view pointed (yaw and pitch) when the button of the order's gesture went down, and
    // which gesture it was; none for an order from a plain key
    pub squad_aim: Option<(f32, f32)>,
    pub squad_tap: Option<TapKind>,
    // Keys for the quick menu, down or up: Esc or the pad's Menu to open it, and every key while
    // it is open (the loop hands them to it)
    pub menu_keys: Vec<(rogue_reborn::binds::Input, bool)>,
    // A key pressed that, once the player's fallen operative is down, takes over the next of the
    // team (see death_view::ends_the_wait)
    pub takeover: bool,
    // The cheat words typed since the sim last ticked
    pub cheats: Option<rogue_reborn::cheats::Line>,
}

impl Pressed {
    // What the zoom button asks of this frame, as (step, release). A press and a release that came
    // in the same frame show the zoom for that frame: the release waits for the next.
    pub fn zoom_actions(&mut self) -> (bool, bool) {
        let step = std::mem::take(&mut self.zoom);
        let release = self.zoom_release && !step;
        if release {
            self.zoom_release = false;
        }
        (step, release)
    }

    // A scope edge: kept in the order it came until a tick takes it (`take_zoom_edge`), and set as the flag a game without gun handling
    // reads (`zoom_bits`)
    pub fn zoom_edge(&mut self, bit: u8) {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN, ZOOM_OUT, ZOOM_RELEASE, ZOOM_STEP};
        self.zoom_log.push(bit);
        match bit {
            ZOOM_STEP => self.zoom = true,
            ZOOM_IN => self.zoom_in = true,
            ZOOM_OUT => self.zoom_out = true,
            ZOOM_FIRST => self.zoom_first = true,
            ZOOM_RELEASE => self.zoom_release = true,
            _ => {}
        }
    }

    // The next scope edge for a tick to take, none when none waits: one a tick, so that a press and a release, or two steps, each have
    // a tick of their own and a frame that ticks no time loses none
    pub fn take_zoom_edge(&mut self) -> u8 {
        if self.zoom_log.is_empty() {
            0
        } else {
            self.zoom_log.remove(0)
        }
    }

    // Forgets every scope edge waiting, in the log and as the flags
    pub fn clear_zoom(&mut self) {
        self.zoom_log.clear();
        (self.zoom, self.zoom_first, self.zoom_release, self.zoom_in, self.zoom_out) = (false, false, false, false, false);
    }

    // The scope presses this frame asks for, as the bits of `sim::Input::zoom`; a game without `Sim::gun_handling` has no first step
    // of its own: the press steps the cycle as it did
    pub fn zoom_bits(&mut self, gun_handling: bool) -> u8 {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN, ZOOM_OUT, ZOOM_RELEASE, ZOOM_STEP};
        self.zoom_log.clear();
        let first = std::mem::take(&mut self.zoom_first);
        let step = std::mem::take(&mut self.zoom) || (first && !gun_handling);
        // A press and a release that came in the same frame show the zoom for that frame: the release waits for the next
        let release = self.zoom_release && !step && !first;
        if release {
            self.zoom_release = false;
        }
        let (zoom_in, zoom_out) = self.zoom_step_actions();
        [(step, ZOOM_STEP), (zoom_in, ZOOM_IN), (zoom_out, ZOOM_OUT), (first && gun_handling, ZOOM_FIRST), (release, ZOOM_RELEASE)]
            .iter().filter(|(on, _)| *on).fold(0, |bits, (_, bit)| bits | bit)
    }

    // The zoom steps this frame asks for, as (in, out): taken once. Both in one frame (a wheel
    // that went both ways) is a step each, in then out.
    pub fn zoom_step_actions(&mut self) -> (bool, bool) {
        (std::mem::take(&mut self.zoom_in), std::mem::take(&mut self.zoom_out))
    }

    // Gives an order for the next frame. One that comes while another waits in the same frame
    // queues behind it; false if it queued.
    pub fn give_order(&mut self, order: rogue_reborn::sim::squad::Command) -> bool {
        if self.squad.is_some() {
            self.squad_later.push(order);
            return false;
        }
        self.squad = Some(order);
        true
    }

    // At the start of a frame: the next queued order, if none is waiting
    pub fn promote_queued_order(&mut self) {
        if self.squad.is_none() && !self.squad_later.is_empty() {
            self.squad = Some(self.squad_later.remove(0));
        }
    }

    // The keys and mouse go to another owner: pending presses are dropped, and a release that goes
    // elsewhere never arrives, so with hold to zoom the handing over is the release
    pub fn hand_off(&mut self, zoom_hold: bool) {
        *self = Pressed::default();
        if zoom_hold {
            self.zoom_edge(rogue_reborn::sim::ZOOM_RELEASE);
        }
    }
}

// Whether the held aim button narrows the view now: in the player's own view, first person or the
// third-person view behind them (the aim narrows the camera in both), not while watching a
// teammate, fallen, or with a menu or prompt over the game
pub fn aim_wanted(aim_held: bool, first_person: bool, watching: bool, fallen: bool, shut_out: bool) -> bool {
    aim_held && first_person && !watching && !fallen && !shut_out
}

// Whether a pad input is a zoom step now, as `Some(true)` for in and `Some(false)` for out: the d-pad's
// up and down (tapped or held) while the input bound to aim is held and the setting is on
pub fn pad_zoom_step(enabled: bool, aim_held: bool, input: rogue_reborn::binds::Input) -> Option<bool> {
    use rogue_reborn::binds::Input;
    if !enabled || !aim_held {
        return None;
    }
    match input {
        Input::PadDUp | Input::PadDUpHold => Some(true),
        Input::PadDDown | Input::PadDDownHold => Some(false),
        _ => None,
    }
}

/// With hold to zoom, the step each gun's scope was last put at while the aim button was down: holding aim goes back to it, no
/// zoom included, so that a scope stepped out of stays out. A gun never stepped goes to its first step.
#[derive(Default)]
pub struct AimSteps {
    guns: std::collections::HashMap<String, usize>,
    /// The step kept for the gun in hand now
    now: Option<usize>,
}

impl AimSteps {
    /// Once a frame: the gun in hand and its scope's step (`Sim::scope_step`), and whether the player has stepped it in this hold of
    /// the aim button, with every step taken
    pub fn see(&mut self, gun: Option<(&str, usize)>, stepped: bool) {
        if let Some((name, step)) = gun.filter(|_| stepped) {
            self.guns.insert(name.to_string(), step);
        }
        self.now = gun.and_then(|(name, _)| self.guns.get(name).copied());
    }

    /// The scope presses of the aim button going down: to the step kept, by way of the first; none when he left the scope
    pub fn press(&self) -> Vec<u8> {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN};
        match self.now.unwrap_or(1) {
            0 => Vec::new(),
            step => std::iter::once(ZOOM_FIRST).chain(std::iter::repeat_n(ZOOM_IN, step - 1)).collect(),
        }
    }
}

// Whether a key bound to the zoom command lets go of the zoom when it comes up: with hold to zoom,
// unless the aim button is still held (the key was then stepping the scope further)
pub fn bound_zoom_release(zoom_hold: bool, aim_held: bool) -> bool {
    zoom_hold && !aim_held
}

/// The choices of the `man_down` setting, as the console takes them and as the menus show them
pub const MAN_DOWN: [&str; 3] = ["off", "voice", "lines"];
pub const MAN_DOWN_NAMES: [&str; 3] = ["Off", "Voice call", "Voice call and lines"];

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::binds::Input;

    #[test]
    fn the_view_key_goes_on_to_the_fixed_camera_in_a_replay_only() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let was = toggles.world_fov(0.0);
        let mut seen = Vec::new();
        for _ in 0..4 {
            toggles.view_key(true);
            seen.push((toggles.third_person, toggles.fixed_view()));
        }
        assert_eq!(seen, [(true, false), (true, true), (false, false), (true, false)]);
        toggles.view_key(true);
        toggles.fixed_width = 0.5;
        assert!((toggles.world_fov(0.0) - was * 0.5).abs() < 1e-3, "its width narrows the view");
        toggles.zoom_factor = 3.0;
        assert!(!toggles.fixed_view(), "a scope up shows his eyes");
        toggles.zoom_factor = 1.0;
        let mut toggles = Toggles::new(&Args::default(), 0);
        for expected in [true, false, true] {
            toggles.view_key(false);
            assert_eq!((toggles.third_person, toggles.fixed_view()), (expected, false));
        }
    }

    #[test]
    fn the_third_person_camera_follows_at_the_classic_pace_unless_set_close() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let id = c.cvars().find("camera_follow").expect("a camera_follow setting");
        let cvar = c.cvars().get(id);
        assert_eq!(cvar.origin(), rogue_reborn::cvar::Origin::Enhancement { original: "classic", enhanced: "close" });
        assert!(cvar.archived);
        assert_eq!(Toggles::new(&Args::default(), 0).camera_follow, "classic");
    }

    #[test]
    fn the_aim_button_narrows_the_view_in_the_third_person_view_too() {
        // The third-person view is not an input: it never shuts the aim out
        assert!(aim_wanted(true, true, false, false, false));
        assert!(!aim_wanted(false, true, false, false, false));
        assert!(!aim_wanted(true, false, false, false, false), "free fly has no body to aim");
        assert!(!aim_wanted(true, true, true, false, false));
        assert!(!aim_wanted(true, true, false, true, false));
        assert!(!aim_wanted(true, true, false, false, true));
    }

    #[test]
    fn the_language_and_the_reticle_set_start_at_the_games_own_and_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!((toggles.language, toggles.reticle_set), (0, "default"));
        let c = console(&mut toggles);
        // Both are saved, and the names are accepted for the numbers. The language is not set here:
        // it is the process's, and other tests read the game's fonts.
        let language = c.cvars().find("language").expect("a language setting");
        let set = c.cvars().find("reticle_set").expect("a reticle_set setting");
        assert!(c.cvars().get(language).archived && c.cvars().get(set).archived);
        assert_eq!(c.cvars().parse(language, &toggles, "french"), Ok(rogue_reborn::cvar::Value::Int(1)));
        assert_eq!(c.cvars().parse(language, &toggles, "Italian"), Ok(rogue_reborn::cvar::Value::Int(4)));
        // The install in a test has no reticle sets, so only the default is a choice
        assert_eq!(c.cvars().parse(set, &toggles, "default"), Ok(rogue_reborn::cvar::Value::Name("default")));
    }

    #[test]
    fn a_launcher_crosshair_opens_by_its_pieces_unless_the_setting_says_markers() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        let id = c.cvars().find("crosshair_bloom").expect("a crosshair_bloom setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "markers", enhanced: "split" });
        assert_eq!(rogue_reborn::reticle::BLOOMS[toggles.crosshair_bloom], "split");
        c.run(&mut toggles, "crosshair_bloom markers", &mut out);
        assert_eq!(rogue_reborn::reticle::BLOOMS[toggles.crosshair_bloom], "markers");
    }

    #[test]
    fn the_default_bindings_reach_the_toggles() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        let textured = toggles.textured;
        c.press(&mut toggles, Input::F10, &mut out);
        assert_eq!(toggles.textured, !textured);
        c.run(&mut toggles, "toggle r_spritemode", &mut out);
        assert_eq!(toggles.sprite_mode, 1);
        assert_eq!(out, ["sprite mode 1: writes depth"]);
        c.run(&mut toggles, "sensitivity 0.2", &mut out);
        assert_eq!(toggles.sensitivity, 0.2);
    }

    // The original's casings show to begin with: ours are a setting, saved
    #[test]
    fn casings_are_the_originals_by_default() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.casings);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("casings").expect("a casings setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "casings 1", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(toggles.casings);
        let on = format!("{:?}", toggles.live_settings());
        // An older settings file has it either way
        c.run(&mut toggles, "casings 0", &mut out);
        assert!(out.is_empty() && !toggles.casings, "{out:?}");
        // Drawing only: the simulation, and so every brain, is given the same with either
        assert_eq!(format!("{:?}", toggles.live_settings()), on);
    }

    // The results file's extra stats and timeline are an addition: off to begin with, saved, and
    // logged with the run (events.jsonl and the F2 dump)
    #[test]
    fn the_results_stats_setting_is_off_by_default_and_logged_with_the_run() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("results_stats").expect("a results_stats setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "1" });
        assert!(!toggles.results_stats);
        let mut out = Vec::new();
        c.run(&mut toggles, "results_stats 1", &mut out);
        assert!(out.is_empty() && toggles.results_stats, "{out:?}");
        let logged = crate::settinglog::settings(&c, &mut toggles);
        assert!(logged.iter().any(|(n, v)| n == "results_stats" && v == "1"), "{logged:?}");
    }

    // The fire teams of a hunt: off to begin with (the game's own draw), on in the Enhanced preset, saved, logged
    // with the run and read by the rules
    #[test]
    fn the_fire_teams_setting_is_off_by_default_and_logged_with_the_run() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("hunt_teams").expect("a hunt_teams setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "1" });
        assert!(!toggles.hunt_teams && !toggles.live_settings().hunt_teams);
        let mut out = Vec::new();
        c.run(&mut toggles, "hunt_teams 1", &mut out);
        assert!(out.is_empty() && toggles.hunt_teams && toggles.live_settings().hunt_teams, "{out:?}");
        let logged = crate::settinglog::settings(&c, &mut toggles);
        assert!(logged.iter().any(|(n, v)| n == "hunt_teams" && v == "1"), "{logged:?}");
    }

    // The hitch log: a frame over `hitch_ms` is written to the events file, on at 50 ms to begin with, and
    // the value is logged with the run
    #[test]
    fn the_hitch_ms_setting_is_50_by_default_and_logged_with_the_run() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("hitch_ms").expect("a hitch_ms setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "50" });
        assert_eq!(toggles.hitch_ms, rogue_reborn::hitch::DEFAULT_BUDGET_MS);
        let mut out = Vec::new();
        c.run(&mut toggles, "hitch_ms 1", &mut out);
        assert!(out.is_empty() && toggles.hitch_ms == 1.0, "{out:?}");
        let logged = crate::settinglog::settings(&c, &mut toggles);
        assert!(logged.iter().any(|(n, v)| n == "hitch_ms" && v == "1"), "{logged:?}");
    }

    // A hand-off (the menu, the console, focus lost) swallows the release of a held aim button
    #[test]
    fn a_hand_off_counts_as_the_release_with_hold_to_zoom() {
        let mut p = Pressed { zoom_down: Some(std::time::Instant::now()), zoom: true, ..Pressed::default() };
        p.hand_off(true);
        assert!(p.zoom_release && !p.zoom && p.zoom_down.is_none(), "the scope drops, the held press is forgotten");
        let mut q = Pressed::default();
        q.hand_off(false);
        assert!(!q.zoom_release, "without hold to zoom a hand-off leaves the zoom alone");
    }

    // A press and release in one frame still shows the zoom for that frame
    #[test]
    fn a_press_and_release_in_one_frame_show_the_zoom_for_a_frame() {
        let mut p = Pressed { zoom: true, zoom_release: true, ..Pressed::default() };
        assert_eq!(p.zoom_actions(), (true, false), "the step now, the release held back");
        assert_eq!(p.zoom_actions(), (false, true), "and the release the frame after");
        assert_eq!(p.zoom_actions(), (false, false));
        let mut r = Pressed { zoom_release: true, ..Pressed::default() };
        assert_eq!(r.zoom_actions(), (false, true), "a release alone is at once");
        let mut s = Pressed { zoom: true, ..Pressed::default() };
        assert_eq!(s.zoom_actions(), (true, false), "a step alone stays");
    }

    // The frame's scope presses as the input's bits: a step, in, out, the first step and the release; a press and a release in one frame
    // show the zoom for that frame; one taken once; and without the rule a hold's press steps the cycle as it did
    // A render frame with no tick must not lose a scope edge, and a release then a press stay in that order for the ticks that come
    #[test]
    fn scope_edges_wait_for_a_tick_and_keep_their_order_review() {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN, ZOOM_RELEASE};
        let mut p = Pressed::default();
        p.zoom_edge(ZOOM_RELEASE);
        p.zoom_edge(ZOOM_FIRST);
        p.zoom_edge(ZOOM_IN);
        p.zoom_edge(ZOOM_IN);
        assert_eq!(p.take_zoom_edge(), ZOOM_RELEASE, "the release came first");
        assert_eq!(p.take_zoom_edge(), ZOOM_FIRST);
        assert_eq!(p.take_zoom_edge(), ZOOM_IN);
        assert_eq!(p.take_zoom_edge(), ZOOM_IN, "two steps in stay two");
        assert_eq!(p.take_zoom_edge(), 0);
        p.zoom_edge(ZOOM_IN);
        p.clear_zoom();
        assert_eq!(p.take_zoom_edge(), 0, "cleared while watching or replaying");
        // A hand-off with hold to zoom is a release edge
        let mut h = Pressed::default();
        h.hand_off(true);
        assert_eq!(h.take_zoom_edge(), ZOOM_RELEASE);
    }

    #[test]
    fn the_frames_scope_presses_become_the_inputs_bits() {
        use rogue_reborn::sim::{ZOOM_FIRST, ZOOM_IN, ZOOM_OUT, ZOOM_RELEASE, ZOOM_STEP};
        let mut p = Pressed { zoom: true, zoom_in: true, zoom_out: true, ..Pressed::default() };
        assert_eq!(p.zoom_bits(true), ZOOM_STEP | ZOOM_IN | ZOOM_OUT);
        assert_eq!(p.zoom_bits(true), 0, "taken once");
        let mut p = Pressed { zoom_first: true, zoom_release: true, ..Pressed::default() };
        assert_eq!(p.zoom_bits(true), ZOOM_FIRST, "the release waits for the next frame");
        assert_eq!(p.zoom_bits(true), ZOOM_RELEASE);
        assert_eq!(p.zoom_bits(true), 0);
        let mut p = Pressed { zoom_first: true, ..Pressed::default() };
        assert_eq!(p.zoom_bits(false), ZOOM_STEP, "without the rule a hold's press steps the cycle");
    }

    // A key bound to the zoom command lets go of the zoom, unless the aim button is still held
    #[test]
    fn a_bound_zoom_key_lets_go_only_when_the_aim_button_is_not_held() {
        assert!(bound_zoom_release(true, false));
        assert!(!bound_zoom_release(true, true), "stepping on while aiming keeps the zoom");
        assert!(!bound_zoom_release(false, false), "without hold to zoom nothing is released");
    }

    // Hold to zoom is ours: off to begin with and saved, so the aim button's tap steps the scope as the original's does
    #[test]
    fn hold_to_zoom_is_off_by_default_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.zoom_hold);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("zoom_hold").expect("a zoom_hold setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "zoom_hold 1", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(toggles.zoom_hold);
    }

    #[test]
    fn back_to_the_gun_after_a_throw_is_off_by_default_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.throw_to_gun);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("throw_to_gun").expect("a throw_to_gun setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "throw_to_gun 1", &mut out);
        assert!(out.is_empty() && toggles.throw_to_gun, "{out:?}");
    }

    // A flashbang's dark and wash over the view are ours (the original's are not known): a
    // setting, off to begin with and saved
    #[test]
    fn flash_wash_off_by_default() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.flash_wash);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("flash_wash").expect("a flash_wash setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "flash_wash 1", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(toggles.flash_wash);
    }

    // A blast's white veil, ring and thump are ours: a setting, off to begin with and saved
    #[test]
    fn blast_whiteout_off_by_default() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.blast_whiteout);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("blast_whiteout").expect("a blast_whiteout setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "blast_whiteout 1", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(toggles.blast_whiteout);
    }

    #[test]
    fn the_hud_size_takes_only_sizes_that_fit_the_screen() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        assert_eq!(toggles.hud_scale, 1.0);
        // Its ends are taken; past them (too small to read, or off the screen) is refused
        for (line, want) in [("hud_scale 0.75", 0.75), ("hud_scale 1.75", 1.75), ("hud_scale 0.5", 1.75), ("hud_scale 2", 1.75), ("hud_scale 1", 1.0)] {
            let mut out = Vec::new();
            c.run(&mut toggles, line, &mut out);
            assert_eq!(toggles.hud_scale, want, "{line}: {out:?}");
        }
    }

    #[test]
    #[cfg(feature = "viewmodel")]
    fn the_view_settings_start_at_their_defaults_and_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let names = ["fov", "viewmodel_fov", "viewmodel_x", "viewmodel_y", "viewmodel_z", "viewmodel_yaw", "viewmodel_pitch", "aim_fov_scale", "aim_time", "hud_scale"];
        for name in names {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("no cvar {name}"));
            let cvar = c.cvars().get(id);
            assert!(cvar.archived, "{name} is not saved");
            assert_eq!(cvar.current(&mut toggles), cvar.default(), "{name} does not start at its default");
        }
        let mut out = Vec::new();
        for line in ["fov 100", "viewmodel_fov 60", "viewmodel_x 3", "viewmodel_yaw 5", "viewmodel_pitch -2", "aim_fov_scale 0.7", "aim_time 0.2", "hud_scale 0.75"] {
            c.run(&mut toggles, line, &mut out);
        }
        assert!(out.is_empty(), "{out:?}");
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!((other.fov, other.viewmodel_fov, other.viewmodel_x, other.viewmodel_yaw, other.viewmodel_pitch), (100.0, 60.0, 3.0, 5.0, -2.0));
        assert_eq!((other.aim_fov_scale, other.aim_time, other.hud_scale), (0.7, 0.2, 0.75));
        // What is out of range is refused
        c.run(&mut toggles, "fov 200", &mut out);
        c.run(&mut toggles, "aim_time 0", &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!((toggles.fov, toggles.aim_time), (100.0, 0.2));
    }

    #[test]
    fn the_hud_style_is_modern_to_begin_with_and_is_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(rogue_reborn::hud_modern::HudStyle::from_index(toggles.hud_style), rogue_reborn::hud_modern::HudStyle::Modern);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("hud_style").expect("a hud_style setting");
        let cvar = c.cvars().get(id);
        assert!(cvar.archived);
        assert_eq!(cvar.default(), rogue_reborn::cvar::Value::Int(0));
        assert_eq!(cvar.current(&mut toggles), cvar.default());
        // The names are accepted, and the choice is saved and read back
        let mut out = Vec::new();
        c.run(&mut toggles, "hud_style original", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(toggles.hud_style, 1);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert_eq!(other.hud_style, 1);
        c.run(&mut toggles, "hud_style nonsense", &mut out);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn rainbow_ai_is_original_by_default_and_saved() {
        use rogue_reborn::cvar::Value;
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(toggles.rainbow_ai, "original");
        let mut c = console(&mut toggles);
        let id = c.cvars().find("rainbow_ai").expect("a rainbow_ai setting");
        let cvar = c.cvars().get(id);
        assert!(cvar.archived);
        assert_eq!(cvar.default(), Value::Name("original"));
        assert_eq!(cvar.current(&mut toggles), cvar.default());
        assert!(cvar.description.contains("original") && cvar.description.contains("elite"));
        let mut out = Vec::new();
        c.run(&mut toggles, "rainbow_ai elite", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(toggles.rainbow_ai, "elite");
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(other.rainbow_ai, "elite");
        c.run(&mut toggles, "rainbow_ai clever", &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(toggles.rainbow_ai, "elite");
    }

    #[test]
    fn rainbow_ai_declares_its_origin() {
        use rogue_reborn::cvar::Origin;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let cvar = c.cvars().get(c.cvars().find("rainbow_ai").unwrap());
        assert_eq!(cvar.origin(), Origin::Enhancement { original: "original", enhanced: "elite" });
    }

    #[test]
    fn elite_off_is_empty_by_default_and_not_saved() {
        use rogue_reborn::cvar::Value;
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(toggles.elite_off, "");
        let mut c = console(&mut toggles);
        let id = c.cvars().find("elite_off").expect("an elite_off setting");
        assert!(!c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).default(), Value::Text(""));
        let mut out = Vec::new();
        c.run(&mut toggles, "elite_off sight,cover", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(toggles.elite_off, "sight,cover");
        assert!(!c.config(&mut toggles).contains("elite_off"), "not saved");
        // Every part's name is accepted, and it can be emptied again
        c.run(&mut toggles, "elite_off \"sight hearing targets fire watch react cover reload mate lanes roles entries shooter stun\"", &mut out);
        assert!(out.is_empty(), "{out:?}");
        c.run(&mut toggles, "elite_off \"\"", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(toggles.elite_off, "");
    }

    #[test]
    fn elite_off_refuses_a_bad_name() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        c.run(&mut toggles, "elite_off sight", &mut out);
        c.run(&mut toggles, "elite_off sight,flying", &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("flying"), "{out:?}");
        assert_eq!(toggles.elite_off, "sight", "the last good list stays");
    }

    #[test]
    fn elite_balance_is_recruit_only_by_default_with_three_values_in_plain_words() {
        use rogue_reborn::cvar::{Origin, Value};
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("elite_balance").expect("an elite_balance setting");
        let cvar = c.cvars().get(id);
        assert!(cvar.archived);
        assert_eq!(cvar.default(), Value::Name("recruit"));
        assert_eq!(cvar.origin(), Origin::Enhancement { original: "off", enhanced: "recruit" });
        assert_eq!(cvar.choices, ["off", "Recruit only", "all levels"]);
        assert_eq!(cvar.current(&mut toggles), Value::Name("recruit"), "as the game starts");
        let mut out = Vec::new();
        for value in ["off", "all", "recruit"] {
            c.run(&mut toggles, &format!("elite_balance {value}"), &mut out);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(c.cvars().get(id).current(&mut toggles), Value::Name(value));
        }
    }

    #[test]
    fn a_config_saved_with_elite_balance_on_or_off_keeps_its_meaning() {
        use rogue_reborn::cvar::Value;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("elite_balance").expect("an elite_balance setting");
        let mut out = Vec::new();
        for (old, now) in [("1", "all"), ("0", "off"), ("true", "all"), ("FALSE", "off")] {
            c.load(&mut toggles, &format!("elite_balance \"{old}\""), "config.cfg", &mut out);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(c.cvars().get(id).current(&mut toggles), Value::Name(now), "{old}");
        }
    }

    #[test]
    fn elite_player_senses_is_off_by_default_saved_and_same_both_ways() {
        use rogue_reborn::cvar::{Origin, Value};
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.elite_player_senses);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("elite_player_senses").expect("an elite_player_senses setting");
        let cvar = c.cvars().get(id);
        assert!(cvar.archived);
        assert_eq!(cvar.default(), Value::Bool(false));
        assert_eq!(cvar.origin(), Origin::Enhancement { original: "0", enhanced: "0" });
        assert!(SAME_BOTH_WAYS.iter().any(|(n, why)| *n == "elite_player_senses" && why.contains("owner picks its default after testing both ways")));
        let mut out = Vec::new();
        c.run(&mut toggles, "elite_player_senses 1", &mut out);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(other.elite_player_senses);
    }

    #[test]
    fn elite_builds_the_maps_at_the_missions_start() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.wants_tactical_maps());
        toggles.tactical_maps = true;
        assert!(toggles.wants_tactical_maps());
        toggles.tactical_maps = false;
        toggles.rainbow_ai = "elite";
        assert!(toggles.wants_tactical_maps(), "elite does not hitch on its first tick");
        toggles.rainbow_ai = "original";
        assert!(!toggles.wants_tactical_maps());
    }

    #[test]
    fn every_archived_setting_declares_its_origin() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let missing: Vec<&str> = c.cvars().iter().filter(|v| v.archived && !v.declares_origin()).map(|v| v.name).collect();
        assert!(missing.is_empty(), "saved settings that do not say whether they are the original's or an enhancement: {missing:?}");
    }

    #[test]
    fn every_enhanced_value_parses_for_its_setting() {
        // Setting team_size's values runs its hook, which sets the process's team size: put back when the test ends,
        // whether it passes or not, so no other test sees a size it did not ask for
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                rogue_reborn::plan::set_team_size("");
            }
        }
        let restore = Restore;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let mut enhancements = 0;
        for v in c.cvars().iter() {
            if let rogue_reborn::cvar::Origin::Enhancement { original, enhanced } = v.origin() {
                enhancements += 1;
                let id = c.cvars().find(v.name).unwrap();
                // Both values: the original game's and the enhanced settings'
                for (which, text) in [("original", original), ("enhanced", enhanced)] {
                    let value = c.cvars().parse(id, &toggles, text);
                    assert!(value.is_ok(), "{}: the {which} value {text:?} does not parse: {value:?}", v.name);
                    // An int's range is checked when it is set, so check it fits as well
                    let mut scratch = Toggles::new(&Args::default(), 0);
                    let mut out = Vec::new();
                    assert!(c.cvars().set(id, &mut scratch, value.unwrap(), &mut out).is_ok(), "{}: the {which} value {text:?} is out of range", v.name);
                }
            }
        }
        assert!(enhancements > 0, "no setting is an enhancement");
        drop(restore);
        assert_eq!(rogue_reborn::plan::team_size(), rogue_reborn::plan::TEAM_SIZE, "the team size the test leaves behind");
    }

    /// The enhancements whose original and enhanced values are the same, and why
    const SAME_BOTH_WAYS: &[(&str, &str)] = &[
        ("elite_night_hold", "a delay the player tunes to taste, the same both ways"),
        ("fog_distance", "a distance the player tunes to taste, the same both ways"),
        ("cam3p_back", "a distance the player tunes to taste, the same both ways"),
        ("cam3p_up", "a height the player tunes to taste, the same both ways"),
        ("cam3p_side", "an offset the player tunes to taste, the same both ways"),
        ("cam3p_left", "the shoulder is the player's pick, the same both ways"),
        ("room_echo_level", "the game ships its echo at full; a quieter echo is the player's taste, not an improvement: full both ways"),
        ("menu_music_volume", "the original plays its CD tracks at full with no slider: full both ways"),
        ("testrun_card_size", "the test run's card is a tester's overlay the original does not have: 100% both ways"),
        ("viewmodel_arms", "shelved: off in the enhanced settings too until the arms have proper hand rigs"),
        ("viewmodel_arms_fov", "only matters with viewmodel_arms, which is off both ways"),
        ("aim_time", "only matters when aiming narrows the view or moves the gun, which the original does not"),
        ("hud_dev", "a developer's readout, off both ways"),
        ("hud_look", "a record of the look picked: the HUD's own settings say what is drawn"),
        ("hud_strip", "the original's smaller view with the strip under it is not offered: over the view both ways"),
        ("hud_strip_scale", "a size the player tunes to taste: the original's both ways"),
        ("hud_strip_opacity", "how solid the player likes it: solid both ways"),
        ("hud_max_aspect", "only shapes the modern HUD, which the original's settings do not draw"),
        ("blast_whiteout", "an effect of ours that stays off both ways: more shake, dazzle and ring than the original's"),
        ("elite_player_senses", "only read under elite; the owner picks its default after testing both ways"),
        #[cfg(feature = "viewmodel")]
        ("viewmodel_ads", "waits with the first-person arms work; off both ways until that is ready"),
    ];

    /// The enhancements whose built-in default is the enhanced value, not the original's
    const DEFAULT_NOT_THE_ORIGINALS: [&str; 20] = ["hostages_hold_back", "body_clearance", "lan_hunt", "pad_pointer", "elite_balance", "map_plans", "hitch_ms", "hrtf_low_angle", "elite_night_dark", "aim_assist", "hud_style", "sensor_panel", "hud_panels", "hud_waypoints", "hud_waypoint_action", "hud_context_icon", "team_search_help", "team_walk_through", "watch_late_finish", "crosshair_bloom"];

    // Every slider of the seven pages writes its value in a unit a player knows, never as a notch of twenty
    #[test]
    fn every_slider_of_the_added_pages_has_a_unit() {
        use rogue_reborn::shell::pages::{unit, Unit, PAGES};
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let table = rogue_reborn::cvar::Table::of(c.cvars(), &mut toggles);
        let bare: Vec<&str> = PAGES.iter().flat_map(|p| p.2.iter().map(|r| r.0))
            .filter(|key| table.get(key).is_some_and(|e| matches!(e.kind, rogue_reborn::cvar::TableKind::Float { .. })) && matches!(unit(key), Unit::None))
            .collect();
        assert!(bare.is_empty(), "sliders shown as a notch of twenty: {bare:?}");
    }

    // The launcher's OPTIONS has every added setting: the in-game tabs' rows by themselves, the rest in a list of their own
    #[cfg(feature = "launcher")]
    #[test]
    fn every_added_setting_is_in_the_launcher_or_left_out_on_purpose() {
        use rogue_reborn::launcher::settings::{self, LEFT_OUT};
        use rogue_reborn::shell::{pages::PAGES, PAGE_EXTRAS, WIRED};
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let table = rogue_reborn::cvar::Table::of(c.cvars(), &mut toggles);
        let o = rogue_reborn::launcher::options::Options::default();
        let extras = settings::extra_rows(&table, &|_| None);
        let names: Vec<&str> = extras.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, PAGES.map(|p| p.1));
        for ((_, _, page), (name, rows)) in PAGES.iter().zip(&extras) {
            assert_eq!(rows.iter().map(|r| (r.key, r.title_key_or_text.as_str())).collect::<Vec<_>>(), page.to_vec(), "{name}");
            for r in rows {
                assert!(!r.inert, "{name}: {} is greyed", r.key);
                assert_eq!(Some(r.help.as_str()), rogue_reborn::shell::tooltip::ours(r.key), "{name}: {}", r.key);
            }
        }
        let mut listed: Vec<&str> = PAGES.iter().flat_map(|t| t.2.iter().map(|r| r.0)).collect();
        listed.extend(PAGE_EXTRAS.iter().map(|p| p.2));
        listed.extend(WIRED.iter().map(|w| w.2));
        listed.extend((0..settings::GROUPS.len()).flat_map(|g| settings::group_rows(g, &o, &|_| None)).map(|r| r.key));
        listed.extend(["sound_hrtf", "hrtf_low_angle"]);
        for name in LEFT_OUT {
            assert!(!listed.contains(&name), "{name} is listed twice");
            listed.push(name);
        }
        let missing: Vec<&str> = table.entries.iter()
            .filter(|e| e.archived && matches!(e.origin, rogue_reborn::cvar::TableOrigin::Enhancement { .. }))
            .map(|e| e.name.as_str())
            // The crosshair's own page has every crosshair setting, and MISSION has the team size
            .filter(|n| !n.starts_with("crosshair") && *n != "team_size" && !listed.contains(n))
            .collect();
        assert!(missing.is_empty(), "added settings the launcher has no row for and does not leave out: {missing:?}");
    }

    #[test]
    fn the_gamma_set_in_a_game_says_nothing_and_is_saved() {
        use rogue_reborn::config::{value_in, ConfigFile};
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.cfg");
        let mut toggles = Toggles::new(&crate::args::Args::default(), 1);
        let mut c = console(&mut toggles);
        let mut file = ConfigFile::new(Ok(cfg.clone()));
        let mut out = Vec::new();
        file.load(&mut c, &mut toggles, &mut out);
        for line in ["gamma 2.3", "use_action_gamma 0"] {
            c.run(&mut toggles, line, &mut out);
        }
        assert!(out.iter().all(|l| !l.contains("next start")), "{out:?}");
        assert!(file.unsaved(&c, &mut toggles));
        file.save(&c, &mut toggles, &mut out);
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert_eq!(value_in(&text, "gamma").as_deref(), Some("2.3"), "{text}");
        assert_eq!(value_in(&text, "use_action_gamma").as_deref(), Some("0"), "{text}");
    }

    #[test]
    fn an_old_config_with_the_two_search_switches_loads_and_saves_as_the_one_setting() {
        use rogue_reborn::config::{value_in, ConfigFile};
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.cfg");
        let load = |toggles: &mut Toggles| {
            let mut c = console(toggles);
            let mut file = ConfigFile::new(Ok(cfg.clone()));
            let mut out = Vec::new();
            file.load(&mut c, toggles, &mut out);
            assert!(out.is_empty(), "{out:?}");
            (c, file)
        };
        for (old, want) in [("team_search_hint 0\nteam_search_known 0\n", "off"), ("team_search_known 0\n", "rough"), ("team_search_hint 0\n", "exact"), ("team_search_hint 1\nteam_search_known 1\n", "exact"), ("", "exact")] {
            std::fs::write(&cfg, old).unwrap();
            let mut toggles = Toggles::new(&Args::default(), 0);
            let (mut c, mut file) = load(&mut toggles);
            assert_eq!(toggles.team_search_help, want, "{old:?}");
            c.run(&mut toggles, "hud_scale 1.5", &mut Vec::new());
            file.save(&c, &mut toggles, &mut Vec::new());
            let text = std::fs::read_to_string(&cfg).unwrap();
            assert!(!text.contains("team_search_hint") && !text.contains("team_search_known"), "{old:?}: {text:?}");
            let mut again = Toggles::new(&Args::default(), 0);
            load(&mut again);
            assert_eq!(again.team_search_help, want, "{old:?}: {text:?}");
        }
        // A choice of the default made in the game is kept over the old lines
        std::fs::write(&cfg, "team_search_known 0\n").unwrap();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let (mut c, mut file) = load(&mut toggles);
        c.run(&mut toggles, "team_search_help exact", &mut Vec::new());
        file.save(&c, &mut toggles, &mut Vec::new());
        let mut again = Toggles::new(&Args::default(), 0);
        load(&mut again);
        assert_eq!(again.team_search_help, "exact", "{:?}", std::fs::read_to_string(&cfg));
        // The launcher's row reads an old config the same way, and the session's log has the new name
        #[cfg(feature = "launcher")]
        {
            use rogue_reborn::launcher::settings::{self, Value};
            let mut toggles = Toggles::new(&Args::default(), 0);
            let c = console(&mut toggles);
            let table = rogue_reborn::cvar::Table::of(c.cvars(), &mut toggles);
            let o = rogue_reborn::launcher::options::Options::default();
            let rows = settings::extra_rows(&table, &|n| value_in("team_search_hint 0\nteam_search_known 0\n", n));
            let row = rows.iter().flat_map(|g| &g.1).find(|r| r.key == "team_search_help").expect("a search help row");
            assert_eq!((row.title_key_or_text.as_str(), row.value()), ("SEARCH HELP", Value::Word("off".into())));
            assert_eq!(row.labels, ["Off", "Rough area", "Rough area, then exact spot"]);
        }
    }

    #[test]
    fn pause_stops_and_starts_and_the_view_says_it_waits_only_with_no_menu() {
        let mut t = Toggles::new(&Args::default(), 0);
        assert!(!t.stands(false) && !t.waiting_shown(false));
        t.game_key(ClientCommand::Pause, false, false);
        assert!(t.stands(false) && t.waiting_shown(false));
        t.menu_open = true;
        assert!(t.stands(false) && !t.waiting_shown(false), "not behind a menu");
        t.menu_open = false;
        t.game_key(ClientCommand::Pause, false, false);
        assert!(!t.stands(false) && !t.waiting_shown(false));
    }

    #[test]
    fn double_twice_is_four_times_and_normal_is_one() {
        let mut t = Toggles::new(&Args::default(), 0);
        for (step, want) in [(SpeedStep::Double, 2.0), (SpeedStep::Double, 4.0), (SpeedStep::Half, 2.0), (SpeedStep::Normal, 1.0), (SpeedStep::Half, 0.5)] {
            t.game_key(ClientCommand::Speed(step), false, false);
            assert_eq!(t.speed_now(false), want, "{step:?}");
        }
    }

    #[test]
    fn a_joined_game_takes_no_pause_speed_or_status_and_every_game_takes_the_reticle() {
        let mut t = Toggles::new(&Args::default(), 0);
        for c in [ClientCommand::Pause, ClientCommand::Speed(SpeedStep::Double), ClientCommand::Status] {
            assert!(!t.game_key(c, true, false));
        }
        assert!(!t.stopped && t.speed == 1.0 && !t.stands(true));
        for hidden in [true, false] {
            t.game_key(ClientCommand::Reticle, true, false);
            assert_eq!(t.reticle_hidden, hidden);
        }
        assert!(t.game_key(ClientCommand::Status, false, false), "alone it opens");
        assert!(!t.game_key(ClientCommand::Status, false, true), "not in a replay");
        t.game_key(ClientCommand::Speed(SpeedStep::Double), false, true);
        assert_eq!(t.speed, 2.0, "a replay runs faster too");
    }

    #[test]
    fn the_new_commands_bind_and_are_saved_by_their_names_and_no_layout_has_a_key_twice() {
        for line in ["pause", "speed double", "speed half", "speed normal", "status", "reticle"] {
            assert!(rogue_reborn::console::is_bindable(line), "{line}");
        }
        assert!(!rogue_reborn::console::is_bindable("speed") && !rogue_reborn::console::is_bindable("speed fast"));
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        c.run(&mut toggles, "bind KP5 \"speed double\"", &mut out);
        c.run(&mut toggles, "bindlist", &mut out);
        let listed = out.join("\n");
        for want in ["6 status", "F3 reticle", "PAUSE pause", "EQUALS \"viewsize bigger\"", "MINUS \"viewsize smaller\"", "KP5 \"speed double\""] {
            assert!(listed.contains(want), "{want}: {listed}");
        }
        assert!(!listed.lines().any(|l| l.contains("speed half") || l.contains("speed normal")), "no key until the player gives one");
        for lines in std::iter::once(rogue_reborn::binds::DEFAULT_BINDS).chain(rogue_reborn::binds::PRESETS.iter().map(|p| p.lines)) {
            let mut seen = std::collections::HashSet::new();
            for line in lines.iter().filter(|l| l.starts_with("bind ")) {
                let key = line.split_whitespace().nth(1).unwrap();
                assert!(seen.insert(key), "{key} is bound twice");
            }
        }
    }

    // par+: man_down
    #[test]
    fn each_man_down_choice_says_and_shows_its_own_alone_and_online() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        // (lines, call): alone, then online
        for (choice, alone, online) in [("off", (false, false), (true, false)), ("voice", (false, true), (true, true)), ("lines", (true, true), (true, true))] {
            toggles.man_down = choice;
            assert_eq!((toggles.says_falls(false), toggles.calls_man_down()), alone, "{choice} alone");
            assert_eq!((toggles.says_falls(true), toggles.calls_man_down()), online, "{choice} online");
        }
    }

    #[test]
    fn an_old_config_with_the_two_fall_switches_loads_saves_and_logs_as_the_one_setting() {
        use rogue_reborn::config::{value_in, ConfigFile};
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.cfg");
        for (old, want) in [("man_down_call 0\nsp_feed 0\n", "off"), ("man_down_call 1\n", "voice"), ("sp_feed 1\n", "lines"), ("man_down_call 1\nsp_feed 1\n", "lines"), ("", "off")] {
            std::fs::write(&cfg, old).unwrap();
            let mut toggles = Toggles::new(&Args::default(), 0);
            let mut c = console(&mut toggles);
            let mut file = ConfigFile::new(Ok(cfg.clone()));
            let mut out = Vec::new();
            file.load(&mut c, &mut toggles, &mut out);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(toggles.man_down, want, "{old:?}");
            // The session's log has the new name only
            let logged = crate::settinglog::settings(&c, &mut toggles);
            assert_eq!(logged.iter().filter(|(n, _)| ["man_down", "man_down_call", "sp_feed"].contains(&n.as_str())).map(|(n, v)| (n.as_str(), v.as_str())).collect::<Vec<_>>(), [("man_down", want)]);
            c.run(&mut toggles, "hud_scale 1.5", &mut Vec::new());
            file.save(&c, &mut toggles, &mut Vec::new());
            let text = std::fs::read_to_string(&cfg).unwrap();
            assert!(!text.contains("man_down_call") && !text.contains("sp_feed"), "{old:?}: {text:?}");
        }
        // The launcher's row reads an old config the same way
        #[cfg(feature = "launcher")]
        {
            use rogue_reborn::launcher::settings::{self, Value};
            let mut toggles = Toggles::new(&Args::default(), 0);
            let c = console(&mut toggles);
            let table = rogue_reborn::cvar::Table::of(c.cvars(), &mut toggles);
            let o = rogue_reborn::launcher::options::Options::default();
            let rows = settings::extra_rows(&table, &|n| value_in("man_down_call 1\nsp_feed 0\n", n));
            let found: Vec<_> = rows.iter().flat_map(|g| &g.1).filter(|r| ["man_down", "man_down_call", "sp_feed"].contains(&r.key)).collect();
            assert_eq!(found.iter().map(|r| r.key).collect::<Vec<_>>(), ["man_down"]);
            assert_eq!(found[0].value(), Value::Word("voice".into()));
            assert_eq!(found[0].labels, ["Off", "Voice call", "Voice call and lines"]);
        }
    }

    #[test]
    fn viewsize_steps_the_view_a_level_from_its_keys_and_stops_at_the_ends() {
        use rogue_reborn::viewport::level_of_setting;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        // = and - do it from the start
        let tap = |c: &mut rogue_reborn::console::Console<Toggles>, t: &mut Toggles, key: Input| {
            c.press(t, key, &mut Vec::new());
            c.release(key);
        };
        tap(&mut c, &mut toggles, Input::Minus);
        assert_eq!(level_of_setting(toggles.view_level), 7);
        tap(&mut c, &mut toggles, Input::Equals);
        tap(&mut c, &mut toggles, Input::Equals);
        tap(&mut c, &mut toggles, Input::Equals);
        assert_eq!(level_of_setting(toggles.view_level), 10, "stops at the largest");
        for _ in 0..12 {
            tap(&mut c, &mut toggles, Input::Minus);
        }
        assert_eq!(level_of_setting(toggles.view_level), 1, "stops at the smallest");
        c.run(&mut toggles, "viewsize 5", &mut out);
        assert_eq!(level_of_setting(toggles.view_level), 5);
        c.run(&mut toggles, "viewsize 11", &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(rogue_reborn::console::is_bindable("viewsize bigger") && rogue_reborn::console::is_bindable("viewsize 9") && !rogue_reborn::console::is_bindable("viewsize 0"));
    }

    #[test]
    fn g_toggles_the_maps_mode_and_o_detonates() {
        use rogue_reborn::console::ClientCommand;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        assert_eq!(toggles.action_page, 0, "the member page to start with");
        let mut tap = |c: &mut rogue_reborn::console::Console<Toggles>, t: &mut Toggles, key: Input| {
            let said = c.press(t, key, &mut Vec::new());
            c.release(key);
            said
        };
        assert_eq!(tap(&mut c, &mut toggles, Input::G), None, "G is a key of the strip, not a command to the sim");
        assert_eq!(toggles.action_page, 1, "the maps");
        assert_eq!(rogue_reborn::strip::PageMode::from_setting(toggles.action_page), rogue_reborn::strip::PageMode::Maps);
        tap(&mut c, &mut toggles, Input::G);
        assert_eq!(toggles.action_page, 0, "again, and the member page is back");
        // U turns the members or the maps to the orders, and the orders back to the members; G
        // turns the orders to the maps
        for (key, page) in [(Input::U, 2), (Input::U, 0), (Input::G, 1), (Input::U, 2), (Input::G, 1), (Input::G, 0)] {
            assert_eq!(tap(&mut c, &mut toggles, key), None);
            assert_eq!(toggles.action_page, page, "{key:?}");
        }
        // The charges are set off from O; G no longer does
        assert_eq!(tap(&mut c, &mut toggles, Input::O), Some(ClientCommand::Detonate));
        assert_eq!(c.bindings().get(Input::G).map(|t| c.target_text(t)).as_deref(), Some("actionbar maps"));
        assert_eq!(c.bindings().get(Input::U).map(|t| c.target_text(t)).as_deref(), Some("actionbar orders"));
        // Bindable, so the controls menu and the pad's command list offer them
        assert!(rogue_reborn::console::is_bindable("actionbar maps") && rogue_reborn::console::is_bindable("actionbar orders") && !rogue_reborn::console::is_bindable("actionbar"));
        // The page is the original's own, not saved
        let id = c.cvars().find("action_page").expect("an action_page setting");
        assert!(!c.cvars().get(id).archived);
        // The alternative preset has no map key (G is freed) and keeps its Insert for the charges
        let mut out = Vec::new();
        c.run(&mut toggles, "bindpreset tactical", &mut out);
        assert_eq!(c.bindings().get(Input::G), None);
        assert_eq!(tap(&mut c, &mut toggles, Input::Insert), Some(ClientCommand::Detonate));
    }

    #[test]
    fn the_view_starts_at_level_8_unsaved_and_the_stored_range_is_zero_to_nine() {
        use rogue_reborn::viewport::level_of_setting;
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(level_of_setting(toggles.view_level), 8);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("view_level").expect("a view_level setting");
        assert!(!c.cvars().get(id).archived, "the level is not saved between missions");
        let mut out = Vec::new();
        c.run(&mut toggles, "view_level 0", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(level_of_setting(toggles.view_level), 1);
        c.run(&mut toggles, "view_level 8", &mut out);
        assert_eq!(level_of_setting(toggles.view_level), 9);
        c.run(&mut toggles, "view_level 9", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(level_of_setting(toggles.view_level), 10);
        c.run(&mut toggles, "view_level 10", &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(level_of_setting(toggles.view_level), 10);
    }

    #[test]
    fn a_mission_starts_with_the_action_display_chosen_and_a_size_set_since_stays() {
        use rogue_reborn::viewport::level_of_setting;
        for (choice, level) in [(0, 8), (1, 9), (2, 10)] {
            let mut toggles = Toggles::new(&Args::default(), 0);
            toggles.action_display = choice;
            toggles.start_view();
            assert_eq!(level_of_setting(toggles.view_level), level);
            toggles.view_level = 4;
            toggles.start_view();
            assert_eq!(toggles.view_level, 4, "only as the mission starts");
        }
        // A size asked for on the command line is not the setting's to change
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.view_level = 3;
        toggles.action_display = 2;
        toggles.start_view();
        assert_eq!(toggles.view_level, 3);
    }

    #[test]
    fn either_hud_has_the_whole_window_for_a_view_whatever_the_level() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        for style in [0, 1] {
            toggles.hud_style = style;
            for level in 0..9 {
                toggles.view_level = level;
                assert_eq!(toggles.view_rect([1920, 1080]), [0, 0, 1920, 1080], "style {style}, level {}", level + 1);
            }
        }
    }

    #[test]
    fn the_par_plus_settings_are_enhancements() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        // Every enhancement: its two values differ, or it says why they do not
        for v in c.cvars().iter() {
            let rogue_reborn::cvar::Origin::Enhancement { original, enhanced } = v.origin() else { continue };
            let id = c.cvars().find(v.name).unwrap();
            let same = c.cvars().parse(id, &toggles, original) == c.cvars().parse(id, &toggles, enhanced);
            assert_eq!(same, SAME_BOTH_WAYS.iter().any(|(n, _)| *n == v.name), "{}: original {original:?}, enhanced {enhanced:?}", v.name);
            // Where the built-in default is not the original value, it is known
            let default_is_original = c.cvars().parse(id, &toggles, original).ok() == Some(v.default());
            assert_eq!(!default_is_original, DEFAULT_NOT_THE_ORIGINALS.contains(&v.name), "{}: the built-in default against the original value {original:?}", v.name);
        }
        let mut names = vec!["map_plans", "plan_names", "tactical_maps", "hunt_safe_distance", "hunt_uncapped", "hunt_teams", "man_down", "flash_wash", "hostage_flash", "hostages_hold_back", "effective_flashes", "smoke_cloud", "doors_stop_blasts", "body_clearance", "cam3p_modern", "cam3p_back", "cam3p_up", "cam3p_side", "cam3p_left", "death_fall_speed", "fog_distance", "zoom_hold", "throw_to_gun", "pad_dpad_zoom", "handling", "lean_move", "pad_analog_walk", "team_room_entry", "hear_through_walls", "footsteps_heard", "walk_to_any_sound", "panic_to_cover", "room_centre_patrol", "team_wait_arcs", "snipe_anywhere", "casings", "fx_extras", "dynamic_blast_light", "music_mission", "menu_scale", "quick_restart", "aim_fov_scale", "aim_time", "aim_assist", "hud_style", "sensor_panel", "hud_panels", "hud_waypoints", "hud_waypoint_action", "hud_classic_waypoints", "hud_context_icon", "hud_map", "hud_dev", "hud_max_aspect", "hud_look", "hud_strip", "hud_strip_scale", "hud_strip_opacity", "blast_whiteout", "near_miss_whiz", "corpse_wounds", "sound_soft_edge", "sound_doppler", "hrtf_low_angle", "room_reverb_fade", "room_echo_level", "menu_music_volume", "rate_of_fire", "testrun_card_size", "rainbow_ai", "team_size", "elite_balance", "elite_player_senses", "elite_night_dark", "elite_night_hold", "results_stats", "fire_mode_announce", "crosshair_bloom", "leaf_concealment", "fluid_doors", "pad_pointer", "lan_hunt", "movie_fit"];
        if cfg!(feature = "viewmodel") {
            names.extend(["viewmodel_ads", "viewmodel_arms", "viewmodel_arms_fov"]);
        }
        for name in names {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert!(matches!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { .. }), "{name} is an enhancement");
        }
        // The original's own settings are the original's
        for name in ["view_level", "r_fog", "r_sky", "r_dynamiclighting", "blood", "character_shadows", "gamma", "language", "reticle_set", "show_tooltips", "start_prompt", "prompt_execute", "prompt_default_plan", "friendly_fire", "music", "music_volume", "sensitivity", "menu_music", "master_sound", "master_sound_volume", "ambient_sound", "gunshot_sound", "footstep_sound", "radio_sound", "shell_sound", "shell_sound_volume", "room_reverb", "max_sounds", "sound_hrtf", "bullet_holes", "detail_level", "always_run", "auto_targeting", "mouse_look", "action_display", "unlimited_practice", "invert_mouse", "map_zoom", "use_action_gamma", "projected_textures", "show_weatherfx", "retain_gun_models", "lod_skip", "mip_skip", "texture_filtering", "particle_fountains", "darkmaps", "antialiased_fonts"] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Original, "{name} is the original's");
        }
    }

    #[test]
    fn leaves_as_concealment_is_a_setting_of_ours_off_as_the_original_is() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        assert!(!toggles.live_settings().leaf_concealment, "stock");
        let mut out = Vec::new();
        c.run(&mut toggles, "leaf_concealment 1", &mut out);
        assert!(toggles.live_settings().leaf_concealment, "{out:?}");
    }

    #[test]
    fn terrorists_hear_footsteps_is_off_until_it_is_set_and_logged_with_the_run() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("footsteps_heard").expect("a footsteps_heard setting");
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "1" });
        assert!(!toggles.live_settings().footsteps_heard, "stock");
        let logged = crate::settinglog::settings(&c, &mut toggles);
        assert!(logged.iter().any(|(n, v)| n == "footsteps_heard" && v == "0"), "{logged:?}");
        let mut out = Vec::new();
        c.run(&mut toggles, "footsteps_heard 1", &mut out);
        assert!(toggles.live_settings().footsteps_heard);
    }

    #[test]
    fn the_low_angle_of_3d_headphone_sound_is_softened_by_default_and_logged_with_the_run() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        assert_eq!(toggles.hrtf_low_angle, rogue_reborn::sound::HRTF_LOW_ANGLE, "the owner's pick (2026-12-19)");
        let id = c.cvars().find("hrtf_low_angle").expect("a hrtf_low_angle setting");
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "90", enhanced: "20" });
        c.run(&mut toggles, "hrtf_low_angle 90", &mut out);
        assert_eq!(toggles.hrtf_low_angle, rogue_reborn::sound::HRTF_LOW_ANGLE_ORIGINAL);
        // Saved, so the run's settings (events.jsonl and the F2 dump) carry it
        let logged = crate::settinglog::settings(&c, &mut toggles);
        assert!(logged.iter().any(|(n, v)| n == "hrtf_low_angle" && v == "90"), "{logged:?}");
    }

    #[test]
    fn unchecking_a_sound_row_stores_a_volume_of_0_and_the_rows_are_the_originals() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        assert_eq!(toggles.sound_levels, rogue_reborn::sound::Levels::default());
        c.run(&mut toggles, "gunshot_sound_volume 0.5", &mut out);
        assert_eq!(toggles.sound_levels.gunshot.volume, 0.5);
        c.run(&mut toggles, "gunshot_sound 0", &mut out);
        assert!(!toggles.sound_levels.gunshot.on);
        assert_eq!(toggles.sound_levels.gunshot.volume, 0.0, "unchecked stores 0");
        assert_eq!(toggles.sound_levels.footstep.volume, 1.0, "the other rows are as they were");
        for name in ["master_sound", "ambient_sound", "footstep_sound", "radio_sound", "shell_sound"] {
            c.run(&mut toggles, &format!("{name} 0"), &mut out);
        }
        let l = toggles.sound_levels;
        assert_eq!([l.master, l.ambient, l.footstep, l.radio, l.interface].map(|r| r.volume), [0.0; 5]);
        // USE MAXIMAL SOUNDS starts off
        assert!(!Toggles::new(&Args::default(), 0).max_sounds);
    }

    #[test]
    fn the_default_card_size_is_100_percent_and_the_setting_changes_it() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(crate::testrun_card::size(toggles.testrun_card_size), 1.0);
        let mut c = console(&mut toggles);
        for (name, scale) in [("125%", 1.25), ("150%", 1.5), ("0", 1.0)] {
            c.run(&mut toggles, &format!("testrun_card_size {name}"), &mut Vec::new());
            assert_eq!(crate::testrun_card::size(toggles.testrun_card_size), scale, "{name}");
        }
        c.run(&mut toggles, "testrun_card_size 200%", &mut Vec::new());
        assert_eq!(toggles.testrun_card_size, 0, "a size it does not offer is refused");
    }

    #[test]
    fn a_strip_saved_by_an_older_version_stands_over_the_view() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        for (saved, now) in [("original", "overlay"), ("2", "split"), ("0", "overlay"), ("3", "compact"), ("1", "overlay"), ("compact", "compact")] {
            c.run(&mut toggles, &format!("hud_strip {saved}"), &mut out);
            assert_eq!(toggles.hud_strip, now, "{saved}: {out:?}");
        }
    }

    #[test]
    fn the_strips_settings_are_saved_enhancements_with_their_values() {
        use rogue_reborn::cvar::Origin;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        for (name, original, enhanced) in [("hud_strip", "overlay", "overlay"), ("hud_strip_scale", "1", "1"), ("hud_strip_opacity", "1", "1")] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert!(c.cvars().get(id).archived, "{name} is saved");
            assert!(matches!(c.cvars().get(id).origin(), Origin::Enhancement { original: o, enhanced: e } if o == original && e == enhanced), "{name}");
        }
        assert_eq!((toggles.hud_strip, toggles.hud_strip_scale, toggles.hud_strip_opacity), ("overlay", 1.0, 1.0));
        // Any size between the ends, not steps
        c.run(&mut toggles, "hud_strip_scale 0.63", &mut Vec::new());
        assert_eq!(toggles.hud_strip_scale, 0.63);
    }

    #[test]
    fn hud_style_is_an_enhancement_whose_enhanced_value_is_modern() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let id = c.cvars().find("hud_style").expect("a hud_style setting");
        let v = c.cvars().get(id);
        assert_eq!(v.origin(), rogue_reborn::cvar::Origin::Enhancement { original: "original", enhanced: "modern" });
        assert_eq!(c.cvars().parse(id, &toggles, "modern"), Ok(rogue_reborn::cvar::Value::Int(rogue_reborn::hud_modern::HudStyle::Modern as usize)));
        assert_eq!(c.cvars().parse(id, &toggles, "original"), Ok(rogue_reborn::cvar::Value::Int(rogue_reborn::hud_modern::HudStyle::Original as usize)));
    }

    #[test]
    fn the_panel_follows_the_hud_on_auto() {
        use rogue_reborn::hud_modern::{HudStyle, sensor_panel_shown};
        let toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(toggles.sensor_panel, 0, "auto to begin with");
        assert!(sensor_panel_shown(0, HudStyle::Modern as usize));
        assert!(!sensor_panel_shown(0, HudStyle::Original as usize));
    }

    #[test]
    fn on_and_off_override_the_hud() {
        use rogue_reborn::hud_modern::{HudStyle, sensor_panel_shown};
        for hud in [HudStyle::Modern as usize, HudStyle::Original as usize] {
            assert!(sensor_panel_shown(1, hud), "on shows it with either HUD");
            assert!(!sensor_panel_shown(2, hud), "off never shows it");
        }
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        c.run(&mut toggles, "sensor_panel on", &mut out);
        assert_eq!(toggles.sensor_panel, 1);
        c.run(&mut toggles, "sensor_panel off", &mut out);
        assert_eq!(toggles.sensor_panel, 2);
        assert!(c.cvars().get(c.cvars().find("sensor_panel").unwrap()).archived, "saved");
    }

    #[test]
    fn sensor_panel_is_an_enhancement_whose_enhanced_value_is_auto() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let id = c.cvars().find("sensor_panel").expect("a sensor_panel setting");
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "off", enhanced: "auto" });
    }

    #[test]
    fn the_original_huds_waypoint_is_off_to_begin_with_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.hud_classic_waypoints);
        let c = console(&mut toggles);
        let cvar = c.cvars().get(c.cvars().find("hud_classic_waypoints").expect("the setting"));
        assert!(cvar.archived);
        assert_eq!(cvar.origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "1" });
    }

    #[test]
    fn the_waypoint_boxes_and_context_settings_are_on_to_begin_with_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(toggles.hud_panels && toggles.hud_waypoints && toggles.hud_waypoint_action && toggles.hud_context_icon);
        assert_eq!(toggles.hud_stance, 0);
        let mut c = console(&mut toggles);
        for name in ["hud_panels", "hud_waypoints", "hud_waypoint_action", "hud_context_icon"] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            let cvar = c.cvars().get(id);
            assert!(cvar.archived, "{name} is saved");
            assert_eq!(cvar.current(&mut toggles), cvar.default(), "{name} starts at its default");
        }
        let mut out = Vec::new();
        c.run(&mut toggles, "hud_panels 0", &mut out);
        c.run(&mut toggles, "hud_stance prone", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(!toggles.hud_panels && toggles.hud_stance == 3);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(!other.hud_panels, "read back: {text}");
    }

    #[test]
    fn the_dev_readout_is_off_and_the_ultrawide_area_is_16_9_to_begin_with_and_both_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(toggles.hud_dev, "off");
        assert!((toggles.hud_max_aspect - 16.0 / 9.0).abs() < 1e-6);
        let mut c = console(&mut toggles);
        for name in ["hud_dev", "hud_max_aspect"] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            let cvar = c.cvars().get(id);
            assert!(cvar.archived, "{name} is saved");
            assert_eq!(cvar.current(&mut toggles), cvar.default(), "{name} starts at its default");
        }
        let mut out = Vec::new();
        c.run(&mut toggles, "hud_dev 1", &mut out);
        c.run(&mut toggles, "hud_max_aspect 2.4", &mut out);
        assert!(out.is_empty(), "{out:?}");
        // A 1 saved by the on-and-off readout means every row, as it showed
        assert!(toggles.hud_dev == "full" && toggles.hud_max_aspect == 2.4);
        c.run(&mut toggles, "hud_dev 1", &mut out);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(other.hud_dev == "full" && other.hud_max_aspect == 2.4, "read back: {text}");
    }

    #[test]
    fn the_frame_rate_readout_reads_the_old_on_and_off_saves_each_choice_and_steps_through_them() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        for (saved, means) in [("1", "full"), ("0", "off"), ("true", "full"), ("false", "off")] {
            c.run(&mut toggles, &format!("hud_dev {saved}"), &mut out);
            assert_eq!(toggles.hud_dev, means, "{saved}");
        }
        for name in rogue_reborn::perf_panel::MODE_NAMES {
            c.run(&mut toggles, &format!("hud_dev {name}"), &mut out);
            assert_eq!(toggles.hud_dev, name);
            let text = c.config(&mut toggles);
            let mut other = Toggles::new(&Args::default(), 0);
            let mut d = console(&mut other);
            d.load(&mut other, &text, "config.cfg", &mut out);
            assert_eq!(other.hud_dev, name, "read back: {text}");
        }
        assert!(out.is_empty(), "{out:?}");
        // A key bound to it steps through all four and back
        c.run(&mut toggles, "hud_dev off", &mut out);
        for next in ["fps", "compact", "full", "off"] {
            c.run(&mut toggles, "toggle hud_dev", &mut out);
            assert_eq!(toggles.hud_dev, next);
        }
        let id = c.cvars().find("hud_dev").expect("hud_dev");
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "off", enhanced: "off" });
    }

    #[test]
    fn the_huds_width_is_never_narrower_than_16_9_and_a_saved_one_that_is_goes_back_to_it() {
        for bad in ["0", "0.3", "1.5"] {
            let mut toggles = Toggles::new(&Args::default(), 0);
            let mut c = console(&mut toggles);
            let mut out = Vec::new();
            c.load(&mut toggles, &format!("hud_max_aspect {bad}\n"), "config.cfg", &mut out);
            assert!((toggles.hud_max_aspect - 16.0 / 9.0).abs() < 1e-6, "{bad} gave {}", toggles.hud_max_aspect);
        }
    }

    #[test]
    fn the_music_is_on_at_full_volume_to_begin_with_and_both_settings_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(toggles.music);
        assert_eq!(toggles.music_volume, 1.0);
        let mut c = console(&mut toggles);
        for name in ["music", "music_volume"] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert!(c.cvars().get(id).archived, "{name}");
        }
        let mut out = Vec::new();
        c.run(&mut toggles, "music_volume 0.8", &mut out);
        c.run(&mut toggles, "music 0", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!((toggles.music, toggles.music_volume), (false, 0.8));
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert_eq!((other.music, other.music_volume), (false, 0.8));
        // Over the top is kept in range
        c.run(&mut toggles, "music_volume 5", &mut out);
        assert!(toggles.music_volume <= 1.0);
    }

    #[test]
    fn a_mission_has_the_originals_music_to_begin_with_and_the_choice_is_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(rogue_reborn::music::MissionMusic::from_index(toggles.music_mission), rogue_reborn::music::MissionMusic::Par);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("music_mission").expect("a music_mission setting");
        assert!(c.cvars().get(id).archived);
        let mut out = Vec::new();
        c.run(&mut toggles, "music_mission soundtrack", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(rogue_reborn::music::MissionMusic::from_index(toggles.music_mission), rogue_reborn::music::MissionMusic::Plus);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert_eq!(other.music_mission, 1, "read back: {text}");
        c.run(&mut toggles, "music_mission original", &mut out);
        assert_eq!(toggles.music_mission, 0);
    }

    #[test]
    #[cfg(feature = "viewmodel")]
    fn the_arms_are_off_to_begin_with_and_turning_them_on_is_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("viewmodel_arms").expect("an arms setting");
        assert!(c.cvars().get(id).archived);
        assert!(!toggles.viewmodel_arms);
        // Off is the default, so it is not written
        assert!(!c.config(&mut toggles).contains("viewmodel_arms "));
        // With no addon folder where the tests run, turning it on says so, once, and it stays on (the bare gun is drawn)
        let mut out = Vec::new();
        c.run(&mut toggles, "viewmodel_arms 1", &mut out);
        assert!(toggles.viewmodel_arms);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut Vec::new());
        assert!(other.viewmodel_arms, "on is remembered");
        if !rogue_reborn::viewarms::Addon::present() {
            assert_eq!(out.len(), 1, "{out:?}");
            assert!(out[0].contains("addons/arms"), "{out:?}");
        }
    }

    #[test]
    fn the_ledge_climb_is_the_originals_rule_so_it_has_no_setting() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        assert!(c.cvars().find("climb").is_none());
    }

    #[test]
    fn death_fall_speed_is_one_by_default_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("death_fall_speed").expect("a fall speed setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!((toggles.death_fall_speed, toggles.fall_speed()), ("1", 1.0));
        // Each of the four speeds, by its number; nothing else
        let mut out = Vec::new();
        for (text, speed) in [("1.5", 1.5), ("3", 3.0), ("1", 1.0), ("2", 2.0)] {
            c.run(&mut toggles, &format!("death_fall_speed {text}"), &mut out);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(toggles.fall_speed(), speed);
        }
        c.run(&mut toggles, "death_fall_speed 5", &mut out);
        assert!(!out.is_empty() && toggles.fall_speed() == 2.0, "{out:?}");
        out.clear();
        // Saved, and read back by the next game
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty() && other.fall_speed() == 2.0, "{out:?}");
    }

    #[test]
    fn the_hunt_settings_are_off_by_default_and_saved_as_the_game_reads_them() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        for name in ["hunt_safe_distance", "hunt_uncapped"] {
            let id = c.cvars().find(name).expect("a hunt setting");
            assert!(c.cvars().get(id).archived, "{name}");
            assert!(rogue_reborn::shell::tooltip::ours(name).is_some(), "{name} has a tip");
        }
        assert_eq!((toggles.hunt_safe_distance, toggles.hunt_uncapped), ("0", false));
        // Each distance by its metres; nothing else
        let mut out = Vec::new();
        for metres in rogue_reborn::mission::SAFE_DISTANCES {
            c.run(&mut toggles, &format!("hunt_safe_distance {metres}"), &mut out);
            assert!(out.is_empty(), "{out:?}");
            assert_eq!(toggles.hunt_safe_distance, metres);
        }
        c.run(&mut toggles, "hunt_safe_distance 25", &mut out);
        assert!(!out.is_empty() && toggles.hunt_safe_distance == "30", "{out:?}");
        out.clear();
        c.run(&mut toggles, "hunt_safe_distance 20", &mut out);
        c.run(&mut toggles, "hunt_uncapped 1", &mut out);
        // Saved, and read before the next game starts as the session reads it
        let text = c.config(&mut toggles);
        let value = |name: &str| text.lines().filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some(name)).then(|| w.next().map(|v| v.trim_matches('"').to_string())).flatten()
        }).last();
        assert_eq!((value("hunt_safe_distance").as_deref(), value("hunt_uncapped").as_deref()), (Some("20"), Some("1")));
    }

    #[test]
    #[cfg(feature = "viewmodel")]
    fn aiming_narrows_both_views_and_brings_the_gun_to_the_middle_only_with_ads() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let args = Args::default();
        // By default aiming leaves the view as it is, as the original does
        assert_eq!((toggles.world_fov(1.0), toggles.gun_fov(1.0)), (90.0, 54.0));
        toggles.aim_fov_scale = 0.8;
        assert_eq!((toggles.world_fov(0.0), toggles.gun_fov(0.0)), (90.0, 54.0));
        assert!((toggles.world_fov(1.0) - 72.0).abs() < 1e-3 && (toggles.gun_fov(1.0) - 43.2).abs() < 1e-3);
        let rifle = GunClass::Rifle;
        assert_eq!(toggles.gun_pose(&args, rifle, 0.0), rifle.pose());
        // By default the gun stays at the hip when aiming
        assert_eq!(toggles.gun_pose(&args, rifle, 1.0), rifle.pose());
        toggles.viewmodel_ads = true;
        assert_eq!(toggles.gun_pose(&args, rifle, 1.0).x, 0.0);
        // --viewmodel-offset moves it, and the aim still centres it
        let placed = Args { viewmodel_offset: Some([1.0, 2.0, 3.0]), ..Args::default() };
        let (base, moved) = (rifle.pose(), toggles.gun_pose(&placed, rifle, 0.0));
        assert_eq!((moved.x - base.x, moved.y - base.y, moved.z - base.z, moved.yaw), (1.0, 2.0, 3.0, base.yaw));
        assert_eq!(toggles.gun_pose(&placed, rifle, 1.0).x, 0.0);
    }

    #[test]
    #[cfg(feature = "viewmodel")]
    fn the_settings_offset_the_class_pose_and_start_at_nothing() {
        let args = Args::default();
        let mut toggles = Toggles::new(&args, 0);
        for class in GunClass::ALL {
            assert_eq!(toggles.gun_pose(&args, class, 0.0), class.pose());
        }
        toggles.viewmodel_x = 2.0;
        toggles.viewmodel_pitch = 3.0;
        let (base, moved) = (GunClass::Pistol.pose(), toggles.gun_pose(&args, GunClass::Pistol, 0.0));
        assert_eq!((moved.x - base.x, moved.pitch - base.pitch, moved.y, moved.z), (2.0, 3.0, base.y, base.z));
    }

    #[test]
    fn defaults_match_owner_decision() {
        // The additions the original does not have start off, so the defaults play like it (owner,
        // 2026-12-07); each stays a setting to turn on
        let toggles = Toggles::new(&Args::default(), 0);
        assert!(!toggles.lean_move && !toggles.team_room_entry && !toggles.smoke_cloud && !toggles.doors_stop_blasts);
        assert_eq!(toggles.fall_speed(), 1.0);
        assert!(!toggles.modern_handling());
    }

    // The help text and the tip give the spread factors a player and an operative get: their walk
    // is a shuffle and their run a run (sim's pace), never `MODERN`'s walk or fast walk
    #[test]
    fn handlings_help_says_what_plays() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let help = c.cvars().get(c.cvars().find("handling").unwrap()).description;
        assert!(help.contains("the spread stays tight up to a walk and only a sprint blooms it"), "{help}");
        let tip = rogue_reborn::shell::tooltip::OURS.iter().find(|t| t.0 == "handling").unwrap().1;
        assert!(tip.contains("tight at a walk, wide on a sprint"), "{tip}");
    }

    #[test]
    fn the_preferred_rate_of_fire_is_the_one_setting_of_what_every_gun_starts_in() {
        use rogue_reborn::sim::arms::{StartModes, StartPref};
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        assert_eq!(toggles.rate_of_fire, 0, "full auto: each gun's own first mode, as before");
        assert_eq!(toggles.start_modes(), StartModes::default());
        assert!(!c.cvars().iter().any(|v| v.name.starts_with("start_mode")), "a second setting for the same thing");
        for (word, code, pref) in [("burst", 1, StartPref::Burst), ("single", 2, StartPref::Single), ("auto", 0, StartPref::Inherit), ("safety", 3, StartPref::Safety), ("0", 0, StartPref::Inherit), ("3", 3, StartPref::Safety)] {
            c.run(&mut toggles, &format!("rate_of_fire {word}"), &mut out);
            assert_eq!((toggles.rate_of_fire, toggles.start_modes(), toggles.start_global()), (code, StartModes([pref; 4]), pref), "{word}");
        }
        assert!(out.is_empty(), "{out:?}");
        let text = c.config(&mut toggles);
        assert!(text.contains("rate_of_fire 3") && !text.contains("start_mode"), "{text}");
        // A config saved while each class of gun had a row of its own is read with the rows left out
        let old = "start_mode_rifle single\nstart_mode_smg burst\nstart_mode_shotgun original\nstart_mode_pistol auto\nrate_of_fire 1\n";
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, old, "config.cfg", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(other.start_modes(), StartModes([StartPref::Burst; 4]));
    }

    #[test]
    fn the_fire_mode_announce_is_off_by_default_and_an_addition_the_enhanced_settings_turn_on() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        assert!(!toggles.fire_mode_announce);
        let id = c.cvars().find("fire_mode_announce").expect("a fire_mode_announce setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Enhancement { original: "0", enhanced: "1" });
    }

    #[test]
    fn the_originals_bullet_number_is_the_slider_and_the_old_picks_are_gone() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        assert_eq!(toggles.bullet_holes, 400.0, "the most, to begin with");
        c.run(&mut toggles, "bullet_holes 240", &mut out);
        assert_eq!(toggles.bullet_holes, 240.0);
        c.run(&mut toggles, "bullet_holes 400", &mut out);
        assert_eq!(toggles.bullet_holes, 400.0);
        c.run(&mut toggles, "bullet_holes 2000", &mut out);
        assert_eq!(out.len(), 1, "the slider's top is the setting's top: {out:?}");
        assert_eq!(toggles.bullet_holes, 400.0);
        let id = c.cvars().find("bullet_holes").unwrap();
        assert!(c.cvars().get(id).archived);
        assert_eq!(c.cvars().get(id).origin(), rogue_reborn::cvar::Origin::Original);
    }

    #[test]
    fn a_mission_with_gore_off_has_no_blood_whatever_the_setting() {
        let mut t = Toggles::new(&Args::default(), 0);
        assert!(t.blood_on() && t.blood_pools());
        t.mission_gore_off = true;
        assert!(t.blood && !t.blood_on() && !t.blood_pools());
    }

    #[test]
    fn the_blood_pool_needs_projected_textures_as_well_as_blood() {
        let mut t = Toggles::new(&Args::default(), 0);
        assert!(t.blood_pools());
        t.projected_textures = false;
        assert!(!t.blood_pools());
        t.projected_textures = true;
        t.blood = false;
        assert!(!t.blood_pools());
    }

    #[test]
    fn the_detail_level_and_the_settings_its_presets_keep_start_at_their_best_and_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        assert_eq!(toggles.detail_level, 2);
        assert_eq!(toggles.texture_filtering, TEXTURE_FILTERING_NAMES.len() - 1);
        // What the preset names is a setting, saved, and at high's value to start with
        for (name, value) in rogue_reborn::shell::detail_preset(2) {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert!(c.cvars().get(id).archived, "{name}");
            let now = match c.cvars().get(id).current(&mut toggles) {
                rogue_reborn::cvar::Value::Bool(b) => b as u8 as f32,
                rogue_reborn::cvar::Value::Int(i) => i as f32,
                rogue_reborn::cvar::Value::Float(f) => f,
                other => panic!("{name}: {other:?}"),
            };
            // The ring and the filtering start at the most there is, past what a pick of high writes
            if name != "bullet_holes" && name != "texture_filtering" {
                assert_eq!(now, value, "{name}");
            }
        }
    }

    // Owner 2026-12-16: elite teammates "should use the modern handling like the player"
    #[test]
    fn elite_teammates_bring_modern_handling_unless_that_part_is_off() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(toggles.handling, "original");
        assert!(!toggles.modern_handling(), "original teammates: the setting decides");
        toggles.rainbow_ai = "elite";
        assert!(toggles.modern_handling(), "elite: modern whatever the setting says");
        toggles.elite_off = "handling";
        assert!(!toggles.modern_handling(), "the part off gives the setting back");
        toggles.elite_off = "cover";
        assert!(toggles.modern_handling());
        toggles.rainbow_ai = "original";
        toggles.handling = "modern";
        assert!(toggles.modern_handling());
    }

    #[test]
    fn handling_is_original_by_default_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("handling").expect("a handling setting");
        assert!(c.cvars().get(id).archived);
        assert_eq!((toggles.handling, toggles.modern_handling()), ("original", false));
        let mut out = Vec::new();
        c.run(&mut toggles, "handling modern", &mut out);
        assert!(out.is_empty() && toggles.modern_handling(), "{out:?}");
        c.run(&mut toggles, "handling arcade", &mut out);
        assert!(!out.is_empty() && toggles.modern_handling(), "{out:?}");
        out.clear();
        // Saved, and read back by the next game
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty() && other.modern_handling(), "{out:?}");
    }

    #[test]
    fn tactical_maps_is_off_by_default_and_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("tactical_maps").expect("a tactical_maps setting");
        assert!(c.cvars().get(id).archived);
        assert!(!toggles.tactical_maps);
        let mut out = Vec::new();
        c.run(&mut toggles, "tactical_maps 1", &mut out);
        assert!(out.is_empty() && toggles.tactical_maps, "{out:?}");
        // Saved, and read back by the next game
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty() && other.tactical_maps, "{out:?}");
    }

    #[test]
    fn the_tactical_views_are_off_by_default_and_not_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        assert_eq!((toggles.r_navmesh, toggles.r_cover, toggles.r_sightings, toggles.nav_goal), (0, false, false, None));
        for name in ["r_navmesh", "r_cover", "r_sightings"] {
            let id = c.cvars().find(name).unwrap_or_else(|| panic!("a {name} setting"));
            assert!(!c.cvars().get(id).archived, "{name} is a debug view: not saved");
        }
        let mut out = Vec::new();
        for line in ["r_navmesh 2", "r_cover 1", "r_sightings 1"] {
            c.run(&mut toggles, line, &mut out);
        }
        assert!(out.is_empty(), "{out:?}");
        assert_eq!((toggles.r_navmesh, toggles.r_cover, toggles.r_sightings), (2, true, true));
        c.run(&mut toggles, "r_navmesh 3", &mut out);
        assert!(!out.is_empty() && toggles.r_navmesh == 2, "0 to 2 only: {out:?}");
        // Not written to the config
        let text = c.config(&mut toggles);
        assert!(!text.contains("r_navmesh") && !text.contains("r_cover") && !text.contains("r_sightings"), "{text}");
    }

    #[test]
    fn navgoal_sets_and_clears_the_goal() {
        use rogue_reborn::console::ClientCommand;
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let mut out = Vec::new();
        let mut run = |c: &mut Console<Toggles>, t: &mut Toggles, line: &str| {
            out.clear();
            let got = c.run(t, line, &mut out);
            if let Some(ClientCommand::NavGoal(goal)) = got {
                t.set_nav_goal(goal);
            }
            (got, out.clone())
        };
        let (got, said) = run(&mut c, &mut toggles, "navgoal 31170,32987,31395");
        assert_eq!(got, Some(ClientCommand::NavGoal(Some([31170, 32987, 31395]))), "{said:?}");
        assert_eq!(toggles.nav_goal, Some([31170.0, 32987.0, 31395.0]));
        // A point given with fractions is rounded to the unit
        run(&mut c, &mut toggles, "navgoal 1.4,-2.6,3");
        assert_eq!(toggles.nav_goal, Some([1.0, -3.0, 3.0]));
        let (got, _) = run(&mut c, &mut toggles, "navgoal off");
        assert_eq!(got, Some(ClientCommand::NavGoal(None)));
        assert_eq!(toggles.nav_goal, None);
        toggles.set_nav_goal(Some([5, 6, 7]));
        for bad in ["navgoal", "navgoal 1,2", "navgoal 1,2,x", "navgoal 1 2 3", "navgoal on"] {
            let (got, said) = run(&mut c, &mut toggles, bad);
            assert!(got.is_none() && said.iter().any(|l| l.contains("usage")), "{bad}: {said:?}");
        }
        assert_eq!(toggles.nav_goal, Some([5.0, 6.0, 7.0]), "a bad line leaves the goal");
        // A key can hold it, and the bind line reads back
        run(&mut c, &mut toggles, "bind F9 \"navgoal 1,2,3\"");
        let (_, said) = run(&mut c, &mut toggles, "bind F9");
        assert_eq!(said, ["bind F9 \"navgoal 1,2,3\""]);
    }

    #[test]
    fn no_card_changes_a_setting_after_its_last_wait() {
        // The scene goes on after its steps: the tester still plays it, and the state lines are
        // measured when they answer. A setting changed after the last wait or walk acts then, in
        // the middle of what the tester is checking (a card that turned friendly fire back on
        // there let the tester's own shots kill the team). The runner puts the settings back after
        // every card, and a test run never saves them, so a card has no need to.
        use rogue_reborn::testrun::{List, Step, BUILTIN};
        let mut toggles = Toggles::new(&Args::default(), 0);
        let c = console(&mut toggles);
        let setting = |line: &str| {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                ["toggle", name, ..] => c.cvars().find(name).is_some(),
                [name, _, ..] => c.cvars().find(name).is_some(),
                _ => false,
            }
        };
        let mut found = Vec::new();
        for (name, text) in BUILTIN {
            let list = List::parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            for t in &list.tests {
                let last = t.steps.iter().rposition(|s| matches!(s, Step::Wait(_) | Step::Walk { .. }));
                for s in &t.steps[last.map_or(0, |i| i + 1)..] {
                    if let Step::Console(line) = s {
                        if setting(line) {
                            found.push(format!("{}/{}: console {line}", list.id, t.id));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "settings changed after the last wait, while the tester is still in the scene: {found:?}");
    }

    // The aim assist is for a shot the pad fires: mouse or key fire never takes it, even when the pad did something else in the same frame
    #[test]
    fn the_pad_assist_is_for_pad_fire_only_review() {
        use rogue_reborn::binds::Input;
        let mut t = Toggles::new(&Args::default(), 0);
        t.pad_active = true;
        assert!(!t.pad_fires(), "nothing fires");
        t.attack_input(Input::Mouse1, true);
        assert!(!t.pad_fires(), "the mouse fires, though the pad moved the view this frame");
        t.attack_input(Input::PadRt, true);
        assert!(!t.pad_fires(), "the mouse still holds it");
        t.attack_input(Input::Mouse1, false);
        assert!(t.pad_fires(), "the pad alone");
        t.attack_input(Input::PadRt, false);
        assert!(!t.pad_fires());
    }

    // Under modern handling the look follows the view as shown, ADS and optic together; otherwise it is as it was
    #[test]
    fn one_aim_transition_sets_the_looks_gain_from_the_shown_view_only_under_modern_handling() {
        let mut t = Toggles::new(&Args::default(), 0);
        t.sensitivity = 1.0;
        t.fov = 100.0;
        t.aim_fov_scale = 0.8;
        t.zoom_factor = 2.0;
        let legacy = t.look_sensitivity(1.0);
        assert!((legacy - 0.8 / 2.0).abs() < 1e-6, "{legacy}");
        t.modern_view = true;
        let shown = t.world_fov(1.0);
        let want = rogue_reborn::fov::view_gain(shown, t.fov);
        assert!((t.look_sensitivity(1.0) - want).abs() < 1e-6);
        assert!((t.look_sensitivity(1.0) - legacy).abs() > 1e-3, "it is the tangent ratio, not the angle ratio");
        t.modern_view = false;
        assert_eq!(t.look_sensitivity(1.0), legacy);
    }
}

#[cfg(test)]
mod order_queue_tests {
    use super::Pressed;
    use rogue_reborn::sim::squad::Command;

    #[test]
    fn two_orders_in_one_frame_both_go_out_in_the_order_pressed() {
        let mut p = Pressed::default();
        assert!(p.give_order(Command::TeamFlash));
        assert!(!p.give_order(Command::GoCode(1)));
        assert_eq!(p.squad.take(), Some(Command::TeamFlash));
        p.promote_queued_order();
        assert_eq!(p.squad.take(), Some(Command::GoCode(1)));
        p.promote_queued_order();
        assert_eq!(p.squad, None);
    }
}
