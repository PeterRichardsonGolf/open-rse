use std::collections::HashMap;
use std::path::Path;
use rogue_reborn::{ambience, eax, foley, footsteps, music, sound, soundway, stp, voice};
use rogue_reborn::{map, sim};
use crate::args::Args;
use crate::camera::listener_of;
use crate::view::PlayerView;

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

// Everything the game plays: the sound device, and what the frames remember to play next. The
// fields drop in this order, which is the order the loose locals dropped in.
pub struct Audio {
    // Full auto: the player's own sustained firing sound, which runs while the trigger is held
    // (everyone else's is a held 3D loop of the sound device's), with the slot it is for
    firing_sound: Option<(usize, rodio::Player)>,
    // What every man's gun loops, reloads and night-vision clicks have done, frame to frame
    foley: foley::Foley,
    // The level's ambient loops and spot sounds, which follow the rooms the player is in
    pub ambience: Option<ambience::Ambience>,
    // Footsteps of everyone but the player, by the floors of the map's `.stp`
    pub footsteps: footsteps::Footsteps,
    // The CD track playing (the plus soundtrack, or the debrief's), and the sting of the player going down
    music: Option<(rodio::Player, music::Track)>,
    action_music: Option<rodio::Player>,
    music_tracks: Vec<music::Track>,
    action_tracks: Vec<music::Track>,
    music_overrides: HashMap<String, u32>,
    action: music::Action,
    // The music files started since they were last asked for (see `take_music_started`)
    music_started: Vec<String>,
    // The end the debrief's music has been played for
    end_played: Option<music::End>,
    // The volume the music was last set to, to say when it changes, and the mission music it
    // was last said to be
    music_level: f32,
    music_said: Option<music::MissionMusic>,
    map_name: String,
    // The team's radio: what is waiting and playing, and the files it has started since they
    // were last asked for (see `take_voiced`)
    radio: voice::Radio,
    voiced: Vec<String>,
    // The bullet-hit sounds asked for since they were last asked for (see `take_hit_sounds`)
    hit_sounds: Vec<String>,
    pub step_phase: i32,
    pub shell_sound_at: HashMap<usize, f32>,
    pub master_volume: f32,
    // The reverb environment of each room the mission names, by room number (its `EAXRooms`)
    eax_rooms: HashMap<u32, usize>,
    // The mission's `RoomFlags`, and the level's portals as sound sees them (made with the first frame)
    room_flags: HashMap<u32, u32>,
    way_level: Option<soundway::Level>,
    // Whether the rooms' reverb is on (the `room_reverb` setting)
    pub room_reverb: bool,
    // Whether the animated objects' loops were made ready (`Sound::prepare`)
    door_loops_ready: bool,
    // Sound is optional: no output device just means silence
    pub sound: Option<sound::Sound>,
}

impl Audio {
    pub fn new(args: &Args, map_path: &Path, maximal: bool, weather_loops: Vec<ambience::Loop>) -> Audio {
        let mut sound = if args.no_sound { None } else { sound::Sound::open("data/sound") };
        if let Some(snd) = sound.as_mut() {
            snd.master = args.volume.unwrap_or(1.0).clamp(0.0, 1.0);
            // USE MAXIMAL SOUNDS is read when the mission starts, which is now
            snd.set_maximal(maximal);
        }
        // The level's own loops, and the rain rooms' (a level with only rain has no .ass file to list them in)
        let ambience = ambience::read(&map_path.with_extension("ass"))
            .or_else(|| (!weather_loops.is_empty()).then(ambience::Definition::default))
            .map(|mut def| {
                def.loops.extend(weather_loops);
                ambience::Ambience::new(def)
            })
            .filter(|_| sound.is_some());
        // The level's loops and spot sounds are brought to the output's rate now, while it loads,
        // so moving into their rooms never converts a long loop during play
        if let (Some(snd), Some(amb)) = (sound.as_mut(), ambience.as_ref()) {
            snd.prepare(&amb.sounds());
        }
        let action_tracks = music::find_action(Path::new("."));
        let (music_tracks, music_overrides) = match music::find_cd(Path::new(".")) {
            Some((dir, tracks)) => {
                let overrides = std::fs::read_to_string(dir.join("music.txt")).map(|t| music::parse_overrides(&t)).unwrap_or_default();
                (tracks, overrides)
            }
            None => (Vec::new(), HashMap::new()),
        };
        // The mission's own rooms, so a retail disc's or a mod's mission has its own reverb
        let mission_file = match &args.mission {
            Some(name) => rogue_reborn::mission::named(name, args.difficulty),
            None => rogue_reborn::mission::find(map_path, args.difficulty),
        };
        let mission_text = mission_file
            .and_then(|f| rogue_reborn::mission::definition(&f))
            .and_then(|p| rogue_reborn::gamedata::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let eax_rooms = eax::rooms_in(&mission_text);
        let room_flags = rogue_reborn::mission::room_flags_in(&mission_text);
        let stp_path = map_path.with_extension("stp");
        let surfaces = stp::Surfaces::read(&stp_path).unwrap_or_default();
        if surfaces.is_empty() {
            // Without one no texture has a material: the original plays no bullet-hit sound then
            println!("no surface table ({}) for this map: bullet hits on it are silent, as in the original, and steps sound as on concrete", stp_path.display());
        }
        Audio {
            firing_sound: None,
            foley: foley::Foley::default(),
            footsteps: footsteps::Footsteps::new(surfaces),
            music: None,
            action_music: None,
            music_tracks,
            action_tracks,
            music_overrides,
            action: music::Action::default(),
            music_started: Vec::new(),
            end_played: None,
            music_level: -1.0,
            music_said: None,
            map_name: music::map_name(map_path),
            radio: voice::Radio::default(),
            voiced: Vec::new(),
            hit_sounds: Vec::new(),
            ambience,
            door_loops_ready: false,
            step_phase: 0,
            shell_sound_at: HashMap::new(),
            master_volume: args.volume.unwrap_or(1.0).clamp(0.0, 1.0),
            eax_rooms,
            room_flags,
            way_level: None,
            room_reverb: true,
            sound,
        }
    }

    /// The music follows the settings: `on` (`music`, ACTION MUSIC's box, which gates all of it),
    /// `volume` (`music_volume`, its slider, which is the volume of the action music only),
    /// `menu` (`menu_music`, MENU MUSIC's box, which gates the CD tracks) and `mode`
    /// (`music_mission`), and the mission: `down` says the player's operative is down
    /// (incapacitated or dead) now, at `now` seconds, and `end` how the mission ended, once it
    /// has. As the original: no CD track in a mission (`par`; `plus` plays the disc through), a
    /// sting once when the player goes down, and the debrief's track once when the mission ends.
    /// The files started are in `take_music_started`, as the radio's are in `take_voiced`.
    pub fn update_music(&mut self, on: bool, volume: f32, menu: bool, menu_volume: f32, mode: music::MissionMusic, down: bool, end: Option<music::End>, now: f32) {
        let Some(snd) = self.sound.as_mut() else { return };
        // The action music (WAV): MASTER's value times its slider, through the volume curve. The CD
        // tracks have no volume of the original's and MASTER does not scale them: they are on or off,
        // at our menu music volume (full by default, as the original plays them).
        let master = snd.levels.master.level();
        let action = sound::volume_gain(master * volume.clamp(0.0, 1.0) * 100.0) * snd.master;
        let cd = snd.master.clamp(0.0, 1.0) * menu_volume.clamp(0.0, 1.0);
        if !on || !menu {
            let stopped = self.music.take().is_some() | (!on && self.action_music.take().is_some());
            if stopped && snd.log {
                println!("music: stopped");
            }
            if !on {
                self.music_level = -1.0;
                self.music_said = None;
                return;
            }
        }
        if (action - self.music_level).abs() > 1e-4 {
            if self.music_level >= 0.0 && snd.log {
                println!("music: volume {action:.3}");
            }
            self.music_level = action;
        }
        if let Some(p) = self.action_music.as_ref() {
            p.set_volume(action);
        }
        if let Some((p, _)) = self.music.as_ref() {
            p.set_volume(cd);
        }
        // A restart: the debrief's music stops, and the mission's starts again
        if end.is_none() && self.end_played.take().is_some() {
            self.music = None;
            self.action.restart();
        }
        // The sting of the player going down, which the debrief does not cut short
        if self.action_music.as_ref().is_some_and(|p| p.empty()) {
            self.action_music = None;
        }
        if let Some(track) = self.action.update(down, now, &self.action_tracks).cloned() {
            if snd.log {
                println!("music: the player is down, sting {} once", track.number);
            }
            if action > 0.0 {
                if let Some(p) = snd.play_music(&track.path, action, false) {
                    self.action_music = Some(p);
                }
            }
            self.music_started.push(file_name(&track.path));
        }
        if let Some(end) = end {
            if self.end_played != Some(end) {
                self.end_played = Some(end);
                self.music = None;
                let number = music::end_track(end);
                match self.music_tracks.iter().find(|t| t.number == number).cloned().filter(|_| menu) {
                    Some(track) => {
                        if snd.log {
                            println!("music: the mission is {}, the debrief's track {number} once", if end == music::End::Lost { "lost" } else { "won" });
                        }
                        self.music_started.push(file_name(&track.path));
                        self.music = snd.play_music(&track.path, cd, false).map(|p| (p, track));
                    }
                    None if snd.log => println!("music: no track {number} for the debrief"),
                    None => {}
                }
            }
            return;
        }
        if self.music_said != Some(mode) {
            self.music_said = Some(mode);
            if snd.log {
                println!("music: {}", match mode {
                    music::MissionMusic::Par => "par, no soundtrack in the mission, a sting when the player goes down",
                    music::MissionMusic::Plus => "plus, the soundtrack through the mission, a sting when the player goes down",
                });
            }
        }
        match mode {
            music::MissionMusic::Par => {
                if self.music.take().is_some() && snd.log {
                    println!("music: soundtrack stopped (par)");
                }
            }
            music::MissionMusic::Plus => {
                let next = match &self.music {
                    None => music::plus_first(&self.map_name, &self.music_tracks, &self.music_overrides),
                    Some((player, track)) if player.empty() => music::plus_next(track.number, &self.music_tracks),
                    Some(_) => None,
                };
                if let Some(track) = next.cloned().filter(|_| menu) {
                    self.music_started.push(file_name(&track.path));
                    self.music = snd.play_music(&track.path, cd, false).map(|p| (p, track));
                }
            }
        }
    }

    /// The music files started since the last call, by file name (`track31.wav`), in order
    pub fn take_music_started(&mut self) -> Vec<String> {
        std::mem::take(&mut self.music_started)
    }

    /// A teammate speaks: `line` in the voice of `sex` at his radio voice `pitch` (see
    /// `voice::radio_rate`), in the first language folder that has it (`english`)
    pub fn say(&mut self, line: voice::Line, sex: rogue_reborn::actor::Sex, pitch: Option<f32>, roll: u32) {
        self.say_then(line, None, sex, pitch, roll);
    }

    /// A teammate speaks `line`, and when it is done `then`, through the radio: it plays at once,
    /// beside any other line, unless a line of its kind is being said. The radio is moved on by
    /// `radio_tick`.
    pub fn say_then(&mut self, line: voice::Line, then: Option<voice::Line>, sex: rogue_reborn::actor::Sex, pitch: Option<f32>, roll: u32) {
        if let Some(message) = self.radio_message(line, then, sex, pitch, roll) {
            self.radio.say(message);
        }
    }

    /// As `say_then`, for a line that waits until nothing is on the radio (a status answer)
    pub fn say_when_idle(&mut self, line: voice::Line, then: Option<voice::Line>, sex: rogue_reborn::actor::Sex, pitch: Option<f32>, roll: u32) {
        if let Some(message) = self.radio_message(line, then, sex, pitch, roll) {
            self.radio.say_when_idle(message);
        }
    }

    // The radio message for `line` and `then` in the speaker's voice, none without sound or a file
    fn radio_message(&self, line: voice::Line, then: Option<voice::Line>, sex: rogue_reborn::actor::Sex, pitch: Option<f32>, roll: u32) -> Option<voice::Message> {
        self.sound.as_ref()?;
        let mut have = voice::files_in(&Path::new("data/sound").join(rogue_reborn::langpath::BASE));
        if rogue_reborn::gamedata::language() > 0 {
            have.extend(voice::files_in(&Path::new("data/sound").join(rogue_reborn::langpath::folder())));
        }
        let rate = voice::radio_rate(pitch);
        let message = |line: voice::Line| {
            let file = voice::team_line(line, sex, roll, &|n| have.contains(n))?;
            let kind = match line {
                voice::Line::Kind(k) => k,
                _ => voice::kind_of(file.trim_start_matches("tm_").trim_start_matches("tf_").trim_end_matches(".wav")).unwrap_or(voice::NO_KIND),
            };
            Some(voice::Message { kind, file: voice::team_path("english", &file), then: None, rate })
        };
        let mut first = message(line)?;
        first.then = then.and_then(message).map(Box::new);
        Some(first)
    }

    pub fn radio_idle(&self) -> bool {
        !self.radio.busy()
    }

    /// Move the team's radio on to game time `now`: it starts the lines whose time has come, each
    /// at its speaker's rate
    pub fn radio_tick(&mut self, now: f32) {
        let Some(snd) = self.sound.as_mut() else { return };
        let started = self.radio.update(now, &mut |f| snd.duration(f));
        for (file, rate) in started {
            snd.play_as_at_rate(sound::Class::Radio, &file, 1.0, rate);
            self.voiced.push(file);
        }
    }

    /// The voice files the radio has started since the last call, as `tm_stat.wav` without the folder
    pub fn take_voiced(&mut self) -> Vec<String> {
        std::mem::take(&mut self.voiced).into_iter().map(|f| f.rsplit('/').next().unwrap_or(&f).to_string()).collect()
    }

    /// A bullet hit asked for the sound file `name` (whether or not it is in earshot)
    pub fn note_hit_sound(&mut self, name: &str) {
        self.hit_sounds.push(name.to_string());
    }

    /// The bullet-hit sound files asked for since the last call (`C_BLMUD.WAV`)
    pub fn take_hit_sounds(&mut self) -> Vec<String> {
        std::mem::take(&mut self.hit_sounds)
    }

    // The sound the frame makes besides the events': reloads, full auto, night vision and the ambience
    #[allow(clippy::too_many_arguments)]
    pub fn play_frame(&mut self, sim: &sim::Sim, me: usize, level: &map::Map, pview: &PlayerView, showing: bool, alone: bool, game_time: f32, step_dt: f32) {
        // Every man's foley: the player's own unplaced, everyone else's where he is (online only
        // the player's own: the snapshot carries no other player's gun)
        let cues = self.foley.frame(sim, me, game_time, showing, alone);
        if let Some(snd) = self.sound.as_mut() {
            let listener = listener_of(&pview.camera);
            let at = |slot: usize| sim.players.get(slot).map_or([0.0; 3], |p| p.player.pos);
            let own = |slot: usize| foley::is_own(sim, me, slot);
            for cue in cues {
                match cue {
                    foley::Cue::Play { slot, name, .. } if own(slot) => snd.play(&name, 1.0),
                    foley::Cue::Play { slot, name, priority } => snd.play_at_priority(&name, at(slot), listener, 1.0, priority),
                    foley::Cue::LoopStart { slot, name } if own(slot) => {
                        if let Some((_, old)) = self.firing_sound.take() {
                            old.stop();
                        }
                        self.firing_sound = snd.play_loop_as(sound::Class::Gunshot, &name, 1.0).map(|p| (slot, p));
                    }
                    foley::Cue::LoopStart { slot, name } => snd.hold_gun_loop(slot, &name, at(slot), true, listener),
                    foley::Cue::LoopStop { slot, end } => {
                        // The loop stops wherever it plays: the man may have been taken over or let go since it started
                        if self.firing_sound.as_ref().is_some_and(|(s, _)| *s == slot) {
                            if let Some((_, old)) = self.firing_sound.take() {
                                old.stop();
                            }
                        }
                        snd.hold_gun_loop(slot, "", at(slot), false, listener);
                        match end {
                            Some(name) if own(slot) => snd.play_as(sound::Class::Gunshot, &name, 1.0),
                            Some(name) => snd.play_3d(sound::Class::Gunshot, &name, at(slot), Some(sound::Follow::Player(slot)), listener, 1.0),
                            None => {}
                        }
                    }
                }
            }
            // The SOUND page's switches and sliders are heard as they are moved
            if let Some((player, name)) = self.firing_sound.as_ref().and_then(|(slot, p)| Some((p, self.foley.loop_of(*slot)?))) {
                player.set_volume(snd.output_volume_as(sound::Class::Gunshot, name, 1.0));
            }
        }

        // The steps of the others, on the floors they walk on
        if !showing {
            let steps = self.footsteps.update(sim, level, me);
            if let Some(snd) = self.sound.as_mut() {
                let listener = listener_of(&pview.camera);
                for step in steps {
                    snd.play_3d(sound::Class::Footstep, &step.name, step.at, None, listener, step.gain);
                }
            }
        }

        // Ambient sound for the rooms around the player's feet
        if let (Some(snd), Some(amb)) = (self.sound.as_mut(), self.ambience.as_mut()) {
            let listener = listener_of(&pview.camera);
            let feet = [listener.pos[0], listener.pos[1] - pview.eye_now, listener.pos[2]];
            let around: Vec<&str> = level.rooms.rooms.iter()
                .filter(|r| r.contains(feet, 50.0))
                .map(|r| r.section_name.as_str())
                .collect();
            let current = sim.players[me].current_room.map(|i| level.rooms.rooms[i].section_name.as_str());
            // The rooms whose floor is under the feet, where drawing starts
            let drawn = &sim.players[me].render_rooms;
            let floor: Vec<&str> = level.rooms.rooms.iter().enumerate()
                .filter(|(i, _)| sim.visibility.number_of(*i).is_some_and(|n| drawn.contains(&n)))
                .map(|(_, r)| r.section_name.as_str())
                .collect();
            let rooms = ambience::listener_rooms(floor, current, around);
            if showing {
                amb.silence();
            } else {
                amb.update(snd, &rooms, listener, game_time, step_dt);
            }
        }

        // The room the listener is in sets the reverb, and the 3D sounds playing move with their
        // emitters and are heard from where the listener is now
        if let Some(snd) = self.sound.as_mut() {
            let room = sim.players[me].current_room.and_then(|i| sim.visibility.number_of(i)).and_then(|n| self.eax_rooms.get(&n).copied());
            snd.set_room(room, self.room_reverb);
            let listener = listener_of(&pview.camera);
            let surfaces = self.footsteps.surfaces();
            let listener_room = sim.players[me].current_room;
            // The loops animated objects play from the start of the mission, each where its object
            // is; made ready together the first time, before any starts
            if !self.door_loops_ready {
                self.door_loops_ready = true;
                let names: Vec<(String, bool)> = sim.door_loops().into_iter().map(|(_, name, _, _)| (name.to_string(), true)).collect();
                snd.prepare(&names);
            }
            for (key, name, at, on) in sim.door_loops() {
                snd.hold_loop(key, name, at, on, listener);
            }
            let way_level = self.way_level.get_or_insert_with(|| soundway::Level::new(level, std::mem::take(&mut self.room_flags)));
            snd.update_voices(listener, &|f| match f {
                sound::Follow::Npc(i) => sim.npcs.get(i).map(|n| n.pos),
                sound::Follow::Player(i) => sim.players.get(i).map(|p| p.player.pos),
            }, &|at, near, far, own| soundway::way(sim, way_level, surfaces, listener.pos, listener_room, at, near, far, own));
        }
    }

    /// The SOUND page's switches and sliders, our extras, the reverb settings (on or off, and
    /// the gain on the echo) and 3D headphone sound (for the 3D sounds that start from now on)
    /// with the lowest angle it takes a sound from, as the settings have them
    pub fn apply_settings(&mut self, levels: sound::Levels, extras: sound::Extras, room_reverb: bool, echo_level: f32, hrtf: bool, hrtf_low_angle: f32) {
        self.room_reverb = room_reverb;
        if let Some(snd) = self.sound.as_mut() {
            snd.levels = levels;
            snd.extras = extras;
            snd.set_echo_level(echo_level);
            snd.hrtf_on = hrtf;
            snd.hrtf_low_angle = hrtf_low_angle;
        }
    }
}
