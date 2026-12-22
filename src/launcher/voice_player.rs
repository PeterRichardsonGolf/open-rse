//! The BRIEFING tab's advisor voice: what plays when, apart from the sound device. A brief picked stops the voice and
//! plays the brief's own when it has one (even the brief already shown); X stops it, or plays it again when stopped;
//! leaving the page stops it; a voice that ends is let go. Its volume is rr's MASTER SOUND times its SHELL SOUND, read
//! again at each start.

use std::path::Path;

/// Where a voice is played: the sound device, or a test's stand-in
pub trait Sink {
    /// Starts the file at `volume` (0..1); false when it could not (no device, a file that does not decode)
    fn play(&mut self, path: &Path, volume: f32) -> bool;
    fn stop(&mut self);
    /// Whether what was started is still sounding
    fn busy(&self) -> bool;
    /// Whether there is a device to play on (one not tried yet counts)
    fn device(&self) -> bool;
}

impl Sink for Box<dyn Sink> {
    fn play(&mut self, path: &Path, volume: f32) -> bool {
        (**self).play(path, volume)
    }

    fn stop(&mut self) {
        (**self).stop()
    }

    fn busy(&self) -> bool {
        (**self).busy()
    }

    fn device(&self) -> bool {
        (**self).device()
    }
}

/// The voice of the page
pub struct Player<S: Sink> {
    pub sink: S,
    /// The volume a start plays at, asked at each start
    level: Box<dyn Fn() -> f32>,
    playing: bool,
}

impl<S: Sink> Player<S> {
    pub fn new(sink: S, level: Box<dyn Fn() -> f32>) -> Player<S> {
        Player { sink, level, playing: false }
    }

    /// A brief picked: the voice stops, then the brief's `audio` plays when it has one
    pub fn select(&mut self, audio: Option<&Path>) {
        self.stop_now();
        let volume = (self.level)();
        // At no volume (MASTER or SHELL SOUND off or at 0) nothing starts
        if let Some(a) = audio.filter(|_| volume > 0.0) {
            self.playing = self.sink.play(a, volume);
        }
    }

    /// X: the voice stops when it plays, else `audio` plays again
    pub fn toggle(&mut self, audio: Option<&Path>) {
        if self.playing() {
            self.stop_now();
        } else if audio.is_some() {
            self.select(audio);
        }
    }

    /// The page left: the voice stops
    pub fn leave(&mut self) {
        if self.playing {
            self.stop_now();
        }
    }

    /// Each frame: a voice that has ended is let go
    pub fn poll(&mut self) {
        if self.playing && !self.sink.busy() {
            self.stop_now();
        }
    }

    /// Whether the page offers the voice: a device, and a volume above nothing
    pub fn available(&self) -> bool {
        self.sink.device() && (self.level)() > 0.0
    }

    pub fn playing(&self) -> bool {
        self.playing && self.sink.busy()
    }

    fn stop_now(&mut self) {
        self.sink.stop();
        self.playing = false;
    }
}

impl Default for Player<Box<dyn Sink>> {
    /// No device, silent: the launcher gives the page its own
    fn default() -> Self {
        Player::new(Box::new(RodioSink::without_device()), Box::new(|| 0.0))
    }
}

/// The sound device, opened at the first start (one that cannot open plays nothing, and is not tried again)
#[derive(Default)]
pub struct RodioSink {
    device: Option<rodio::MixerDeviceSink>,
    player: Option<rodio::Player>,
    /// The last try to open the device failed (tried again at the next start); a sink that never opens one
    failed: bool,
    never: bool,
}

impl RodioSink {
    /// A sink that never opens a device
    pub fn without_device() -> RodioSink {
        RodioSink { never: true, ..RodioSink::default() }
    }
}

impl Sink for RodioSink {
    fn play(&mut self, path: &Path, volume: f32) -> bool {
        self.stop();
        if self.never {
            return false;
        }
        if self.device.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut d) => {
                    d.log_on_drop(false);
                    self.device = Some(d);
                    self.failed = false;
                }
                Err(e) => {
                    if !self.failed {
                        eprintln!("rrlaunch: no voice: {e}");
                    }
                    self.failed = true;
                    return false;
                }
            }
        }
        let Some(device) = self.device.as_ref() else { return false };
        let Ok(file) = std::fs::File::open(path) else { return false };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let Ok(decoded) = rodio::Decoder::builder().with_data(file).with_byte_len(len).build() else { return false };
        let player = rodio::Player::connect_new(device.mixer());
        player.set_volume(volume);
        player.append(decoded);
        self.player = Some(player);
        true
    }

    fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
    }

    fn busy(&self) -> bool {
        self.player.as_ref().is_some_and(|p| !p.empty())
    }

    fn device(&self) -> bool {
        !self.never && !self.failed
    }
}

/// rr's MASTER SOUND times its SHELL SOUND (each 0 when off), as rr's settings file `saved` reads them; a setting not
/// in the file is its default
pub fn volume(saved: impl Fn(&str) -> Option<String>) -> f32 {
    let on = |k: &str| saved(k).is_none_or(|v| !matches!(v.trim(), "0" | "false" | "off"));
    let level = |k: &str| saved(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
    let part = |switch: &str, slider: &str| if on(switch) { level(slider) } else { 0.0 };
    part("master_sound", "master_sound_volume") * part("shell_sound", "shell_sound_volume")
}

/// The page's voice on the sound device, at the volume rr's settings file `config` gives (read at each start)
pub fn for_launcher(config: Result<std::path::PathBuf, String>) -> Player<Box<dyn Sink>> {
    #[cfg(test)]
    let sink: Box<dyn Sink> = Box::new(RodioSink::without_device());
    #[cfg(not(test))]
    let sink: Box<dyn Sink> = Box::new(RodioSink::default());
    Player::new(sink, Box::new(move || volume(|k| crate::config::saved_value(&config, k))))
}

/// A stand-in device for tests (this module's and the page's)
#[cfg(test)]
pub mod fake {
    use super::Sink;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    /// What a stand-in device was asked: each start (file, volume) and how many stops; whether it opens and whether
    /// what it plays still sounds
    #[derive(Default)]
    pub struct Log {
        pub plays: Vec<(PathBuf, f32)>,
        pub stops: usize,
        pub sounding: bool,
        pub no_device: bool,
    }

    pub struct Fake(pub Rc<RefCell<Log>>);

    impl Sink for Fake {
        fn play(&mut self, path: &Path, volume: f32) -> bool {
            let mut l = self.0.borrow_mut();
            if l.no_device {
                return false;
            }
            l.plays.push((path.to_path_buf(), volume));
            l.sounding = true;
            true
        }

        fn stop(&mut self) {
            let mut l = self.0.borrow_mut();
            l.stops += 1;
            l.sounding = false;
        }

        fn busy(&self) -> bool {
            self.0.borrow().sounding
        }

        fn device(&self) -> bool {
            !self.0.borrow().no_device
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Fake, Log};
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn player() -> (Player<Fake>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        (Player::new(Fake(log.clone()), Box::new(|| 1.0)), log)
    }

    #[test]
    fn selecting_the_same_brief_replays_its_voice() {
        let (mut p, log) = player();
        let a = Path::new("sound/english/na_cl01_0.wav");
        p.select(Some(a));
        p.select(Some(a));
        let l = log.borrow();
        assert_eq!(l.plays.len(), 2, "every selection starts it");
        assert!(l.stops >= 2, "each start comes after a stop");
        drop(l);
        assert!(p.playing());
    }

    #[test]
    fn x_stops_then_replays() {
        let (mut p, log) = player();
        let a = Path::new("a.wav");
        p.select(Some(a));
        p.toggle(Some(a));
        assert!(!p.playing(), "X stops it");
        assert_eq!(log.borrow().plays.len(), 1);
        p.toggle(Some(a));
        assert!(p.playing(), "X again plays it");
        assert_eq!(log.borrow().plays.len(), 2);
        // X with no voice to play does nothing
        let (mut q, log) = player();
        q.toggle(None);
        assert!(!q.playing());
        assert!(log.borrow().plays.is_empty());
    }

    #[test]
    fn leaving_the_page_stops_the_voice() {
        let (mut p, log) = player();
        p.select(Some(Path::new("a.wav")));
        p.leave();
        assert!(!p.playing());
        assert!(!log.borrow().sounding, "the device was told to stop");
        // A voice that ends is let go, and says so
        p.select(Some(Path::new("a.wav")));
        log.borrow_mut().sounding = false;
        p.poll();
        assert!(!p.playing(), "ended");
    }

    #[test]
    fn a_brief_without_audio_stops_the_old_voice_and_plays_nothing() {
        let (mut p, log) = player();
        p.select(Some(Path::new("a.wav")));
        p.select(None);
        assert!(!p.playing());
        assert!(!log.borrow().sounding);
        assert_eq!(log.borrow().plays.len(), 1);
    }

    #[test]
    fn no_audio_device_is_not_an_error() {
        let (mut p, log) = player();
        log.borrow_mut().no_device = true;
        p.select(Some(Path::new("a.wav")));
        assert!(!p.playing(), "nothing plays, and nothing fails");
        p.toggle(Some(Path::new("a.wav")));
        p.leave();
        assert!(!p.playing());
        // The device itself: one that cannot open plays nothing
        let mut none = RodioSink::without_device();
        assert!(!none.play(Path::new("missing.wav"), 1.0));
        assert!(!none.busy());
        none.stop();
    }

    #[test]
    fn the_voice_plays_at_master_times_shell_volume() {
        let saved = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        assert_eq!(volume(saved(&[("master_sound_volume", "0.5"), ("shell_sound_volume", "0.4")])), 0.2);
        assert_eq!(volume(saved(&[])), 1.0, "defaults: both on and whole");
        assert_eq!(volume(saved(&[("master_sound", "0"), ("shell_sound_volume", "0.4")])), 0.0, "MASTER SOUND off");
        assert_eq!(volume(saved(&[("shell_sound", "0")])), 0.0, "SHELL SOUND off");
        assert_eq!(volume(saved(&[("master_sound_volume", "7")])), 1.0, "kept in 0..1");
        // Read again at each start
        let log = Rc::new(RefCell::new(Log::default()));
        let level = Rc::new(RefCell::new(0.25f32));
        let l2 = level.clone();
        let mut p = Player::new(Fake(log.clone()), Box::new(move || *l2.borrow()));
        p.select(Some(Path::new("a.wav")));
        *level.borrow_mut() = 0.5;
        p.select(Some(Path::new("a.wav")));
        let vols: Vec<f32> = log.borrow().plays.iter().map(|(_, v)| *v).collect();
        assert_eq!(vols, [0.25, 0.5]);
    }

    #[test]
    fn a_sink_with_no_device_says_so_and_the_voice_is_not_offered() {
        let (mut p, log) = player();
        assert!(p.available(), "a device: the voice is offered");
        log.borrow_mut().no_device = true;
        p.select(Some(Path::new("a.wav")));
        assert!(!p.available(), "no device: no voice to offer");
        assert!(!RodioSink::without_device().device());
        assert!(RodioSink::default().device(), "not tried yet: offered until a start fails");
    }

    #[test]
    fn at_no_volume_nothing_plays_and_the_voice_is_not_offered() {
        let log = Rc::new(RefCell::new(Log::default()));
        let mut p = Player::new(Fake(log.clone()), Box::new(|| 0.0));
        assert!(!p.available(), "MASTER or SHELL SOUND off");
        p.select(Some(Path::new("a.wav")));
        p.toggle(Some(Path::new("a.wav")));
        assert!(log.borrow().plays.is_empty(), "nothing starts");
        assert!(!p.playing());
    }
}
