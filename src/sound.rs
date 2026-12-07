//! Sound playback for the game's WAV files in `data/sound`.
//!
//! Volumes and audible distances come from `soundvol.txt`, whose lines are
//! `NAME.WAV volume(0-100) min_distance max_distance` in map units: a sound is
//! at full volume inside the minimum distance and fades to silence at the maximum.

use rodio::buffer::SamplesBuffer;
use rodio::mixer::Mixer;
use rodio::source::Zero;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

// A blast that reaches the player is felt before it is heard: a low thump in the chest, and
// then the world goes dull, as it does with ringing ears.

/// Low-pass cutoff in hertz when hearing is fully stunned.
const STUNNED_CUTOFF: f32 = 250.0;
/// Cutoff in hertz for clear hearing. At or above this cutoff, the filter is bypassed.
const CLEAR_CUTOFF: f32 = 16000.0;

/// Seconds to hold the initial hearing-stun strength after a blast.
const STUN_HOLD: f32 = 4.0;
/// Seconds for hearing stun to fade after the hold period.
const STUN_ROLL_OFF: f32 = 4.0;

/// How stunned the ears are (0..1) `seconds` after a blast that stunned them `strength`: just
/// as much for a good while, then easing back to nothing
pub fn stunned_after(strength: f32, seconds: f32) -> f32 {
    let t = ((seconds - STUN_HOLD) / STUN_ROLL_OFF).clamp(0.0, 1.0);
    strength.clamp(0.0, 1.0) * (1.0 - t * t * (3.0 - 2.0 * t))
}

/// Where to cut off the high end when ears are `stunned` (0..1) of the way to deaf: all of it
/// at 0, falling steadily (by octaves, as the ear hears) to a dull rumble at 1
pub fn muffled_to(stunned: f32) -> f32 {
    CLEAR_CUTOFF * (STUNNED_CUTOFF / CLEAR_CUTOFF).powf(stunned.clamp(0.0, 1.0))
}

/// Everything that is heard, as the ears hear it: a source passed through a steep low-pass
/// (two one-pole filters in a row, 12 dB an octave) whose cutoff can be changed while it
/// plays, through `cutoff` (hertz, as `f32` bits). At or above `CLEAR_CUTOFF` it does nothing.
/// It is on the whole mix, so what was already playing is dulled as well as what comes next.
pub struct DullEars<S: Source> {
    inner: S,
    cutoff: Arc<AtomicU32>,
    rate: f32,
    channels: usize,
    channel: usize,
    state: Vec<[f32; 2]>,
    /// How far each filter moves toward its input each sample: 1 is not filtering at all
    reach: f32,
    until_check: u32,
}

impl<S: Source> DullEars<S> {
    pub fn new(inner: S, cutoff: Arc<AtomicU32>) -> DullEars<S> {
        let channels = inner.channels().get() as usize;
        DullEars { rate: inner.sample_rate().get() as f32, inner, cutoff, channels, channel: 0, state: vec![[0.0; 2]; channels], reach: 1.0, until_check: 0 }
    }
}

impl<S: Source> Iterator for DullEars<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let x = self.inner.next()?;
        let c = self.channel;
        self.channel = (c + 1) % self.channels;
        // The cutoff is read every so often, not every sample
        if c == 0 {
            if self.until_check == 0 {
                self.until_check = 64;
                let hz = f32::from_bits(self.cutoff.load(Ordering::Relaxed));
                self.reach = if hz >= CLEAR_CUTOFF { 1.0 } else { 1.0 - (-std::f32::consts::TAU * hz / self.rate).exp() };
            }
            self.until_check -= 1;
        }
        let s = &mut self.state[c];
        // Not filtering: keep the filters where the sound is, so that turning one on is no click
        if self.reach >= 1.0 {
            *s = [x, x];
            return Some(x);
        }
        s[0] += self.reach * (x - s[0]);
        s[1] += self.reach * (s[0] - s[1]);
        Some(s[1])
    }
}

impl<S: Source> Source for DullEars<S> {
    fn current_span_len(&self) -> Option<usize> { self.inner.current_span_len() }
    fn channels(&self) -> rodio::ChannelCount { self.inner.channels() }
    fn sample_rate(&self) -> rodio::SampleRate { self.inner.sample_rate() }
    fn total_duration(&self) -> Option<std::time::Duration> { self.inner.total_duration() }
}

/// A low thump that dies away over `seconds`: a tone dropping from about 80 Hz to 35 Hz, with
/// a harder click at the start and a harmonic so small speakers have something to play
pub fn thump_samples(rate: u32, seconds: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..(seconds * rate as f32) as usize).map(|i| {
        let t = i as f32 / rate as f32;
        let hz = 35.0 + 45.0 * (-t / 0.07).exp();
        phase += std::f32::consts::TAU * hz / rate as f32;
        let attack = 1.0 - (-t / 0.003).exp();
        let body = (-t / (seconds * 0.3)).exp();
        (phase.sin() + 0.45 * (phase * 2.0).sin()) * attack * body * 0.7
    }).collect()
}

#[derive(Clone, Copy)]
struct Volume {
    gain: f32,
    min: f32,
    max: f32,
}

/// Where the listener is, in map space
#[derive(Clone, Copy)]
pub struct Listener {
    pub pos: [f32; 3],
    /// Unit vector pointing to the listener's right
    pub right: [f32; 3],
}

pub struct Sound {
    // Keeps the output device open; none in a headless run (`RR_SOUND_NULL`), whose sounds are
    // loaded, mixed and logged all the same, and heard by no one
    device: Option<MixerDeviceSink>,
    // Where the sounds of the game go: it is mixed together and passed through `DullEars` on
    // its way to the device. The ringing and the thump go straight to the device.
    bus: Mixer,
    /// The cutoff of `DullEars`, in hertz as `f32` bits
    cutoff: Arc<AtomicU32>,
    dir: PathBuf,
    volumes: HashMap<String, Volume>,
    cache: HashMap<String, Option<SamplesBuffer>>,
    /// Scales everything, 0.0..=1.0
    pub master: f32,
    /// Say each sound as it starts (`RR_SOUND_LOG`, or `RR_SOUND_NULL`): its file, its volume
    /// and where it is, for whoever cannot listen
    pub log: bool,
    /// How many sounds have started
    pub started: u64,
}

/// How loud a sound is at `d` units, where `min` and `max` are its range in `soundvol.txt`:
/// full inside `min`, then falling as the inverse of the distance (6 dB for each doubling, as
/// the original's audio does) and eased to nothing over the last quarter of the way to `max`,
/// where it is not heard at all
pub fn falloff(d: f32, min: f32, max: f32) -> f32 {
    if d <= min {
        return 1.0;
    }
    if d >= max {
        return 0.0;
    }
    let near = min / d;
    let edge = max - 0.25 * (max - min);
    if d <= edge { near } else { near * (max - d) / (max - edge) }
}

/// The gains of the left and right channels for a sound whose direction from the listener is
/// the unit vector `dir`, the listener's right being `right`. A sound straight ahead or behind
/// is heard as it is in both; to one side, from that ear only (the power stays the same).
pub fn pan_gains(dir: [f32; 3], right: [f32; 3]) -> (f32, f32) {
    let p = (dir[0] * right[0] + dir[1] * right[1] + dir[2] * right[2]).clamp(-1.0, 1.0);
    let angle = (p + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos() * std::f32::consts::SQRT_2, angle.sin() * std::f32::consts::SQRT_2)
}

/// `buf` as two channels, each given its gain
fn panned(buf: SamplesBuffer, left: f32, right: f32) -> SamplesBuffer {
    let channels = buf.channels();
    let rate = buf.sample_rate();
    let src: Vec<f32> = buf.collect();
    let mut out = Vec::with_capacity(src.len() * 2 / channels.get() as usize + 2);
    match channels.get() {
        1 => src.iter().for_each(|&v| out.extend([v * left, v * right])),
        n => src.chunks(n as usize).for_each(|f| out.extend([f[0] * left, f[f.len() - 1] * right])),
    }
    SamplesBuffer::new(std::num::NonZero::new(2).unwrap(), rate, out)
}

impl Sound {
    /// Open the default output device; `None` (with a message) when there is none. With
    /// `RR_SOUND_NULL` set there is no device and every sound is only loaded and logged, which
    /// is how a run that cannot be listened to proves what it would play.
    pub fn open(dir: impl Into<PathBuf>) -> Option<Sound> {
        let dir = dir.into();
        let null = std::env::var_os("RR_SOUND_NULL").is_some();
        let log = null || std::env::var_os("RR_SOUND_LOG").is_some();
        let volumes = crate::gamedata::read_to_string(dir.join("soundvol.txt")).map(|t| parse_volumes(&t)).unwrap_or_default();
        let cutoff = Arc::new(AtomicU32::new(CLEAR_CUTOFF.to_bits()));
        if null {
            let two = std::num::NonZero::new(2u16).unwrap();
            let rate = std::num::NonZero::new(44100u32).unwrap();
            let (bus, mixed) = rodio::mixer::mixer(two, rate);
            // Nothing reads it, and nothing may end it
            std::mem::forget(mixed);
            return Some(Sound { device: None, bus, cutoff, dir, volumes, cache: HashMap::new(), master: 1.0, log, started: 0 });
        }
        let device = match DeviceSinkBuilder::open_default_sink() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("sound disabled: {e}");
                return None;
            }
        };
        // The bus takes the device's own format, so nothing is converted twice
        let (bus, mixed) = rodio::mixer::mixer(device.config().channel_count(), device.config().sample_rate());
        // A mixer with nothing in it ends, which would end the bus: keep a silence playing in it
        bus.add(Zero::new(device.config().channel_count(), device.config().sample_rate()));
        let to_device = Player::connect_new(device.mixer());
        to_device.append(DullEars::new(mixed, cutoff.clone()));
        to_device.detach();
        Some(Sound { device: Some(device), bus, cutoff, dir, volumes, cache: HashMap::new(), master: 1.0, log, started: 0 })
    }

    /// Where the sounds that skip the muffling go: the device itself
    fn direct(&self) -> &Mixer {
        self.device.as_ref().map_or(&self.bus, |d| d.mixer())
    }

    /// A sound starts: count it, and say so when asked
    fn note_start(&mut self, what: &str, volume: f32, place: Option<([f32; 3], f32)>) {
        self.started += 1;
        if self.log {
            match place {
                Some((at, d)) => println!("sound: {what} vol={volume:.3} at=({:.0},{:.0},{:.0}) d={d:.0}", at[0], at[1], at[2]),
                None => println!("sound: {what} vol={volume:.3}"),
            }
        }
    }

    fn load(&mut self, name: &str) -> Option<SamplesBuffer> {
        let key = name.to_ascii_lowercase();
        if !self.cache.contains_key(&key) {
            let buf = crate::util::find_path(&self.dir, name).and_then(|p| load_wav(&p));
            if buf.is_none() {
                eprintln!("sound {name}: could not load");
            }
            self.cache.insert(key.clone(), buf);
        }
        self.cache[&key].clone()
    }

    /// How long a sound plays, in seconds (a second when it cannot be loaded)
    pub fn duration(&mut self, name: &str) -> f32 {
        use rodio::Source;
        self.load(name).and_then(|b| b.total_duration()).map_or(1.0, |d| d.as_secs_f32())
    }

    /// How stunned the ears are, 0.0..=1.0: everything heard is duller as it rises
    pub fn set_muffle(&mut self, stunned: f32) {
        let hz = if stunned < 0.01 { CLEAR_CUTOFF } else { muffled_to(stunned) };
        self.cutoff.store(hz.to_bits(), Ordering::Relaxed);
    }

    fn volume(&self, name: &str) -> Volume {
        self.volumes.get(&name.to_ascii_lowercase()).copied().unwrap_or(Volume { gain: 1.0, min: 300.0, max: 2000.0 })
    }

    /// The volume to give a player for `name` at `gain`: soundvol.txt and master applied
    pub fn output_volume(&self, name: &str, gain: f32) -> f32 {
        self.volume(name).gain * gain * self.master
    }

    /// Play a sound file found elsewhere (the shell finds its sounds through the mods' data path),
    /// with no position; `soundvol.txt` is asked by its file name
    pub fn play_path(&mut self, path: &Path, gain: f32) {
        let key = path.to_string_lossy().to_string();
        if !self.cache.contains_key(&key) {
            let buf = load_wav(path);
            if buf.is_none() {
                eprintln!("sound {}: could not load", path.display());
            }
            self.cache.insert(key.clone(), buf);
        }
        let Some(buf) = self.cache[&key].clone() else { return };
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        let volume = self.volume(&name).gain * gain * self.master;
        self.note_start(&name, volume, None);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf);
        player.detach();
    }

    /// Play a sound with no position (weapon, interface), `gain` scaling soundvol.txt
    pub fn play(&mut self, name: &str, gain: f32) {
        let Some(buf) = self.load(name) else { return };
        let volume = self.volume(name).gain * gain * self.master;
        self.note_start(name, volume, None);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf);
        player.detach();
    }

    /// Play a sound at `at` (map space), panned between the ears and faded by its distance from
    /// the listener over the range `soundvol.txt` gives it (see `falloff`)
    pub fn play_at(&mut self, name: &str, at: [f32; 3], listener: Listener, gain: f32) {
        let vol = self.volume(name);
        let d = distance(at, listener.pos);
        let fade = falloff(d, vol.min, vol.max);
        if fade <= 0.0 {
            return;
        }
        let Some(buf) = self.load(name) else { return };
        let dir = if d > 1e-3 { [(at[0] - listener.pos[0]) / d, (at[1] - listener.pos[1]) / d, (at[2] - listener.pos[2]) / d] } else { [0.0, 0.0, 1.0] };
        let (l, r) = pan_gains(dir, listener.right);
        let volume = vol.gain * fade * gain * self.master;
        self.note_start(name, volume, Some((at, d)));
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(panned(buf, l, r));
        player.detach();
    }

    /// A high whine that fades out over `seconds`: the ringing in the ears after a loud bang. It
    /// ignores `master`, which is turned down to muffle everything else at the same time.
    pub fn ring(&mut self, seconds: f32, gain: f32) {
        const RATE: u32 = 44100;
        let samples: Vec<f32> = (0..(seconds * RATE as f32) as usize).map(|i| {
            let t = i as f32 / RATE as f32;
            let fade = (1.0 - t / seconds).max(0.0).powi(2);
            ((t * 3400.0 * std::f32::consts::TAU).sin() * 0.6 + (t * 5200.0 * std::f32::consts::TAU).sin() * 0.25) * fade
        }).collect();
        let player = Player::connect_new(self.direct());
        player.set_volume(gain);
        player.append(SamplesBuffer::new(std::num::NonZero::new(1).unwrap(), std::num::NonZero::new(RATE).unwrap(), samples));
        player.detach();
    }

    /// The ringing in the ears after a flashbang, as the original plays it: `ringing.wav`,
    /// repeating while the flash's timer of `seconds` runs and fading out in a line over it, as
    /// loud at first as `strength` (0..1) says. Without the file, the whine of `ring`. Like it,
    /// it ignores `master`.
    pub fn ringing(&mut self, seconds: f32, strength: f32) {
        let Some(buf) = self.load("ringing.wav") else {
            self.ring(seconds, 0.2 * strength);
            return;
        };
        let (channels, rate) = (buf.channels(), buf.sample_rate());
        let once: Vec<f32> = buf.collect();
        let samples = fade_linear(&once, channels.get(), rate.get(), seconds);
        let player = Player::connect_new(self.direct());
        player.set_volume(self.volume("ringing.wav").gain * strength.clamp(0.0, 1.0));
        player.append(SamplesBuffer::new(channels, rate, samples));
        player.detach();
    }

    /// The thump of a blast, felt in the chest, `strength` (0..1) hard. Like the ringing, it
    /// ignores `master`, which is turned down for the rest.
    pub fn thump(&mut self, strength: f32) {
        const RATE: u32 = 44100;
        let player = Player::connect_new(self.direct());
        player.set_volume(strength.clamp(0.0, 1.0));
        player.append(SamplesBuffer::new(std::num::NonZero::new(1).unwrap(), std::num::NonZero::new(RATE).unwrap(), thump_samples(RATE, 0.5)));
        player.detach();
    }

    /// Start a looping sound, which stops when the returned player is dropped
    pub fn play_loop(&mut self, name: &str, gain: f32) -> Option<Player> {
        let buf = self.load(name)?;
        let volume = self.output_volume(name, gain);
        self.note_start(&format!("{name} (loop)"), volume, None);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf.repeat_infinite());
        Some(player)
    }

    /// Start a music file (OGG or WAV) playing at `volume` (already the setting times the
    /// master: music does not go through the muffling, and `soundvol.txt` is not asked), over
    /// and over when `looped`, else once, which stops when the returned player is dropped
    pub fn play_music(&mut self, path: &Path, volume: f32, looped: bool) -> Option<Player> {
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("music {}: {e}", path.display());
                return None;
            }
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let builder = rodio::Decoder::builder().with_data(file).with_byte_len(len);
        let player = Player::connect_new(self.direct());
        player.set_volume(volume);
        let decoded = if looped { builder.build_looped().map(|d| player.append(d)) } else { builder.build().map(|d| player.append(d)) };
        if let Err(e) = decoded {
            eprintln!("music {}: {e}", path.display());
            return None;
        }
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        self.note_start(&format!("music {name} ({})", if looped { "loop" } else { "once" }), volume, None);
        Some(player)
    }

    /// Whether the sound file `name` loads
    pub fn can_load(&mut self, name: &str) -> bool {
        self.load(name).is_some()
    }

    /// The range `soundvol.txt` gives a sound: its volume (0..1), the distance it is at full
    /// volume within and the one it is silent beyond
    pub fn range_of(&self, name: &str) -> (f32, f32, f32) {
        let v = self.volume(name);
        (v.gain, v.min, v.max)
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// How far each sound carries, by its lowercase name: the farthest it is heard, from the
/// text of `soundvol.txt`
pub fn reaches(text: &str) -> HashMap<String, f32> {
    parse_volumes(text).into_iter().map(|(name, v)| (name, v.max)).collect()
}

fn parse_volumes(text: &str) -> HashMap<String, Volume> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(name), Some(v), Some(min), Some(max)) = (it.next(), it.next(), it.next(), it.next()) else { continue };
        let (Ok(v), Ok(min), Ok(max)) = (v.parse::<f32>(), min.parse::<f32>(), max.parse::<f32>()) else { continue };
        out.insert(name.to_ascii_lowercase(), Volume { gain: v / 100.0, min, max: max.max(min + 1.0) });
    }
    out
}

/// `once`, a sound of `channels` interleaved channels at `rate`, repeated to fill `seconds` and
/// turned down in a line from its full volume at the start to nothing at the end
fn fade_linear(once: &[f32], channels: u16, rate: u32, seconds: f32) -> Vec<f32> {
    let channels = channels.max(1) as usize;
    let frames = (seconds.max(0.0) * rate as f32) as usize;
    let once_frames = once.len() / channels;
    if once_frames == 0 || frames == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(frames * channels);
    for f in 0..frames {
        let gain = 1.0 - f as f32 / frames as f32;
        let from = (f % once_frames) * channels;
        out.extend(once[from..from + channels].iter().map(|v| v * gain));
    }
    out
}

fn load_wav(path: &Path) -> Option<SamplesBuffer> {
    use rodio::Source;
    let decoder = rodio::Decoder::try_from(crate::gamedata::open(path).ok()?).ok()?;
    let (channels, rate) = (decoder.channels(), decoder.sample_rate());
    let samples: Vec<_> = decoder.collect();
    Some(SamplesBuffer::new(channels, rate, samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stunned_ears_hear_less_and_less_of_the_highs() {
        assert_eq!(muffled_to(0.0), CLEAR_CUTOFF);
        assert!((muffled_to(1.0) - STUNNED_CUTOFF).abs() < 0.5);
        assert!(muffled_to(0.5) < muffled_to(0.25) && muffled_to(0.25) < muffled_to(0.0));
    }

    #[test]
    fn stunned_ears_stay_that_way_for_the_hold_then_recover_smoothly() {
        assert_eq!(stunned_after(0.8, 0.0), 0.8);
        assert_eq!(stunned_after(0.8, STUN_HOLD - 0.1), 0.8);
        assert!(stunned_after(0.8, STUN_HOLD + 2.0) < 0.8 && stunned_after(0.8, STUN_HOLD + 2.0) > 0.0);
        assert_eq!(stunned_after(0.8, STUN_HOLD + STUN_ROLL_OFF), 0.0);
        assert_eq!(stunned_after(0.8, 60.0), 0.0);
        // Slowly at first, quickly in the middle, slowly at the end
        let drop = |a: f32, b: f32| stunned_after(1.0, STUN_HOLD + a) - stunned_after(1.0, STUN_HOLD + b);
        assert!(drop(0.0, 1.0) < drop(1.5, 2.5) && drop(3.0, 4.0) < drop(1.5, 2.5));
    }

    fn through_the_ears(samples: Vec<f32>, channels: u16, rate: u32, cutoff: f32) -> Vec<f32> {
        let buf = SamplesBuffer::new(std::num::NonZero::new(channels).unwrap(), std::num::NonZero::new(rate).unwrap(), samples);
        DullEars::new(buf, Arc::new(AtomicU32::new(cutoff.to_bits()))).collect()
    }

    #[test]
    fn dull_ears_keep_the_lows_and_take_the_highs_and_leave_a_clear_sound_alone() {
        let rate = 44100;
        let tone = |hz: f32| -> Vec<f32> { (0..rate).map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin()).collect() };
        let loudest = |v: &[f32]| v[v.len() / 2..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let low = through_the_ears(tone(100.0), 1, rate, 1000.0);
        let high = through_the_ears(tone(8000.0), 1, rate, 1000.0);
        assert!(loudest(&low) > 0.95, "{}", loudest(&low));
        assert!(loudest(&high) < 0.05, "{}", loudest(&high));
        assert_eq!(through_the_ears(tone(8000.0), 1, rate, CLEAR_CUTOFF), tone(8000.0));
        // Two channels are filtered on their own
        let stereo = through_the_ears(vec![1.0, 0.0, 1.0, 0.0, 1.0, 0.0], 2, rate, 1000.0);
        assert!(stereo.iter().skip(1).step_by(2).all(|&v| v == 0.0));
        assert!(stereo.iter().step_by(2).all(|&v| v > 0.0));
    }

    #[test]
    fn the_cutoff_can_change_while_a_sound_plays() {
        let rate = 44100;
        let buf = SamplesBuffer::new(std::num::NonZero::new(1).unwrap(), std::num::NonZero::new(rate).unwrap(),
            (0..rate * 2).map(|i| (i as f32 / rate as f32 * 8000.0 * std::f32::consts::TAU).sin()).collect::<Vec<f32>>());
        let cutoff = Arc::new(AtomicU32::new(CLEAR_CUTOFF.to_bits()));
        let mut ears = DullEars::new(buf, cutoff.clone());
        let first: Vec<f32> = ears.by_ref().take(rate as usize).collect();
        cutoff.store(500.0f32.to_bits(), Ordering::Relaxed);
        let second: Vec<f32> = ears.collect();
        let loudest = |v: &[f32]| v[v.len() / 2..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loudest(&first) > 0.9 && loudest(&second) < 0.02, "{} {}", loudest(&first), loudest(&second));
    }

    // The game's sounds are added to a bus that stays alive on a silence, and the whole of it is
    // heard through the ears
    #[test]
    fn what_is_added_to_the_bus_later_is_heard_dulled_live() {
        let (two, rate) = (std::num::NonZero::new(2u16).unwrap(), std::num::NonZero::new(8000u32).unwrap());
        let (bus, mixed) = rodio::mixer::mixer(two, rate);
        bus.add(Zero::new(two, rate));
        let cutoff = Arc::new(AtomicU32::new(CLEAR_CUTOFF.to_bits()));
        let mut ears = DullEars::new(mixed, cutoff.clone());
        // Nothing is playing: silence, and the bus does not end
        assert!(ears.by_ref().take(1000).all(|v| v == 0.0));
        // A sound, a brief one that ends, then silence again
        let tone: Vec<f32> = (0..4000).map(|i| (i as f32 / 8000.0 * 1500.0 * std::f32::consts::TAU).sin()).collect();
        bus.add(SamplesBuffer::new(two, rate, tone.clone()));
        let heard: Vec<f32> = ears.by_ref().take(2000).collect();
        assert!(heard.iter().fold(0.0f32, |m, v| m.max(v.abs())) > 0.9);
        assert!(ears.by_ref().take(5000).count() == 5000, "the bus ended");
        // And the same sound once the ears are stunned
        cutoff.store(300.0f32.to_bits(), Ordering::Relaxed);
        bus.add(SamplesBuffer::new(two, rate, tone));
        let dull: Vec<f32> = ears.take(2000).collect();
        let loudest = dull[500..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loudest < 0.1, "{loudest}");
    }

    #[test]
    fn the_thump_is_low_hits_at_once_and_dies_away() {
        let rate = 44100;
        let t = thump_samples(rate, 0.5);
        assert_eq!(t.len(), rate as usize / 2);
        let loudest = |a: f32, b: f32| t[(a * rate as f32) as usize..(b * rate as f32) as usize].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loudest(0.0, 0.05) > 0.4);
        assert!(loudest(0.4, 0.5) < 0.1 * loudest(0.0, 0.05));
        assert!(t.iter().all(|v| v.abs() <= 1.0));
        // Mostly low: the swing from one sample to the next is small
        let busy = t.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(busy < 0.1, "{busy}");
    }

    #[test]
    fn the_ringing_repeats_to_fill_its_time_and_fades_out_in_a_line() {
        // One loud channel of four samples, wanted for 8 frames at 4 a second
        let out = fade_linear(&[1.0, 1.0, 1.0, 1.0], 1, 4, 2.0);
        assert_eq!(out.len(), 8);
        assert_eq!(out[0], 1.0);
        assert!((out[4] - 0.5).abs() < 1e-6 && (out[6] - 0.25).abs() < 1e-6, "{out:?}");
        assert!(out.windows(2).all(|w| w[1] < w[0]));
        // Stereo frames stay together
        let st = fade_linear(&[1.0, -1.0], 2, 2, 1.0);
        assert_eq!(st, vec![1.0, -1.0, 0.5, -0.5]);
        assert!(fade_linear(&[], 1, 4, 2.0).is_empty() && fade_linear(&[1.0], 1, 4, 0.0).is_empty());
    }

    #[test]
    fn a_sound_is_full_inside_its_near_range_and_silent_at_its_far_one() {
        // A footstep: 300 to 1500
        assert_eq!(falloff(0.0, 300.0, 1500.0), 1.0);
        assert_eq!(falloff(300.0, 300.0, 1500.0), 1.0);
        assert_eq!(falloff(1500.0, 300.0, 1500.0), 0.0);
        assert_eq!(falloff(5000.0, 300.0, 1500.0), 0.0);
        // Beyond the near range it is the inverse of the distance: 6 dB a doubling
        assert!((falloff(600.0, 300.0, 1500.0) - 0.5).abs() < 1e-6);
        assert!((falloff(1200.0, 300.0, 3000.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn the_falloff_never_rises_with_distance_and_is_never_a_cliff() {
        let mut last = 1.0;
        for i in 0..=300 {
            let g = falloff(i as f32 * 10.0, 300.0, 2000.0);
            assert!(g <= last + 1e-6 && (0.0..=1.0).contains(&g), "{i}: {g}");
            assert!(last - g < 0.05, "a jump at {}: {last} to {g}", i * 10);
            last = g;
        }
        // A shot heard across a room is not 14 dB down, as it was at a fixed distance of two
        assert!(falloff(500.0, 1000.0, 10000.0) == 1.0);
    }

    #[test]
    fn panning_keeps_the_power_and_sends_a_side_sound_to_its_ear() {
        let right = [1.0, 0.0, 0.0];
        let (l, r) = pan_gains([0.0, 0.0, 1.0], right);
        assert!((l - 1.0).abs() < 1e-5 && (r - 1.0).abs() < 1e-5, "ahead is as it is: {l} {r}");
        let (l, r) = pan_gains([1.0, 0.0, 0.0], right);
        assert!(l.abs() < 1e-5 && r > 1.4, "{l} {r}");
        let (l, r) = pan_gains([-1.0, 0.0, 0.0], right);
        assert!(r.abs() < 1e-5 && l > 1.4);
        for p in [-0.7f32, -0.2, 0.3, 0.9] {
            let (l, r) = pan_gains([p, 0.0, (1.0 - p * p).sqrt()], right);
            assert!((l * l + r * r - 2.0).abs() < 1e-4, "power at {p}");
        }
    }

    #[test]
    fn a_panned_sound_is_two_channels_with_each_its_gain() {
        let two = std::num::NonZero::new(2u16).unwrap();
        let rate = std::num::NonZero::new(8000u32).unwrap();
        let mono = SamplesBuffer::new(std::num::NonZero::new(1u16).unwrap(), rate, vec![1.0, 0.5]);
        let out = panned(mono, 0.25, 1.0);
        assert_eq!(out.channels(), two);
        assert_eq!(out.collect::<Vec<f32>>(), vec![0.25, 1.0, 0.125, 0.5]);
        let st = SamplesBuffer::new(two, rate, vec![1.0, -1.0]);
        assert_eq!(panned(st, 0.5, 2.0).collect::<Vec<f32>>(), vec![0.5, -2.0]);
    }

    #[test]
    fn a_headless_run_logs_what_it_starts_without_a_device() {
        let dir = std::env::temp_dir().join(format!("rr-snd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One short mono wav: 4 samples
        let mut wav = Vec::new();
        let data: Vec<u8> = [0i16, 1000, -1000, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(&data);
        std::fs::write(dir.join("t.wav"), &wav).unwrap();
        std::fs::write(dir.join("soundvol.txt"), "T.WAV 50 100 1000\n").unwrap();
        // SAFETY: tests that read this variable run here only
        unsafe { std::env::set_var("RR_SOUND_NULL", "1") };
        let mut snd = Sound::open(&dir).expect("a headless sound");
        unsafe { std::env::remove_var("RR_SOUND_NULL") };
        assert!(snd.log && snd.device.is_none());
        let at_ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0] };
        snd.play("t.wav", 1.0);
        // Half of the near range, so full: 0.5 from soundvol
        snd.play_at("t.wav", [0.0, 0.0, 50.0], at_ear, 1.0);
        // At 400 units: 100/400 of it
        snd.play_at("t.wav", [0.0, 0.0, 400.0], at_ear, 1.0);
        // Out of range: nothing starts
        snd.play_at("t.wav", [0.0, 0.0, 1200.0], at_ear, 1.0);
        assert_eq!(snd.started, 3);
        assert_eq!(snd.range_of("T.wav"), (0.5, 100.0, 1000.0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_volume_lines() {
        let v = parse_volumes("F_TWINT1.WAV 15 200 500\nbad line\n\nC_SB5K3.WAV 100 1000 10000\n");
        assert_eq!(v.len(), 2);
        let f = v["f_twint1.wav"];
        assert_eq!((f.gain, f.min, f.max), (0.15, 200.0, 500.0));
    }
}
