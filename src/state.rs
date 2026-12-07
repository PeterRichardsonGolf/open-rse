use std::time::Instant;
use rogue_reborn::console::Console;
use rogue_reborn::cvar::Cvar;
#[cfg(feature = "viewmodel")]
use rogue_reborn::fov::{GunClass, Pose};
use rogue_reborn::fov::{look_scale, zoomed};
use rogue_reborn::gesture::{Gestures, TapKind};
use crate::args::Args;
use crate::SPRITE_MODES;

// Settings that keys and console commands change, and requests such as a dump or a restart
pub struct Toggles {
    pub textured: bool,
    pub sky: bool,
    pub first_person: bool,
    pub third_person: bool,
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
    // A test run's mark: where to write the dump (without its extension), and the AI events to put beside it
    pub mark: Option<(String, String)>,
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
    // How large the menus over a game are drawn: 0 one pixel a unit, as the original; 1 as large
    // as the shell is drawn
    pub menu_scale: usize,
    // The modern HUD's frame rate, render time and level readout: off unless asked for
    pub hud_dev: bool,
    // The modern HUD's coloured boxes behind its blocks
    pub hud_panels: bool,
    // The next point of the team's plan, as a dot or an arrow, and the action word with it
    pub hud_waypoints: bool,
    pub hud_waypoint_action: bool,
    // The icon of what the use key would do, in the bottom middle box
    pub hud_context_icon: bool,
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
    // A pad's +speed click latches running until the player stops moving or aims
    pub run_latch: bool,
    // The quick menu (Esc in a mission) is open: it has the keys and the pointer
    pub menu_open: bool,
    // A use press with no door in reach climbs onto a ledge ahead (the sim's `climb`)
    pub climb: bool,
    // Walking while leaning (newer tactical shooters' way; the original stands a peek still)
    pub lean_move: bool,
    // Whether your bullets and grenades, and your teammates', hurt teammates (the sim's `friendly_fire`)
    pub friendly_fire: bool,
    // The soundtrack: whether it plays, and how loud next to the master volume
    pub music: bool,
    pub music_volume: f32,
    // What plays in a mission: 0 par (the original: no soundtrack, a sting when the player goes down),
    // 1 plus (the soundtrack as well)
    pub music_mission: usize,
    // Whether a smoke grenade leaves a cloud that stops sight (the sim's `smoke_cloud`)
    pub smoke_cloud: bool,
    // Whether the team goes into the room after a flashbang, frag or breach order of the player's
    // (the squad's `room_entry`)
    pub team_room_entry: bool,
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
    // The original's ActionGammaValue, for the next start: the level and its textures are made with it
    pub gamma: f32,
}

// No offset from the class's pose
// The pack's arms and gun are drawn in a view of their own (see viewmodel_arms_fov)
#[cfg(feature = "viewmodel")]
pub const ARMS_FOV: f32 = 100.0;
#[cfg(feature = "viewmodel")]
pub const VIEWMODEL_OFFSET: Pose = Pose { x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, pitch: 0.0 };

impl Toggles {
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
        rogue_reborn::gadget::zoomed_fov(zoomed(self.fov, self.aim_fov_scale, aim), self.zoom_factor)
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

    // Mouse and pad look, in degrees per cursor unit: finer as the view narrows
    pub fn look_sensitivity(&self, aim: f32) -> f32 {
        self.sensitivity * look_scale(self.aim_fov_scale, aim) / self.zoom_factor.max(1.0)
    }
}

impl Toggles {
    pub fn new(args: &Args, planning_levels: usize) -> Toggles {
        Toggles {
            textured: args.textured,
            sky: !args.no_sky,
            first_person: args.first_person,
            third_person: args.third_person,
            planning_levels,
            planning_level_index: 0,
            lag_meter: args.lag_meter,
            show_portals: args.portals,
            show_collisions: args.collisions,
            sprite_mode: args.sprite_mode as usize % SPRITE_MODES.len(),
            room_debug: args.rooms,
            last_rooms: Vec::new(),
            dump_requested: args.dump,
            mark: None,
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
            aim_fov_scale: 0.8,
            aim_time: 0.15,
            hud_scale: 1.0,
            hud_style: 0,
            menu_scale: 0,
            hud_dev: false,
            hud_panels: true,
            hud_waypoints: true,
            hud_waypoint_action: true,
            hud_context_icon: true,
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
            run_latch: false,
            menu_open: false,
            climb: true,
            lean_move: true,
            friendly_fire: true,
            music: true,
            music_volume: 0.5,
            music_mission: 0,
            smoke_cloud: true,
            team_room_entry: true,
            gestures: Gestures::default(),
            zoom_factor: 1.0,
            fog: true,
            night: false,
            dynamic_lighting: true,
            character_shadows: true,
            blood: true,
            dynamic_blast_light: false,
            gamma: rogue_reborn::lighting::DEFAULT_GAMMA,
        }
    }
}

// Builds the console. It registers a cvar for each setting in Toggles and installs the
// default bindings.
/// The choices of `menu_scale`
pub const MENU_SCALE_NAMES: [&str; 2] = ["original", "large"];

pub fn console(toggles: &mut Toggles) -> Console<Toggles> {
    let mut c = Console::default();
    c.add_cvar(Cvar::bool("r_textured", "draw the textures, or only the wireframe", true, |t: &mut Toggles| &mut t.textured));
    c.add_cvar(Cvar::bool("r_fog", "the mission's distance fog (the original's ShowFog)", true, |t: &mut Toggles| &mut t.fog).archived());
    c.add_cvar(Cvar::bool("r_dynamiclighting", "light the characters by the level's lights (the original's DynamicLighting); off, they are a flat half grey", true, |t: &mut Toggles| &mut t.dynamic_lighting).archived());
    c.add_cvar(Cvar::bool("blood", "blood: the pool that spreads under a corpse (the original's GoreOn, on by default)", true, |t: &mut Toggles| &mut t.blood).archived());
    c.add_cvar(Cvar::bool("character_shadows", "the foot shadows under the characters (the original's CharacterShadows)", true, |t: &mut Toggles| &mut t.character_shadows).archived());
    c.add_cvar(Cvar::bool("dynamic_blast_light", "blasts and muzzle flashes light the world and the characters near them (an addition: the original relights nothing, its flashes are sprites)", false, |t: &mut Toggles| &mut t.dynamic_blast_light).archived());
    c.add_cvar(Cvar::float("gamma", "the original's ActionGammaValue for the 3D world: below 1 darkens, above 1 brightens; the level and its textures are made with it as they load, so it applies from the next start", rogue_reborn::lighting::DEFAULT_GAMMA, (0.1, 3.0), false, |t: &mut Toggles| &mut t.gamma).archived()
        .on_change(|_| Some("gamma applies from the next start".to_string())));
    c.add_cvar(Cvar::bool("r_sky", "draw the level's sky", true, |t: &mut Toggles| &mut t.sky));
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
    c.add_cvar(Cvar::float("sensitivity", "mouse look, in degrees per cursor unit", 0.1, (0.0, 10.0), true, |t: &mut Toggles| &mut t.sensitivity).archived());
    c.add_cvar(Cvar::float("fov", "the world's field of view in degrees across at 4:3; a wider screen sees more across", 90.0, (50.0, 130.0), false, |t: &mut Toggles| &mut t.fov).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_fov", "the held gun's own field of view, as fov is given", 54.0, (30.0, 110.0), false, |t: &mut Toggles| &mut t.viewmodel_fov).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_x", "moves the gun to the right of its place, in view units (about a centimetre)", VIEWMODEL_OFFSET.x, (-60.0, 60.0), false, |t: &mut Toggles| &mut t.viewmodel_x).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_y", "moves the gun up from its place, in view units", VIEWMODEL_OFFSET.y, (-60.0, 60.0), false, |t: &mut Toggles| &mut t.viewmodel_y).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_z", "moves the gun forward from its place, in view units", VIEWMODEL_OFFSET.z, (-30.0, 200.0), false, |t: &mut Toggles| &mut t.viewmodel_z).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::bool("viewmodel_ads", "aiming brings the gun to the middle of the view (off: it stays at the hip)", false, |t: &mut Toggles| &mut t.viewmodel_ads).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::bool("viewmodel_arms", "draw first-person arms holding a gun from the gun catalog in place of the Black Ops model (an addition: the original has none; needs the converted addons/arms folder, and any weapon the catalog does not map keeps its Black Ops model; off by default until the models have proper hand rigs)", false, |t: &mut Toggles| &mut t.viewmodel_arms).archived()
        .on_change(|t| (t.viewmodel_arms && !rogue_reborn::viewarms::Addon::present()).then(|| format!("viewmodel_arms: there is no {} folder, so the bare gun is drawn", rogue_reborn::viewarms::ADDON_DIR))));
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_arms_fov", "the field of view the pack's arms and gun are drawn in with viewmodel_arms, as fov is given", ARMS_FOV, (30.0, 130.0), false, |t: &mut Toggles| &mut t.viewmodel_arms_fov).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_yaw", "turns the gun in toward the middle from its place, in degrees", VIEWMODEL_OFFSET.yaw, (-45.0, 45.0), false, |t: &mut Toggles| &mut t.viewmodel_yaw).archived());
    #[cfg(feature = "viewmodel")]
    c.add_cvar(Cvar::float("viewmodel_pitch", "lifts the gun's barrel from its place, in degrees", VIEWMODEL_OFFSET.pitch, (-45.0, 45.0), false, |t: &mut Toggles| &mut t.viewmodel_pitch).archived());
    c.add_cvar(Cvar::float("aim_fov_scale", "how much of both fields of view is left when aiming (holding +walk)", 0.8, (0.25, 1.0), false, |t: &mut Toggles| &mut t.aim_fov_scale).archived());
    c.add_cvar(Cvar::float("aim_time", "seconds to bring the gun up to aim, and to lower it", 0.15, (0.0, 2.0), true, |t: &mut Toggles| &mut t.aim_time).archived());
    c.add_cvar(Cvar::float("aim_assist", "aim assist on a pad: 0 off, 1 low, 2 medium, 3 high; a shot near a terrorist goes to his chest", 2.0, (0.0, 3.0), false, |t: &mut Toggles| &mut t.aim_assist).archived());
    c.add_cvar(Cvar::float("hud_scale", "the HUD's size, 1 being the original's proportion at 640x480", 1.0, (0.25, 4.0), false, |t: &mut Toggles| &mut t.hud_scale).archived());
    c.add_cvar(Cvar::int("menu_scale", "how large the quick menu and the windows over a game are: 0 or original (one pixel a unit, small on a large display), 1 or large (as large as the main menu is drawn)", 0, |_| MENU_SCALE_NAMES.len(), |t: &mut Toggles| &mut t.menu_scale).choices(&MENU_SCALE_NAMES).archived());
    c.add_cvar(Cvar::int("hud_style", "which HUD is drawn: 0 or modern (corner panels, drawn at the screen's height), 1 or original (the original's text lines)", 0, |_| rogue_reborn::hud_modern::STYLE_NAMES.len(), |t: &mut Toggles| &mut t.hud_style).choices(&rogue_reborn::hud_modern::STYLE_NAMES).archived());
    c.add_cvar(Cvar::bool("hud_panels", "draw coloured team boxes behind the modern HUD's blocks (off: the bare text and pictures)", true, |t: &mut Toggles| &mut t.hud_panels).archived());
    c.add_cvar(Cvar::bool("hud_waypoints", "show the next point of your team's plan on the modern HUD: a dot on the point, an arrow at the screen's edge when it is out of view", true, |t: &mut Toggles| &mut t.hud_waypoints).archived());
    c.add_cvar(Cvar::bool("hud_waypoint_action", "say the point's action with its dot (WAIT ALPHA, BREACH; an addition: the stock game draws none)", true, |t: &mut Toggles| &mut t.hud_waypoint_action).archived());
    c.add_cvar(Cvar::bool("hud_context_icon", "show what the use key would do (open a door, climb a ladder, take a hostage along) in the bottom middle box of the modern HUD", true, |t: &mut Toggles| &mut t.hud_context_icon).archived());
    c.add_cvar(Cvar::int("hud_stance", "the stance the modern HUD's figure shows: 0 or auto (yours), stand, crouch, prone (the game has no prone yet: this is how its figure is looked at)", 0, |_| 4, |t: &mut Toggles| &mut t.hud_stance).choices(&["auto", "stand", "crouch", "prone"]));
    c.add_cvar(Cvar::bool("hud_dev", "show the frame rate, render time and level in the modern HUD, in a line at the top right (the original HUD always shows its own)", false, |t: &mut Toggles| &mut t.hud_dev).archived());
    c.add_cvar(Cvar::float("hud_max_aspect", "how wide the modern HUD's side blocks may spread, as width over height: 1.778 keeps them in a centred 16:9 area on an ultrawide window, 0 puts them at the window's real corners", rogue_reborn::hud_modern::DEFAULT_MAX_ASPECT, (0.0, 6.0), false, |t: &mut Toggles| &mut t.hud_max_aspect).archived());
    c.add_cvar(Cvar::bool("music", "play music: the sting of your operative going down (data/sound/music), the debrief's CD track, and with music_mission plus the CD tracks of the music folder", true, |t: &mut Toggles| &mut t.music).archived());
    c.add_cvar(Cvar::float("music_volume", "how loud the music is, 0 to 1, next to the master volume", 0.5, (0.0, 1.0), false, |t: &mut Toggles| &mut t.music_volume).archived());
    c.add_cvar(Cvar::int("music_mission", "what plays in a mission: 0 or par (the original: no soundtrack, a sting when your operative goes down), 1 or plus (the CD as well, one track after another)", 0, |_| rogue_reborn::music::MISSION_MUSIC_NAMES.len(), |t: &mut Toggles| &mut t.music_mission).choices(&rogue_reborn::music::MISSION_MUSIC_NAMES).archived());
    c.add_cvar(Cvar::bool("lean_move","walk while leaning, as newer tactical shooters let you (the original stands you still)", true, |t: &mut Toggles| &mut t.lean_move).archived());
    c.add_cvar(Cvar::bool("friendly_fire", "bullets and grenades hurt and kill your teammates, as in the original (off: they pass through)", true, |t: &mut Toggles| &mut t.friendly_fire).archived());
    c.add_cvar(Cvar::bool("team_room_entry", "after a flashbang, frag or breach order the team goes into the room, each operative to a sector of it, as the original's room clear does (an addition: the original's order ends with the bang and the team goes back to what it did before; on by default)", true, |t: &mut Toggles| &mut t.team_room_entry).archived());
    c.add_cvar(Cvar::bool("smoke_cloud", "a smoke grenade leaves a cloud about 6 m across for 30 s that terrorists and teammates cannot see through, and does no harm (an addition: the original has no cloud, and a smoke grenade goes off as a frag does; on by default)", true, |t: &mut Toggles| &mut t.smoke_cloud).archived());
    c.add_cvar(Cvar::bool("climb", "let the use key pull you up onto a ledge ahead when no door is in reach (the original has no climb)", true, |t: &mut Toggles| &mut t.climb).archived());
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
    pub zoom: bool,
    pub detonate: bool,
    pub lock_door: bool,
    // When the aim button (MOUSE2) went down: a short press is a tap of the zoom button
    pub zoom_down: Option<std::time::Instant>,
    pub culling: bool,
    // An order for the teammates, which the next frame gives
    pub squad: Option<rogue_reborn::sim::squad::Command>,
    // Where the view pointed (yaw and pitch) when the button of the order's gesture went down, and
    // which gesture it was; none for an order from a plain key
    pub squad_aim: Option<(f32, f32)>,
    pub squad_tap: Option<TapKind>,
    // Keys for the quick menu, down or up: Esc or the pad's Menu to open it, and every key while
    // it is open (the loop hands them to it)
    pub menu_keys: Vec<(rogue_reborn::binds::Input, bool)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rogue_reborn::binds::Input;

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
        assert!(!toggles.hud_dev);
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
        c.run(&mut toggles, "hud_max_aspect 0", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert!(toggles.hud_dev && toggles.hud_max_aspect == 0.0);
        // It can be bound to a key as a toggle
        c.run(&mut toggles, "toggle hud_dev", &mut out);
        assert!(!toggles.hud_dev, "{out:?}");
        c.run(&mut toggles, "hud_dev 1", &mut out);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(other.hud_dev && other.hud_max_aspect == 0.0, "read back: {text}");
    }

    #[test]
    fn the_music_is_on_at_half_volume_to_begin_with_and_both_settings_are_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(toggles.music);
        assert_eq!(toggles.music_volume, 0.5);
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
        c.run(&mut toggles, "music_mission plus", &mut out);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(rogue_reborn::music::MissionMusic::from_index(toggles.music_mission), rogue_reborn::music::MissionMusic::Plus);
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert_eq!(other.music_mission, 1, "read back: {text}");
        c.run(&mut toggles, "music_mission par", &mut out);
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
    fn the_climb_is_on_to_begin_with_and_the_setting_is_saved() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut c = console(&mut toggles);
        let id = c.cvars().find("climb").expect("a climb setting");
        assert!(c.cvars().get(id).archived);
        assert!(toggles.climb);
        let mut out = Vec::new();
        c.run(&mut toggles, "climb 0", &mut out);
        assert!(out.is_empty() && !toggles.climb, "{out:?}");
        let text = c.config(&mut toggles);
        let mut other = Toggles::new(&Args::default(), 0);
        let mut d = console(&mut other);
        d.load(&mut other, &text, "config.cfg", &mut out);
        assert!(out.is_empty() && !other.climb, "{out:?}");
    }

    #[test]
    #[cfg(feature = "viewmodel")]
    fn aiming_narrows_both_views_and_brings_the_gun_to_the_middle_only_with_ads() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        let args = Args::default();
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
}
