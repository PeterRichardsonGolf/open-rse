use std::collections::HashMap;
use std::path::Path;
use rogue_reborn::{ambience, footsteps, music, sound, stp, voice};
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
    // Full auto: a sustained firing sound that runs while the trigger is held
    pub firing_sound: Option<rodio::Player>,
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
    // When each terrorist last barked, by number
    barked_at: HashMap<usize, f32>,
    // The team's radio: what is waiting and playing, and the files it has started since they
    // were last asked for (see `take_voiced`)
    radio: voice::Radio,
    voiced: Vec<String>,
    pub was_reloading: bool,
    pub step_phase: i32,
    pub shell_sound_at: HashMap<usize, f32>,
    pub master_volume: f32,
    // Sound is optional: no output device just means silence
    pub sound: Option<sound::Sound>,
}

impl Audio {
    pub fn new(args: &Args, map_path: &Path) -> Audio {
        let mut sound = if args.no_sound { None } else { sound::Sound::open("data/sound") };
        if let Some(snd) = sound.as_mut() {
            snd.master = args.volume.unwrap_or(1.0).clamp(0.0, 1.0);
        }
        let ambience = ambience::read(&map_path.with_extension("ass"))
            .map(ambience::Ambience::new)
            .filter(|_| sound.is_some());
        let action_tracks = music::find_action(Path::new("."));
        let (music_tracks, music_overrides) = match music::find_cd(Path::new(".")) {
            Some((dir, tracks)) => {
                let overrides = std::fs::read_to_string(dir.join("music.txt")).map(|t| music::parse_overrides(&t)).unwrap_or_default();
                (tracks, overrides)
            }
            None => (Vec::new(), HashMap::new()),
        };
        let surfaces = stp::Surfaces::read(&map_path.with_extension("stp")).unwrap_or_default();
        Audio {
            firing_sound: None,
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
            barked_at: HashMap::new(),
            radio: voice::Radio::default(),
            voiced: Vec::new(),
            ambience,
            was_reloading: false,
            step_phase: 0,
            shell_sound_at: HashMap::new(),
            master_volume: args.volume.unwrap_or(1.0).clamp(0.0, 1.0),
            sound,
        }
    }

    /// The music follows the settings, `on` and `volume` (`music` and `music_volume`), and
    /// `mode` (`music_mission`), and the mission: `down` says the player's operative is down
    /// (incapacitated or dead) now, at `now` seconds, and `end` how the mission ended, once it
    /// has. As the original: no CD track in a mission (`par`; `plus` plays the disc through), a
    /// sting once when the player goes down, and the debrief's track once when the mission ends.
    /// The files started are in `take_music_started`, as the radio's are in `take_voiced`.
    pub fn update_music(&mut self, on: bool, volume: f32, mode: music::MissionMusic, down: bool, end: Option<music::End>, now: f32) {
        let Some(snd) = self.sound.as_mut() else { return };
        let level = music::volume(volume, snd.master);
        if !on || level <= 0.0 {
            let stopped = self.music.take().is_some() | self.action_music.take().is_some();
            if stopped && snd.log {
                println!("music: stopped");
            }
            self.music_level = -1.0;
            self.music_said = None;
            return;
        }
        if (level - self.music_level).abs() > 1e-4 {
            if self.music_level >= 0.0 && snd.log {
                println!("music: volume {level:.3}");
            }
            for p in self.music.iter().map(|(p, _)| p).chain(self.action_music.iter()) {
                p.set_volume(level);
            }
            self.music_level = level;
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
            if let Some(p) = snd.play_music(&track.path, level, false) {
                self.action_music = Some(p);
            }
            self.music_started.push(file_name(&track.path));
        }
        if let Some(end) = end {
            if self.end_played != Some(end) {
                self.end_played = Some(end);
                self.music = None;
                let number = music::end_track(end);
                match self.music_tracks.iter().find(|t| t.number == number).cloned() {
                    Some(track) => {
                        if snd.log {
                            println!("music: the mission is {}, the debrief's track {number} once", if end == music::End::Won { "won" } else { "lost" });
                        }
                        self.music_started.push(file_name(&track.path));
                        self.music = snd.play_music(&track.path, level, false).map(|p| (p, track));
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
                if let Some(track) = next.cloned() {
                    self.music_started.push(file_name(&track.path));
                    self.music = snd.play_music(&track.path, level, false).map(|p| (p, track));
                }
            }
        }
    }

    /// The music files started since the last call, by file name (`track31.wav`), in order
    pub fn take_music_started(&mut self) -> Vec<String> {
        std::mem::take(&mut self.music_started)
    }

    /// A teammate speaks: `line` in the voice of `sex`, in the first language folder that has
    /// it (`english`)
    pub fn say(&mut self, line: voice::Line, sex: rogue_reborn::actor::Sex, roll: u32) {
        self.say_then(line, None, sex, roll);
    }

    /// A teammate speaks `line`, and when it is done `then`, through the radio: one voice at a
    /// time, in order, and a line of a kind already waiting or playing is not said again. The
    /// radio is moved on by `radio_tick`.
    pub fn say_then(&mut self, line: voice::Line, then: Option<voice::Line>, sex: rogue_reborn::actor::Sex, roll: u32) {
        if self.sound.is_none() {
            return;
        }
        let have = voice::files_in(Path::new("data/sound/english"));
        let message = |line: voice::Line| {
            let file = voice::team_line(line, sex, roll, &|n| have.contains(n))?;
            let kind = match line {
                voice::Line::Kind(k) => k,
                _ => voice::kind_of(file.trim_start_matches("tm_").trim_start_matches("tf_").trim_end_matches(".wav")).unwrap_or(voice::NO_KIND),
            };
            Some(voice::Message { kind, file: voice::team_path("english", &file), then: None })
        };
        let Some(mut first) = message(line) else { return };
        first.then = then.and_then(message).map(Box::new);
        self.radio.say(first);
    }

    /// Move the team's radio on to game time `now`: it starts the next voice when the last is done
    pub fn radio_tick(&mut self, now: f32) {
        let Some(snd) = self.sound.as_mut() else { return };
        let started = self.radio.update(now, &mut |f| snd.duration(f));
        for file in started {
            snd.play(&file, 1.0);
            self.voiced.push(file);
        }
    }

    /// The voice files the radio has started since the last call, as `tm_stat.wav` without the folder
    pub fn take_voiced(&mut self) -> Vec<String> {
        std::mem::take(&mut self.voiced).into_iter().map(|f| f.rsplit('/').next().unwrap_or(&f).to_string()).collect()
    }

    /// A terrorist shouts, at most once in a while, from where he stands
    pub fn bark(&mut self, npc: usize, bark: voice::Bark, at: [f32; 3], listener: sound::Listener, now: f32) {
        const QUIET_FOR: f32 = 6.0;
        if self.barked_at.get(&npc).is_some_and(|&t| now - t < QUIET_FOR) {
            return;
        }
        let Some(snd) = self.sound.as_mut() else { return };
        self.barked_at.insert(npc, now);
        snd.play_at(&voice::bark(bark, npc as u32 + now as u32), at, listener, 1.0);
    }

    // The sound the frame makes besides the events': reloads, full auto and the ambience
    pub fn play_frame(&mut self, sim: &sim::Sim, me: usize, level: &map::Map, pview: &PlayerView, showing: bool, game_time: f32, step_dt: f32) {
        // Reload sound when a reload starts (by key or running dry)
        let gun = sim.players[me].arms.weapon();
        if sim.players[me].reload_until.is_some() && !self.was_reloading {
            if let Some(snd) = self.sound.as_mut() {
                snd.play(gun.and_then(|w| w.mag_sound.as_deref()).unwrap_or("C_SBMAG1.WAV"), 1.0);
            }
        }
        self.was_reloading = sim.players[me].reload_until.is_some();

        // Full auto: the firing sound runs while the trigger is held with rounds to fire,
        // then stops with a closing crack
        // Only in full auto: single shots and bursts play with each shot (see `Sim::heard_shot`)
        let (auto_sound, end_sound) = match gun {
            Some(w) => (w.auto_sound.as_deref().filter(|_| sim.players[me].arms.mode() == Some(rogue_reborn::weapon::Mode::Auto)), w.end_sound.as_deref()),
            None => (Some("C_SB5KB.WAV"), Some("C_SB5KR.WAV")),
        };
        let firing = sim.firing(me) && auto_sound.is_some();
        if let Some(snd) = self.sound.as_mut() {
            if showing {
                self.firing_sound = None;
            } else if let (true, None, Some(name)) = (firing, &self.firing_sound, auto_sound) {
                self.firing_sound = snd.play_loop(name, 1.0);
            } else if !firing && self.firing_sound.take().is_some() {
                if let Some(name) = end_sound {
                    snd.play(name, 1.0);
                }
            }
        }

        // The steps of the others, on the floors they walk on
        if !showing {
            let steps = self.footsteps.update(sim, level, me);
            if let Some(snd) = self.sound.as_mut() {
                let listener = listener_of(&pview.camera);
                for step in steps {
                    snd.play_at(&step.name, step.at, listener, step.gain);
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
    }
}
