//! Sound playback for the game's WAV files in `data/sound`.
//!
//! Volumes and audible distances come from `soundvol.txt`, whose lines are
//! `NAME.WAV volume(0-100) min_distance max_distance` in map units. As DirectSound plays them: a
//! volume is turned into a gain by `volume_gain` (decibels, not a straight line), a sound is at
//! full volume inside its minimum distance, falls as `min / distance` beyond it and is muted
//! beyond its maximum. A 3D sound is a live voice, heard from the listener's place every frame
//! (`Sound::update_voices`), and sends part of itself to the reverb of the room the listener is in,
//! less the farther it is (`room_auto_gain`).

use crate::eax::{Presets, Room};
use crate::hrtf::{Binaural, HrtfSet};
use crate::occlusion::Render;
use crate::reverb::{Control as ReverbControl, ReverbSource, SendBus};
use crate::sound_ready::{load_wav, Clip, Head, Loader};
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

impl Volume {
    /// A sound `soundvol.txt` has no line for: played at the volume it is asked at, over the
    /// range a DirectSound 3D buffer starts with: full inside 1 metre (100 units, at the game's
    /// distance factor of 0.01), then `min / d`, with no far limit. Without it a terrorist's
    /// bark or death cry from across the level was as loud as one beside the player.
    const UNLISTED: Volume = Volume { gain: 1.0, min: 100.0, max: f32::INFINITY };
    /// A speech sound with no line (every bark, wound and death cry has none): the speech
    /// emitter's own range, full inside 300 units and out of earshot past 3000, at volume 100
    const SPEECH_UNLISTED: Volume = Volume { gain: 1.0, min: 300.0, max: 3000.0 };
    /// A gunshot with no line: its own volume, heard from 1000 to 10000 units
    const GUNSHOT_UNLISTED: Volume = Volume { gain: 1.0, min: 1000.0, max: 10000.0 };
    /// An animated object's loop with no line: its emitter's own range, full inside 100 units and
    /// out of earshot past 1200, at volume 100
    const LOOP_UNLISTED: Volume = Volume { gain: 1.0, min: 100.0, max: 1200.0 };
}

/// Where the listener is, in map space
#[derive(Clone, Copy)]
pub struct Listener {
    pub pos: [f32; 3],
    /// Unit vector pointing to the listener's right
    pub right: [f32; 3],
    /// Unit vector pointing the way the listener looks (at a right angle to `right`)
    pub forward: [f32; 3],
}

/// What a sound is, to the SOUND page's switches and sliders: the class of the wrapper that plays it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Everything played through the generic request (speech, room loops, spots, hits, reloads)
    Ambient,
    Gunshot,
    Footstep,
    Radio,
    /// The sounds of the shell's widgets: the menus, the briefing, the quick menu
    Interface,
}

/// One row of the SOUND page: its checkbox and its slider (0..1)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    pub on: bool,
    pub volume: f32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel { on: true, volume: 1.0 }
    }
}

impl Channel {
    /// How much of the sound gets through: its slider, or nothing when it is off
    pub fn level(&self) -> f32 {
        if self.on { self.volume.clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// The SOUND page's rows
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Levels {
    pub master: Channel,
    pub ambient: Channel,
    pub gunshot: Channel,
    pub footstep: Channel,
    pub radio: Channel,
    /// SHELL SOUND's row
    pub interface: Channel,
}

impl Levels {
    /// How much of a class gets through (0..1): MASTER's value times the class's own, each its
    /// switch times its slider, so a class that is off or a master that is off is nothing
    pub fn of(&self, class: Class) -> f32 {
        let own = match class {
            Class::Ambient => self.ambient.level(),
            Class::Gunshot => self.gunshot.level(),
            Class::Footstep => self.footstep.level(),
            Class::Radio => self.radio.level(),
            Class::Interface => self.interface.level(),
        };
        self.master.level() * own
    }
}

/// How many names with no file the cache remembers before it forgets them all
const MISSING_KEPT: usize = 256;

/// The test sound of the SOUND page's slider whose left arrow is control `left` (57, 59 .. 67): its row,
/// 0 (MASTER) to 5 (SHELL SOUND), and the file. ACTION MUSIC's arrows have none.
pub fn test_sound(left: i64) -> Option<(usize, &'static str)> {
    const FILES: [&str; 6] = ["l_vheli.wav", "a_lgdog.wav", "c_ps45.wav", "f_gwpud1.wav", "english/tm_ack.wav", "i_error.wav"];
    let row = (0..FILES.len()).find(|&row| left == 57 + 2 * row as i64)?;
    Some((row, FILES[row]))
}

/// The volume (0..1) a row's test sound plays at: the row's own slider, nothing with the row off
pub fn test_level(levels: &Levels, row: usize) -> f32 {
    [levels.master, levels.ambient, levels.gunshot, levels.footstep, levels.radio, levels.interface].get(row).map_or(0.0, Channel::level)
}

/// The volume (0..1) a briefing voice is started at: MASTER times SHELL SOUND, none when that is not above the least
/// the original starts it at (0.1 of its 0 to 100 scale)
pub fn briefing_voice_level(levels: &Levels) -> Option<f32> {
    let v = levels.master.level() * levels.interface.level();
    (v * 100.0 > 0.1).then_some(v)
}

/// Ours, off unless asked for: how 3D sounds are heard beyond what the original does
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// A sound eases out over the last quarter of its range instead of being cut at its end
    pub soft_edge: bool,
    /// A sound moving toward or away from the listener rises or falls in pitch
    pub doppler: bool,
    /// A change of room's reverb fades over a second and a half instead of switching
    pub room_fade: bool,
}

/// What a 3D sound follows while it plays: the sim's character it comes from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    Npc(usize),
    Player(usize),
}

/// Samples a fading change of room takes (1.5 s at 44.1 kHz)
const ROOM_FADE_SAMPLES: u32 = 66_150;
/// How fast sound travels, in map units (centimetres) a second
const SPEED_OF_SOUND: f32 = 34_300.0;

/// The gain DirectSound's volume setting gives a request at `v` (0 to 100): `v` at or below 0 is
/// silence, above 100 is 100, and between it is `5000 log10(v / 100)` hundredths of a decibel
/// (so (v/100)^2.5: 50 is 15 dB down, 25 is 30 down, 10 is 50 down)
pub fn volume_gain(v: f32) -> f32 {
    if v.is_nan() || v <= 0.0 {
        return 0.0;
    }
    let v = v.min(100.0);
    let centibels = (5000.0 * (v / 100.0).log10()).trunc();
    10f32.powf(centibels / 2000.0)
}

/// How loud a sound is at `d` units, where `min` and `max` are its range in `soundvol.txt`: DirectSound's
/// own law with its rolloff at 1: full inside `min`, then `min / d` (6 dB for each doubling), and
/// nothing at all beyond `max`
pub fn distance_gain(d: f32, min: f32, max: f32) -> f32 {
    if d > max {
        0.0
    } else if d <= min {
        1.0
    } else {
        min / (min + (d - min))
    }
}

/// `distance_gain` with a soft edge (ours): eased to nothing over the last quarter of the way to
/// `max`, where it is not heard at all
pub fn soft_distance_gain(d: f32, min: f32, max: f32) -> f32 {
    if d <= min {
        return 1.0;
    }
    if d >= max {
        return 0.0;
    }
    let near = min / d;
    if max.is_infinite() {
        // No far limit, so no edge to ease out to
        return near;
    }
    let edge = max - 0.25 * (max - min);
    if d <= edge { near } else { near * (max - d) / (max - edge) }
}

/// How much of a sound goes to the room's reverb at `d` units: all of it, falling with the
/// distance by the environment's rolloff factor (`min / (min + rolloff (d - min))`, none at 0),
/// and nothing beyond `max`
pub fn send_gain(d: f32, min: f32, max: f32, rolloff: f32) -> f32 {
    if d > max {
        0.0
    } else if d <= min || rolloff <= 0.0 {
        1.0
    } else {
        min / (min + rolloff * (d - min))
    }
}

/// The decay time, in seconds, of the reverb's default environment, for a sound heard where no
/// environment is set
pub const DEFAULT_DECAY_TIME: f32 = 1.49;
/// How far sound travels in a second for the reverb's distance rule: 343.3 m, in map units (100 a
/// metre at the game's distance factor of 0.01)
const DECAY_UNITS_PER_SECOND: f32 = 34_330.0;

/// What is left of a sound's send to the room's reverb at `d` units, where the reverb dies away
/// over `decay_time` seconds, as the playback stack does when a sound sets its room level to be
/// worked out from its distance (the default, and the game never changes it). Beyond the sound's
/// minimum distance the send falls by 60 dB over the distance sound travels in the decay time,
/// counted from `min`, from all of it toward the direct path's own level at that distance
/// (`min / d`, which stops falling at `max`). So a sound far off is as dry as it is loud, a room
/// that dies away quickly keeps far sounds out of its reverb sooner, and inside `min`, in a room
/// with no decay, or with no `min`, nothing is taken off.
pub fn room_auto_gain(d: f32, min: f32, max: f32, decay_time: f32) -> f32 {
    if !(d > min && decay_time > 0.0 && min > 0.0) {
        return 1.0;
    }
    let dry = if min <= max { min / d.min(max) } else { 1.0 };
    let decays = (d - min) / (decay_time * DECAY_UNITS_PER_SECOND);
    0.001f32.powf(decays) * (1.0 - dry) + dry
}

/// The pitch a sound is heard at when it and the listener part (positive) or close (negative) by
/// `receding` units a second: DirectSound's own Doppler is off in the original, this is ours
pub fn doppler_pitch(receding: f32) -> f32 {
    (SPEED_OF_SOUND / (SPEED_OF_SOUND + receding)).clamp(0.5, 2.0)
}

/// The gains of the left and right channels for a sound whose direction from the listener is
/// the unit vector `dir`, the listener's right being `right`. A sound straight ahead or behind
/// is heard as it is in both; to one side, from that ear only (the power stays the same).
pub fn pan_gains(dir: [f32; 3], right: [f32; 3]) -> (f32, f32) {
    let p = (dir[0] * right[0] + dir[1] * right[1] + dir[2] * right[2]).clamp(-1.0, 1.0);
    let angle = (p + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos() * std::f32::consts::SQRT_2, angle.sin() * std::f32::consts::SQRT_2)
}

/// The gains of the left and right channels for a DirectSound pan of `p` hundredths of a decibel:
/// above 0 the left is turned down by `p` / 100 dB and the right is as it is, below 0 the other way
pub fn pan_db_gains(p: i32) -> (f32, f32) {
    let down = |hundredths: i32| 10f32.powf(-(hundredths.abs() as f32) / 2000.0);
    match p {
        0 => (1.0, 1.0),
        p if p > 0 => (down(p), 1.0),
        p => (1.0, down(p)),
    }
}

/// The priority of a gun-fire sound
pub const GUN_PRIORITY: u8 = 8;
/// The priority of a door's opening or closing sound
pub const DOOR_PRIORITY: u8 = 7;
/// The priority of the grunt of the man a player controls when he is hit (`sim::HIT_GRUNT`)
pub const HIT_GRUNT_PRIORITY: u8 = 10;
/// How near a smoke column's loop is at its loudest, and how far it carries
const SMOKE_RANGE: (f32, f32) = (100.0, 500.0);
/// The priority of an animated object's looping sound
pub const LOOP_PRIORITY: u8 = 4;
/// The priority of the sound of a destroyed door's piece striking the world
pub const PIECE_PRIORITY: u8 = 4;
/// The priority of a burst of sparks
pub const SPARK_PRIORITY: u8 = 4;
/// How many 2D voices there are
pub const VOICES_2D: usize = 10;
/// The priority of a grenade's bounce
pub const BOUNCE_PRIORITY: u8 = 4;
/// The priority of the sound of a bullet's hit on a door, an object or a car
pub const HIT_PRIORITY: u8 = 4;
/// While it plays, how much the new hits' own ticks must add up to before one cuts it
pub const HIT_GAP: f32 = 0.2;
/// The priority from which a 3D voice is in the first of the two pools; a lower one is in the other
const HIGH_PRIORITY: u8 = 7;
/// A voice of this priority or above is never stolen
const NEVER_STOLEN: u8 = 11;

/// Which of the two 3D pools a voice of `priority` is in: 0 for priority 7 and up, 1 below
pub fn pool_of(priority: u8) -> usize {
    if priority >= HIGH_PRIORITY { 0 } else { 1 }
}

/// How many 3D voices each pool has: 6, or 12 with USE MAXIMAL SOUNDS
pub fn pool_size(maximal: bool) -> usize {
    if maximal { 12 } else { 6 }
}

/// When the pool is full, which of its voices (as `(priority, looping)`) a request of `request`
/// priority takes the slot of: only a looping voice can be stolen, the one with the lowest priority
/// number (the first of equals; one of 11 or more is never), and only when that number is below
/// the request's. A pool of one-shots, or of voices as high as the request, gives none.
pub fn steal_victim(pool: &[(u8, bool)], request: u8) -> Option<usize> {
    let mut victim: Option<usize> = None;
    for (i, &(priority, looping)) in pool.iter().enumerate() {
        if looping && priority < NEVER_STOLEN && victim.is_none_or(|v| priority < pool[v].0) {
            victim = Some(i);
        }
    }
    victim.filter(|&v| pool[v].0 < request)
}

/// What a request for a 3D voice comes to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// A slot of its pool is free
    Start,
    /// It takes the slot of the voice at this place in the list of voices held
    Steal(usize),
    /// The pool is full of voices it cannot take the place of: the request is dropped, not queued
    Drop,
}

/// What a request of `request` priority comes to when the voices held have `held` priorities (None
/// for a voice with none, which is in neither pool), each pool having `cap` slots. The voices
/// held here are one-shots, so a full pool drops the request.
pub fn admission(held: &[Option<u8>], cap: usize, request: u8) -> Admission {
    let pool = pool_of(request);
    let members: Vec<usize> = (0..held.len()).filter(|&i| held[i].is_some_and(|q| pool_of(q) == pool)).collect();
    if members.len() < cap {
        return Admission::Start;
    }
    let view: Vec<(u8, bool)> = members.iter().map(|&i| (held[i].unwrap_or(0), false)).collect();
    steal_victim(&view, request).map_or(Admission::Drop, |v| Admission::Steal(members[v]))
}

/// How long a looping voice plays after it is asked for, in seconds
pub const LOOP_SECONDS: f32 = 3.5;
/// The loops that go on past it
const SUSTAINED: [&str; 5] = ["c_mmgn1a", "c_mmgn2a", "c_mmgn3a", "c_mgm60l", "c_smgm12l"];

/// Whether a looping sound is stopped `age` seconds after it was asked for: after 3.5 s, unless it
/// is one of the five machine-gun loops
pub fn loop_expired(name: &str, age: f32) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.trim_end_matches(".wav");
    age > LOOP_SECONDS && !SUSTAINED.contains(&stem)
}

/// What a 3D sound is at the listener's ears, and what it sends to the room
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    pub left: f32,
    pub right: f32,
    pub send: f32,
    /// The gains of its lows and its highs, for what is in the way (1 and 1: nothing)
    pub lf: f32,
    pub hf: f32,
}

/// The mix of a sound at `at` for a listener, where `base` is the volume it is played at (the
/// curve already applied), `min`, `max` its range, `room` the reverb environment the listener is
/// in (none: the default one's decay, no rolloff) and `way` what the level in between does to it
#[allow(clippy::too_many_arguments)]
fn mix_of(listener: Listener, at: [f32; 3], base: f32, min: f32, max: f32, soft: bool, room: Option<Room>, way: Render) -> Mix {
    // What is left of its volume after the portals it came through goes through the volume curve
    // with the rest of it
    let base = base * volume_gain(way.volume * 100.0);
    let d = distance(at, listener.pos);
    let direct = if soft { soft_distance_gain(d, min, max) } else { distance_gain(d, min, max) };
    let dir = if d > 1e-3 { [(at[0] - listener.pos[0]) / d, (at[1] - listener.pos[1]) / d, (at[2] - listener.pos[2]) / d] } else { [0.0, 0.0, 1.0] };
    let (l, r) = pan_gains(dir, listener.right);
    let (rolloff, decay_time) = room.map_or((0.0, DEFAULT_DECAY_TIME), |r| (r.room_rolloff, r.decay_time));
    let send = send_gain(d, min, max, rolloff) * room_auto_gain(d, min, max, decay_time);
    Mix { left: base * direct * l, right: base * direct * r, send: base * send * way.send, lf: way.lf, hf: way.hf }
}

/// Where a sound at `at` is from the listener: its direction in the listener's own terms (to the
/// right, up, ahead; of unit length) and how far it is in metres (at the game's distance factor
/// of 0.01, 100 units to the metre), which is what picks the ears' responses for it
pub fn aim_of(listener: Listener, at: [f32; 3]) -> ([f32; 3], f32) {
    let d = [at[0] - listener.pos[0], at[1] - listener.pos[1], at[2] - listener.pos[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let (f, r) = (listener.forward, listener.right);
    // Map space has the right, up and ahead of a left-handed frame: up is ahead across right
    let up = [f[1] * r[2] - f[2] * r[1], f[2] * r[0] - f[0] * r[2], f[0] * r[1] - f[1] * r[0]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let dir = if len > 1e-3 { [dot(d, r) / len, dot(d, up) / len, dot(d, f) / len] } else { [0.0, 0.0, 1.0] };
    (dir, len / 100.0)
}

/// How far below ear level, in degrees, 3D headphone sound takes a sound's direction with
/// `hrtf_low_angle` at its original value: all the way down
pub const HRTF_LOW_ANGLE_ORIGINAL: f32 = 90.0;
/// The `hrtf_low_angle` setting's own value (par+: hrtf_low_angle)
pub const HRTF_LOW_ANGLE: f32 = 20.0;

/// The slowest and fastest a sound may be played at, as a part of its own rate (engine: a bound
/// on how long a pitched copy is and on the work of making it; a speaker's rate outside it plays
/// at the line's own rate)
pub const SPEED_RANGE: (f32, f32) = (0.25, 4.0);

/// The direction 3D headphone sound hears a sound in `dir` (the listener's right, up and ahead,
/// as `aim_of` gives it) from: at most `low_angle` degrees below ear level, its azimuth kept
/// (par+: hrtf_low_angle)
pub fn hrtf_direction(dir: [f32; 3], low_angle: f32) -> [f32; 3] {
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-6 {
        return dir;
    }
    let lowest = -low_angle.to_radians();
    if (dir[1] / len).clamp(-1.0, 1.0).asin() >= lowest {
        return dir;
    }
    // The azimuth `HrtfSet::around` takes for it, straight ahead when it is straight below
    let azimuth = dir[0].atan2(dir[2]);
    [lowest.cos() * azimuth.sin(), lowest.sin(), lowest.cos() * azimuth.cos()]
}

/// `buf` at `rate` (see `resample::resample`); as it is when it is at that rate already
fn at_rate(buf: SamplesBuffer, rate: rodio::SampleRate) -> SamplesBuffer {
    let from = buf.sample_rate();
    if from == rate {
        return buf;
    }
    let channels = buf.channels();
    let src: Vec<f32> = buf.collect();
    SamplesBuffer::new(channels, rate, crate::resample::resample(&src, channels.get() as usize, from.get(), rate.get()))
}

/// `buf`, a sound played over and over, at `rate` (see `resample::resample_loop`: its end runs on
/// into its start); as it is when it is at that rate already
fn at_rate_loop(buf: SamplesBuffer, rate: rodio::SampleRate) -> SamplesBuffer {
    let from = buf.sample_rate();
    if from == rate {
        return buf;
    }
    let channels = buf.channels();
    let src: Vec<f32> = buf.collect();
    SamplesBuffer::new(channels, rate, crate::resample::resample_loop(&src, channels.get() as usize, from.get(), rate.get()))
}

/// `buf` as two channels, each given its gain
fn panned(buf: impl Into<Clip>, left: f32, right: f32) -> Clip {
    buf.into().panned(left, right)
}

/// What a playing 3D sound is told each frame (`f32` bits): its gain in each ear, what it sends to
/// the room, and the gains of its lows and highs on the way to the ears
struct VoiceControl {
    gains: [AtomicU32; 5],
    /// Where it is from the listener (`aim_of`): the direction's three parts and the metres
    aim: [AtomicU32; 4],
}

impl VoiceControl {
    fn new() -> VoiceControl {
        VoiceControl {
            gains: [0.0f32, 0.0, 0.0, 1.0, 1.0].map(|v| AtomicU32::new(v.to_bits())),
            aim: [0.0f32, 0.0, 1.0, 1.0].map(|v| AtomicU32::new(v.to_bits())),
        }
    }

    fn set_aim(&self, (dir, metres): ([f32; 3], f32)) {
        for (a, v) in self.aim.iter().zip([dir[0], dir[1], dir[2], metres]) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    fn aim(&self) -> ([f32; 3], f32) {
        let [x, y, z, m] = self.aim.each_ref().map(|a| f32::from_bits(a.load(Ordering::Relaxed)));
        ([x, y, z], m)
    }

    fn set(&self, m: Mix) {
        for (a, v) in self.gains.iter().zip([m.left, m.right, m.send, m.lf, m.hf]) {
            a.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    fn get(&self) -> [f32; 5] {
        self.gains.each_ref().map(|a| f32::from_bits(a.load(Ordering::Relaxed)))
    }
}

/// Where the shelf that muffles a sound on its way to the ears turns: EAX 2's default reference
const SHELF_HZ: f32 = 5000.0;

/// Ours: how many frames a voice heard through the ears' responses goes between looks at where
/// it is (0.7 ms at 48 kHz); a change it finds is faded in over `hrtf::FADE` frames
const STEER_EVERY: u32 = 32;

/// A two-channel sound heard through the gains of its `VoiceControl`, moved toward each new
/// value over a few milliseconds (so a turning head does not click), with the part it sends to
/// the room's reverb added to the send bus. What is in its way is a shelf: below `SHELF_HZ` it
/// is turned by the lows' gain, above by the highs'.
///
/// With 3D headphone sound (`binaural`) the two channels are heard as one, at the gain the pan's
/// two gains share, through the pair of ear responses for where the sound is; the send to the
/// room is as without.
struct Spatial<S: Source<Item = f32>> {
    inner: S,
    control: Arc<VoiceControl>,
    sends: Arc<SendBus>,
    now: [f32; 5],
    channel: usize,
    reach: f32,
    low: [f32; 2],
    binaural: Option<Box<Binaural>>,
    /// The right ear's sample of the frame whose left was given last
    right: Option<f32>,
    /// Frames until the voice next looks at where it is
    steer_in: u32,
}

impl<S: Source<Item = f32>> Spatial<S> {
    fn new(inner: S, control: Arc<VoiceControl>, sends: Arc<SendBus>) -> Spatial<S> {
        let now = control.get();
        let reach = 1.0 - (-std::f32::consts::TAU * SHELF_HZ / inner.sample_rate().get() as f32).exp();
        Spatial { inner, control, sends, now, channel: 0, reach, low: [0.0; 2], binaural: None, right: None, steer_in: 0 }
    }

    /// The voice heard through `binaural`, the ears' responses for where it is
    fn through(mut self, binaural: Option<Binaural>) -> Spatial<S> {
        self.binaural = binaural.map(Box::new);
        self
    }

    /// The next sample with 3D headphone sound: a whole frame is taken at its left ear's sample,
    /// and its right ear's is given next
    fn next_binaural(&mut self) -> Option<f32> {
        if let Some(r) = self.right.take() {
            return Some(r);
        }
        let x0 = self.inner.next()?;
        let x1 = self.inner.next().unwrap_or(x0);
        let to = self.control.get();
        for (n, t) in self.now.iter_mut().zip(to) {
            *n += (t - *n) * 0.01;
        }
        self.sends.add(0, x0 * self.now[2]);
        self.sends.add(1, x1 * self.now[2]);
        let x = 0.5 * (x0 + x1);
        let (lf, hf) = (self.now[3], self.now[4]);
        let y = if (lf - 1.0).abs() < 1e-4 && (hf - 1.0).abs() < 1e-4 {
            self.low[0] = x;
            x
        } else {
            self.low[0] += self.reach * (x - self.low[0]);
            lf * self.low[0] + hf * (x - self.low[0])
        };
        // The pan's gains keep the power of the sound between them: what they share is its gain
        let gain = ((self.now[0] * self.now[0] + self.now[1] * self.now[1]) * 0.5).sqrt();
        let b = self.binaural.as_mut()?;
        if self.steer_in == 0 {
            let (dir, metres) = self.control.aim();
            b.steer(dir, metres);
            self.steer_in = STEER_EVERY;
        }
        self.steer_in -= 1;
        let [l, r] = b.process(y * gain);
        self.right = Some(r);
        Some(l)
    }
}

impl<S: Source<Item = f32>> Iterator for Spatial<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.binaural.is_some() {
            return self.next_binaural();
        }
        let x = self.inner.next()?;
        let c = self.channel;
        self.channel = (c + 1) % 2;
        if c == 0 {
            let to = self.control.get();
            for (n, t) in self.now.iter_mut().zip(to) {
                *n += (t - *n) * 0.01;
            }
        }
        self.sends.add(c, x * self.now[2]);
        let (lf, hf) = (self.now[3], self.now[4]);
        // Nothing in the way: the sound as it is, and the filter kept where the sound is
        let y = if (lf - 1.0).abs() < 1e-4 && (hf - 1.0).abs() < 1e-4 {
            self.low[c] = x;
            x
        } else {
            self.low[c] += self.reach * (x - self.low[c]);
            lf * self.low[c] + hf * (x - self.low[c])
        };
        Some(y * self.now[c])
    }
}

/// A 3D voice as the bus plays it: `buf` in two channels, heard through `control`, sending to the
/// room on `sends`. `bus` is the channel count and rate of the bus it plays on. The sound is
/// brought to the bus's rate first (`Clip::brought_to`; a loaded sound is there already): the room's
/// reverb takes the sends once for every frame of the bus, so a sound still at its file's rate
/// (22050 Hz for most of the game's) would reach the room on some frames and not on the others,
/// chopped.
/// With `binaural` it is heard through the ears' responses (see `Spatial`).
fn spatial_voice(buf: impl Into<Clip>, control: Arc<VoiceControl>, sends: Arc<SendBus>, bus: (rodio::ChannelCount, rodio::SampleRate), binaural: Option<Binaural>) -> impl Source<Item = f32> {
    Spatial::new(panned(buf.into().brought_to(bus.1, false), 1.0, 1.0), control, sends).through(binaural)
}

impl<S: Source<Item = f32>> Source for Spatial<S> {
    fn current_span_len(&self) -> Option<usize> { self.inner.current_span_len() }
    fn channels(&self) -> rodio::ChannelCount { self.inner.channels() }
    fn sample_rate(&self) -> rodio::SampleRate { self.inner.sample_rate() }
    fn total_duration(&self) -> Option<std::time::Duration> { self.inner.total_duration() }
}

/// `spatial_voice` of a buffer that goes round and round
fn spatial_loop(buf: impl Into<Clip>, control: Arc<VoiceControl>, sends: Arc<SendBus>, bus: (rodio::ChannelCount, rodio::SampleRate), binaural: Option<Binaural>) -> impl Source<Item = f32> {
    Spatial::new(panned(buf.into().brought_to(bus.1, true), 1.0, 1.0).looped(), control, sends).through(binaural)
}

/// A 3D sound that is playing: it is moved with its emitter and heard from the listener each
/// frame. A headless run has no player, but the voice still holds its place in its pool.
struct Voice {
    player: Option<Player>,
    control: Arc<VoiceControl>,
    at: [f32; 3],
    follow: Option<Follow>,
    class: Class,
    vol: Volume,
    /// The volume it was asked at
    gain: f32,
    /// Where it was a frame ago, for its Doppler shift
    was: [f32; 3],
    pitched: bool,
    /// Its place in the pools: none for a voice whose priority is not known
    priority: Option<u8>,
    /// When it is let go: its length and a tenth of a second after it started
    ends_at: std::time::Instant,
    /// Its file, and whether a log has said how the level mixes it yet (`RR_SOUND_LOG`)
    name: String,
    logged: bool,
    /// Who or what made it, whether it is gun-fire or a step, when it started and how far off then
    by: String,
    periodic: bool,
    began: std::time::Instant,
    distance: f32,
    /// A loop held by its owner (an animated object's door, a man's gun): it plays until told to
    /// stop, wherever the listener is
    looped: Option<LoopKey>,
    /// The room (a number) it spreads from, when it carries its own (a thrown grenade's blast)
    room: Option<u32>,
    /// The grenade whose bounce it is (`play_bounce`)
    bounce: Option<u32>,
    /// The one hit sound (`play_hit`)
    hit: bool,
    /// A gun's own sound (`Sound::weapon`)
    weapon: bool,
}

/// What a placed sound of the mission is said to be made by
fn placed_maker(key: usize) -> String {
    format!("sound {key}")
}

/// Whose a held loop is: an animated object's, by its number, or the gun of the man in a slot
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopKey {
    Object(usize),
    Gun(usize),
    /// A vehicle's loop, with the bits of the two ends of its range
    Vehicle(usize, u32, u32),
    /// A smoke column's
    Smoke(usize),
    /// A mission's placed sound, with the bits of the two ends of its range
    Placed(usize, u32, u32),
}

impl Voice {
    fn alive(&self, now: std::time::Instant) -> bool {
        now < self.ends_at && self.player.as_ref().is_none_or(|p| !p.empty())
    }
}

/// A sound that started, stopped or was refused, for the session log and the dump
#[derive(Clone, Debug, PartialEq)]
pub struct SoundNote {
    pub name: String,
    /// Who or what made it (`game` when the caller did not say)
    pub by: String,
    /// `start`, `stop` or `refused`
    pub state: &'static str,
    /// Why it was refused or stopped: `sound off`, `out of reach`, `no free voice`, `file missing`, `voice taken`
    pub why: Option<&'static str>,
    pub distance: f32,
    pub looped: bool,
    /// Gun-fire and footsteps
    pub periodic: bool,
}

impl SoundNote {
    /// As the tally takes it
    pub fn note(&self) -> crate::tally::Note {
        // A far walker's steps and a far man's shots are many and say little: one line for them all
        let far = self.periodic && self.why == Some("out of reach");
        let (name, by) = if far { ("out of reach gunfire and footsteps", "*") } else { (self.name.as_str(), self.by.as_str()) };
        let why = self.why.map_or_else(String::new, |w| format!("\"why\":{},", crate::tally::quote(w)));
        crate::tally::Note {
            event: "sound",
            name: name.to_string(),
            by: by.to_string(),
            what: format!("{} {}", self.state, self.why.unwrap_or("")),
            fields: format!("\"state\":\"{}\",{why}\"distance\":{:.0},\"loop\":{}", self.state, self.distance, self.looped),
            periodic: self.periodic,
            // A loop's stop had its start counted; MASTER off is the player's own choice
            counts: self.state != "stop" && self.why != Some("sound off"),
        }
    }
}

/// Who made a sound the sim asked for (`p<slot>`, `n<character>`, or the `world`), and whether it
/// is gun-fire's: its maker is among the men who `fired` in the same events (the bullet's impact,
/// the grunt of the man it hit, the pane it broke)
pub fn maker(by: Option<crate::sim::SoundBy>, fired: &[crate::sim::SoundBy]) -> (String, bool) {
    let name = match by {
        Some(crate::sim::SoundBy::Player(s)) => format!("p{s}"),
        Some(crate::sim::SoundBy::Npc(i)) => format!("n{i}"),
        None => "world".to_string(),
    };
    (name, by.is_some_and(|b| fired.contains(&b)))
}

/// How long a dump looks back over the sounds that started, in seconds
pub const RECENT_SECONDS: f32 = 10.0;
/// The most sounds a dump's list keeps
pub const RECENT_HELD: usize = 200;
/// Notes kept when nobody takes them (the menus have no session log)
pub const NOTES_HELD: usize = 1024;

/// Who asked for the sound now being started, and whether it is gun-fire or a step
struct Asked {
    name: String,
    by: String,
    periodic: bool,
}

/// A sound with no voice of its own here that still plays: a one-shot with no place, or a loop
/// whose player the caller holds
struct Loose {
    class: Class,
    name: String,
    by: String,
    looped: bool,
    began: std::time::Instant,
    ends: Option<std::time::Instant>,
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
    /// The SOUND page's test sounds playing, by row
    tests: [Option<Player>; 6],
    cache: HashMap<String, Option<Clip>>,
    /// Scales everything, 0.0..=1.0
    pub master: f32,
    /// The SOUND page's switches and sliders
    pub levels: Levels,
    /// Ours, off unless set
    pub extras: Extras,
    /// Say each sound as it starts (`RR_SOUND_LOG`, or `RR_SOUND_NULL`): its file, its volume
    /// and where it is, for whoever cannot listen
    pub log: bool,
    /// How many sounds have started
    pub started: u64,
    /// The 3D sounds playing
    voices: Vec<Voice>,
    /// The loops (by key) that found the pool full when they were asked for
    loops_dropped: Vec<LoopKey>,
    /// How many 3D voices each of the two pools has (see `pool_size`)
    pool: usize,
    /// The channel count and sample rate of the bus the 3D voices and the room's reverb play on
    bus_format: (rodio::ChannelCount, rodio::SampleRate),
    last_update: Option<(std::time::Instant, [f32; 3])>,
    /// What 3D sounds add to for the room's reverb, and what tells the reverb its room
    sends: Arc<SendBus>,
    control: Arc<ReverbControl>,
    presets: Presets,
    /// The environment of the room the listener is in, by its number, as last set
    room: Option<usize>,
    /// The reverb's environment now (none: off)
    reverb: Option<Room>,
    /// The ears' responses 3D sounds are heard through with 3D headphone sound, at the bus's rate
    /// (none: no data set in `hrtf::DIR`, and 3D sounds are panned)
    hrtf: Option<Arc<HrtfSet>>,
    /// 3D HEADPHONE SOUND (the `sound_hrtf` setting): whether 3D sounds that start are heard
    /// through `hrtf` (when there is one) or panned between the ears
    pub hrtf_on: bool,
    /// How far below ear level, in degrees, a 3D sound's direction is taken for the ears'
    /// responses (the `hrtf_low_angle` setting; see `hrtf_direction`)
    pub hrtf_low_angle: f32,
    /// How many sounds were brought to the bus's rate on the game's thread, as they were asked
    /// for (not by `prepare`)
    pub conversions: u64,
    /// The speeds `load_at_speed` would not take, said once each
    refused_speeds: std::collections::HashSet<u32>,
    /// See `add_files`
    files: HashMap<String, PathBuf>,
    /// The threads that make sounds ready (`stream`); none: a sound is made ready as it is asked for
    loader: Option<Loader>,
    /// The headers of `files`' wavs, read as they are added
    file_heads: HashMap<String, Head>,
    /// Who makes the next sound, and whether it is gun-fire's (`from`, `gunfire`)
    next_by: Option<String>,
    next_gunfire: bool,
    /// The next 3D sound is a gun's own (`weapon`)
    next_weapon: bool,
    /// What the session log has not yet taken
    notes: Vec<SoundNote>,
    /// The starts of the last seconds, and what plays with no voice here, for a dump
    recent: std::collections::VecDeque<(std::time::Instant, SoundNote)>,
    loose: Vec<Loose>,
    /// The ticks of the hits silenced since the hit sound last started
    /// The sim time at which the hit sound that plays ends
    hit_ends: f32,
    hit_clock: f32,
    /// The ringing in the ears, while there is any (`ringing_at`)
    ringing: Option<Player>,
}

/// The sound of a proximity mine set, and how near it is full and how far it is heard
pub const MINE_SOUND: &str = "C_pmine.wav";
pub const MINE_SOUND_RANGE: (f32, f32) = (10.0, 1000.0);

impl Sound {
    /// Open the default output device; `None` (with a message) when there is none. With
    /// `RR_SOUND_NULL` set there is no device and every sound is only loaded and logged, which
    /// is how a run that cannot be listened to proves what it would play.
    pub fn open(dir: impl Into<PathBuf>) -> Option<Sound> {
        let null = std::env::var_os("RR_SOUND_NULL").is_some();
        let log = null || std::env::var_os("RR_SOUND_LOG").is_some();
        Sound::open_as(dir.into(), null, log)
    }

    /// `open` for a search path of its own: every `soundvol.txt` it holds counts
    pub fn open_on(dp: &crate::datapath::DataPath) -> Option<Sound> {
        let mut sound = Sound::open(dp.root.join("data/sound"))?;
        sound.volumes = parse_volumes(&volumes_text(crate::gamedata::read_every_from(&dp.roots, "data/sound/soundvol.txt")));
        Some(sound)
    }

    /// `open`, told whether to have no device (`null`) and whether to say what it starts
    fn open_as(dir: PathBuf, null: bool, log: bool) -> Option<Sound> {
        let volumes = parse_volumes(&volumes_text(crate::gamedata::read_every(dir.join("soundvol.txt"))));
        let cutoff = Arc::new(AtomicU32::new(CLEAR_CUTOFF.to_bits()));
        let presets = Presets::load(&crate::portable::addon(crate::eax::PRESETS_FILE));
        let sends = Arc::new(SendBus::default());
        let control = Arc::new(ReverbControl::new());
        let make = |device, bus, cutoff, bus_format: (rodio::ChannelCount, rodio::SampleRate)| Sound {
            tests: Default::default(), device, bus, cutoff, dir: dir.clone(), volumes: volumes.clone(), cache: HashMap::new(), master: 1.0, levels: Levels::default(),
            extras: Extras::default(), log, started: 0, voices: Vec::new(), loops_dropped: Vec::new(), last_update: None, sends: sends.clone(), control: control.clone(),
            presets: presets.clone(), room: None, reverb: None, pool: pool_size(false), bus_format,
            hrtf: load_hrtf(&crate::portable::addon(crate::hrtf::DIR), bus_format.1.get(), log), hrtf_on: true, hrtf_low_angle: HRTF_LOW_ANGLE, conversions: 0, refused_speeds: Default::default(),
            files: Default::default(), loader: None, file_heads: Default::default(), next_by: None, next_gunfire: false, next_weapon: false, notes: Vec::new(), recent: Default::default(), loose: Vec::new(), hit_clock: 0.0, hit_ends: 0.0, ringing: None,
        };
        if null {
            let two = std::num::NonZero::new(2u16).unwrap();
            let rate = std::num::NonZero::new(44100u32).unwrap();
            let (bus, mixed) = rodio::mixer::mixer(two, rate);
            // Nothing reads it, and nothing may end it
            std::mem::forget(mixed);
            return Some(make(None, bus, cutoff, (two, rate)));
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
        // The room's reverb is a source on the bus (it takes what the 3D sounds send)
        bus.add(ReverbSource::new(device.config().sample_rate(), sends.clone(), control.clone()));
        let to_device = Player::connect_new(device.mixer());
        to_device.append(DullEars::new(mixed, cutoff.clone()));
        to_device.detach();
        let format = (device.config().channel_count(), device.config().sample_rate());
        Some(make(Some(device), bus, cutoff, format))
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

    /// Says who makes the next sound asked for
    pub fn from(&mut self, by: impl Into<String>) -> &mut Sound {
        self.next_by = Some(by.into());
        self
    }

    /// The next 3D sound is a gun's own, whatever its class: it is heard as gun-fire (`gunfire_playing`)
    pub fn weapon(&mut self) -> &mut Sound {
        self.next_weapon = true;
        self
    }

    /// Says the next sound asked for is gun-fire's doing
    pub fn gunfire(&mut self) -> &mut Sound {
        self.next_gunfire = true;
        self
    }

    /// What started, stopped and was refused since the last call
    pub fn take_notes(&mut self) -> Vec<SoundNote> {
        std::mem::take(&mut self.notes)
    }

    /// A loop whose player the caller held has been let go
    pub fn stopped(&mut self, name: &str, by: &str) {
        let Some(i) = self.loose.iter().position(|l| l.looped && l.name == name && l.by == by) else { return };
        self.loose.remove(i);
        self.noted(&Asked { name: name.to_string(), by: by.to_string(), periodic: false }, "stop", None, 0.0, true);
    }

    /// For a dump: the voices playing now and the sound starts of the last seconds
    pub fn dump_lines(&self) -> Vec<String> {
        let now = std::time::Instant::now();
        let looped = |l: bool| if l { ", loop" } else { "" };
        let ago = |began: std::time::Instant| now.duration_since(began).as_secs_f32();
        let ear = self.last_update.map(|(_, pos)| pos);
        let mut out = Vec::new();
        for v in self.voices.iter().filter(|v| v.alive(now)) {
            let d = ear.map_or(v.distance, |ear| distance(v.at, ear));
            out.push(format!("playing: {} by {}{}, {:.1} s, {d:.0} away", v.name, v.by, looped(v.looped.is_some()), ago(v.began)));
        }
        for l in self.loose.iter().filter(|l| l.ends.is_none_or(|e| now < e)) {
            out.push(format!("playing: {} by {}{}, {:.1} s", l.name, l.by, looped(l.looped), ago(l.began)));
        }
        for (at, n) in self.recent.iter().filter(|(at, _)| ago(*at) <= RECENT_SECONDS) {
            out.push(format!("started {:.1} s ago: {} by {}, {:.0} away{}", ago(*at), n.name, n.by, n.distance, looped(n.looped)));
        }
        out
    }

    /// Takes what was said of the next sound (`from`, `gunfire`)
    fn asked(&mut self, name: &str, class: Class) -> Asked {
        let gunfire = std::mem::take(&mut self.next_gunfire);
        Asked { name: name.to_string(), by: self.next_by.take().unwrap_or_else(|| "game".to_string()), periodic: gunfire || matches!(class, Class::Gunshot | Class::Footstep) }
    }

    fn noted(&mut self, a: &Asked, state: &'static str, why: Option<&'static str>, distance: f32, looped: bool) {
        let note = SoundNote { name: a.name.clone(), by: a.by.clone(), state, why, distance, looped, periodic: a.periodic };
        if state == "start" {
            let now = std::time::Instant::now();
            while self.recent.len() >= RECENT_HELD || self.recent.front().is_some_and(|(at, _)| now.duration_since(*at).as_secs_f32() > RECENT_SECONDS) {
                self.recent.pop_front();
            }
            self.recent.push_back((now, note.clone()));
        }
        if self.notes.len() < NOTES_HELD {
            self.notes.push(note);
        }
    }

    fn refused(&mut self, a: &Asked, why: &'static str, distance: f32, looped: bool) {
        self.noted(a, "refused", Some(why), distance, looped);
    }

    /// A voice that is being taken or let go: a loop says it stopped
    fn let_go(&mut self, i: usize, why: Option<&'static str>) {
        let v = self.voices.remove(i);
        if v.looped.is_some() {
            self.noted(&Asked { name: v.name, by: v.by, periodic: v.periodic }, "stop", why, 0.0, true);
        }
    }

    /// Files that are elsewhere than the sound folder, by the name they are asked for by: a later game's door sounds
    pub fn add_files(&mut self, files: impl IntoIterator<Item = (String, PathBuf)>) {
        for (name, path) in files {
            let name = name.to_ascii_lowercase();
            if self.loader.is_some() {
                if let Some(head) = crate::sound_ready::read_head(&path) {
                    self.file_heads.insert(name.clone(), head);
                }
            }
            self.files.insert(name, path);
        }
    }

    /// From now on no sound is read, decoded or converted on this thread as it is asked for: the sound folder is
    /// listed and its files' headers read on a thread of their own, and a sound not yet ready is made ready on
    /// others, its voice silent until it is (the game's, while a mission plays)
    pub fn stream(&mut self) {
        if self.loader.is_none() {
            self.loader = Some(Loader::start(self.dir.clone()));
        }
    }

    /// Where `name` is and what its header says, by the listing (`stream`)
    fn head_of(&self, name: &str) -> Option<(PathBuf, Head)> {
        let loader = self.loader.as_ref()?;
        let lower = name.to_ascii_lowercase();
        if let Some(path) = self.files.get(&lower) {
            return self.file_heads.get(&lower).map(|h| (path.clone(), *h));
        }
        let listing = loader.listing();
        let head = std::cell::Cell::new(None);
        let path = crate::langpath::find_with(name, |r| {
            listing.get(&crate::sound_ready::listing_key(r)).map(|(p, h)| {
                head.set(Some(*h));
                p.clone()
            })
        })?;
        Some((path, head.get()?))
    }

    /// `name` at the bus's rate, played at `speed` times its own, round its join when `looped`: on the loader's
    /// threads when there are some, else made here
    fn make_clip(&mut self, name: &str, looped: bool, speed: f32) -> Option<Clip> {
        let rate = self.bus_format.1;
        if let Some((path, head)) = self.head_of(name) {
            let clip = Clip::pending(head.channels, rate, crate::sound_ready::frames_at_speed(head, rate, speed, looped));
            if let Some(loader) = self.loader.as_ref() {
                loader.make(path, speed, looped, clip.clone());
                return Some(clip);
            }
        }
        // No listing, or a file it has no header of
        let raw = self.raw(name)?;
        if raw.sample_rate() != rate || speed != 1.0 {
            self.conversions += 1;
        }
        let channels = raw.channels();
        Some(Clip::from(SamplesBuffer::new(channels, rate, crate::sound_ready::convert(raw, rate, speed, looped))))
    }

    /// The file `name` as it is (at its own rate)
    fn raw(&self, name: &str) -> Option<SamplesBuffer> {
        if let Some(path) = self.files.get(&name.to_ascii_lowercase()) {
            return load_wav(path);
        }
        crate::langpath::find_with(name, |r| crate::util::find_path(&self.dir, r)).and_then(|p| load_wav(&p))
    }

    /// The cache's key for `name` played once (`looped` false) or over and over
    fn key(name: &str, looped: bool) -> String {
        format!("{}:{}{}", crate::gamedata::language(), name.to_ascii_lowercase(), if looped { "#loop" } else { "" })
    }

    /// `name` at the bus's rate, played once (`looped` false) or over and over, made now unless it
    /// was ready (`prepare`) or is left to the loader's threads (`stream`)
    fn load_as(&mut self, name: &str, looped: bool) -> Option<Clip> {
        let key = Sound::key(name, looped);
        if !self.cache.contains_key(&key) {
            let buf = self.make_clip(name, looped, 1.0);
            if buf.is_none() {
                eprintln!("sound {name}: could not load");
                // A server can name any number of files that are not there
                if self.cache.values().filter(|b| b.is_none()).count() >= MISSING_KEPT {
                    self.cache.retain(|_, b| b.is_some());
                }
            }
            self.cache.insert(key.clone(), buf);
        }
        self.cache[&key].clone()
    }

    fn load(&mut self, name: &str) -> Option<Clip> {
        self.load_as(name, false)
    }

    /// `load` for a sound played over and over: its end runs on into its start, and it is kept
    /// apart from the one-shot
    fn load_loop(&mut self, name: &str) -> Option<Clip> {
        self.load_as(name, true)
    }

    /// Make the sounds `sounds` names ready at the bus's rate, each with whether it loops, so that
    /// playing them later converts nothing on the game's thread. Called while a level loads; the
    /// conversions share out over the machine's cores.
    pub fn prepare(&mut self, sounds: &[(String, bool)]) {
        let rate = self.bus_format.1;
        let mut todo: Vec<(String, bool, SamplesBuffer)> = Vec::new();
        for (name, looped) in sounds {
            let key = Sound::key(name, *looped);
            if self.cache.contains_key(&key) || todo.iter().any(|(n, l, _)| Sound::key(n, *l) == key) {
                continue;
            }
            match self.raw(name) {
                Some(b) => todo.push((name.clone(), *looped, b)),
                None => {
                    eprintln!("sound {name}: could not load");
                    self.cache.insert(key, None);
                }
            }
        }
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, todo.len().max(1));
        let done: Vec<(String, bool, SamplesBuffer)> = std::thread::scope(|scope| {
            let shares: Vec<_> = (0..workers).map(|w| {
                let mine: Vec<&(String, bool, SamplesBuffer)> = todo.iter().skip(w).step_by(workers).collect();
                scope.spawn(move || mine.into_iter().map(|(n, l, b)| (n.clone(), *l, if *l { at_rate_loop(b.clone(), rate) } else { at_rate(b.clone(), rate) })).collect::<Vec<_>>())
            }).collect();
            shares.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        for (name, looped, buf) in done {
            self.cache.insert(Sound::key(&name, looped), Some(buf.into()));
        }
    }

    /// `load`, played at `speed` times its own rate: as long as that makes it and at that pitch,
    /// still at the bus's rate. The file is converted once, straight from its own rate as if it
    /// were `speed` times faster. A speed outside `SPEED_RANGE` is not taken: the sound plays at
    /// its own rate, and says so once.
    fn load_at_speed(&mut self, name: &str, speed: f32) -> Option<Clip> {
        if (speed - 1.0).abs() < 1e-6 {
            return self.load(name);
        }
        if !(speed.is_finite() && (SPEED_RANGE.0..=SPEED_RANGE.1).contains(&speed)) {
            if self.refused_speeds.insert(speed.to_bits()) {
                println!("sound: {name} asked at {speed} times its rate, outside {} to {}: played at its own rate", SPEED_RANGE.0, SPEED_RANGE.1);
            }
            return self.load(name);
        }
        let key = format!("{}@{:08x}", Sound::key(name, false), speed.to_bits());
        if let Some(b) = self.cache.get(&key) {
            return b.clone();
        }
        let out = Some(self.make_clip(name, false, speed)?);
        self.cache.insert(key, out.clone());
        out
    }

    /// How long a sound plays, in seconds (a second when it cannot be loaded)
    pub fn duration(&mut self, name: &str) -> f32 {
        self.length(name).unwrap_or(1.0)
    }

    /// How long a sound plays, in seconds; none when the game has no such file
    pub fn length(&mut self, name: &str) -> Option<f32> {
        // With a listing the header says it, and nothing is loaded for the asking
        if let Some((_, head)) = self.head_of(name) {
            let rate = self.bus_format.1;
            return Some(crate::sound_ready::frames_at_speed(head, rate, 1.0, false) as f32 / rate.get() as f32);
        }
        self.load(name).map(|c| c.seconds())
    }

    /// How stunned the ears are, 0.0..=1.0: everything heard is duller as it rises
    pub fn set_muffle(&mut self, stunned: f32) {
        let hz = if stunned < 0.01 { CLEAR_CUTOFF } else { muffled_to(stunned) };
        self.cutoff.store(hz.to_bits(), Ordering::Relaxed);
    }

    fn volume(&self, name: &str) -> Volume {
        self.volumes.get(&name.to_ascii_lowercase()).copied().unwrap_or(Volume::UNLISTED)
    }

    /// The `soundvol.txt` entry a sound of `class` is played by. A gunshot with no entry is played
    /// at the class's volume with the range 1000 to 10000; any other sound with none has no range.
    fn volume_in(&self, class: Class, name: &str) -> Volume {
        self.volume_for(class, name, false)
    }

    /// As `volume_in`, for a sound that is `speech` or not: speech with no entry takes the
    /// speech emitter's range (300 to 3000), a listed one keeps its line
    fn volume_for(&self, class: Class, name: &str, speech: bool) -> Volume {
        let vol = match self.volumes.get(&name.to_ascii_lowercase()) {
            Some(v) => *v,
            None if class == Class::Gunshot => Volume::GUNSHOT_UNLISTED,
            None if speech => Volume::SPEECH_UNLISTED,
            None => Volume::UNLISTED,
        };
        // A mine set is heard over a range of its own, whatever its line says
        if name.eq_ignore_ascii_case(MINE_SOUND) {
            let (min, max) = MINE_SOUND_RANGE;
            return Volume { min, max, ..vol };
        }
        vol
    }

    /// With MASTER off nothing new is started
    fn muted(&self) -> bool {
        !self.levels.master.on
    }

    /// The volume a sound is played at (before its distance): the SOUND page's rows, the
    /// sound's `soundvol.txt` volume and the volume it was asked at, multiplied and then put
    /// through the volume curve, and the master scale after it
    fn played_at(&self, class: Class, vol: Volume, gain: f32) -> f32 {
        volume_gain(self.levels.of(class) * vol.gain * gain * 100.0) * self.master
    }

    /// The volume to give a player for `name` at `gain`: soundvol.txt and master applied
    pub fn output_volume(&self, name: &str, gain: f32) -> f32 {
        self.output_volume_as(Class::Ambient, name, gain)
    }

    /// As `output_volume`, for a sound of `class`
    pub fn output_volume_as(&self, class: Class, name: &str, gain: f32) -> f32 {
        self.played_at(class, self.volume_in(class, name), gain)
    }

    /// Play a sound file found elsewhere (the shell finds its sounds through the mods' data path),
    /// with no position; `soundvol.txt` is asked by its file name
    pub fn play_path(&mut self, path: &Path, gain: f32) {
        let asked = self.asked(&path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string()), Class::Interface);
        let key = path.to_string_lossy().to_string();
        if !self.cache.contains_key(&key) {
            let rate = self.bus_format.1;
            let buf = load_wav(path).map(|b| at_rate(b, rate));
            if buf.is_none() {
                eprintln!("sound {}: could not load", path.display());
            }
            self.cache.insert(key.clone(), buf.map(Clip::from));
        }
        let Some(buf) = self.cache[&key].clone() else { return self.refused(&asked, "file missing", 0.0, false) };
        if self.muted() {
            return self.refused(&asked, "sound off", 0.0, false);
        }
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        let volume = self.output_volume_as(Class::Interface, &name, gain);
        self.note_start(&name, volume, None);
        self.started_loose(Class::Interface, asked, &buf);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf);
        player.detach();
    }

    /// The test sound of a SOUND page row (`test_sound`) at `level` (0..1): started unless the row's is still
    /// playing, which only takes the new volume
    pub fn play_test(&mut self, row: usize, path: &Path, level: f32) {
        let volume = volume_gain(level * 100.0) * self.master;
        if let Some(p) = self.tests.get(row).and_then(Option::as_ref).filter(|p| !p.empty()) {
            return p.set_volume(volume);
        }
        let Some(buf) = load_wav(path).map(|b| Clip::from(at_rate(b, self.bus_format.1))) else {
            return eprintln!("sound {}: could not load", path.display());
        };
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().to_string());
        self.note_start(&name, volume, None);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf);
        if let Some(slot) = self.tests.get_mut(row) {
            *slot = Some(player);
        }
    }

    /// A one-shot with no place has started
    fn started_loose(&mut self, class: Class, a: Asked, buf: &Clip) {
        self.noted(&a, "start", None, 0.0, false);
        let now = std::time::Instant::now();
        self.loose.retain(|l| l.ends.is_none_or(|e| now < e));
        let length = buf.total_duration().unwrap_or_default();
        self.loose.push(Loose { class, name: a.name, by: a.by, looped: false, began: now, ends: Some(now + length) });
    }

    /// Play a sound with no position (weapon, interface), `gain` scaling soundvol.txt
    pub fn play(&mut self, name: &str, gain: f32) {
        self.play_as(Class::Ambient, name, gain);
    }

    /// As `play`, for a sound of `class`
    pub fn play_as(&mut self, class: Class, name: &str, gain: f32) {
        self.play_as_at_rate(class, name, gain, 1.0);
    }

    /// As `play_as`, played at `rate` times its own sample rate: the player's speed, which
    /// changes both the pitch and the length, as a buffer's frequency does (a radio line at its
    /// speaker's pitch)
    pub fn play_as_at_rate(&mut self, class: Class, name: &str, gain: f32, rate: f32) {
        let asked = self.asked(name, class);
        if self.muted() {
            return self.refused(&asked, "sound off", 0.0, false);
        }
        let Some(buf) = self.load_at_speed(name, rate) else { return self.refused(&asked, "file missing", 0.0, false) };
        let volume = self.output_volume_as(class, name, gain);
        self.note_start(name, volume, None);
        self.started_loose(class, asked, &buf);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf);
        player.detach();
    }

    /// Play a sound of `class` with no position but a pan, in hundredths of a decibel as
    /// DirectSound's: above 0 the left ear's channel is turned down by that much, below 0 the
    /// right's (the room's spot sounds)
    pub fn play_panned(&mut self, class: Class, name: &str, gain: f32, pan: i32) {
        let asked = self.asked(name, class);
        if self.muted() {
            return self.refused(&asked, "sound off", 0.0, false);
        }
        let Some(buf) = self.load(name) else { return self.refused(&asked, "file missing", 0.0, false) };
        let volume = self.output_volume_as(class, name, gain);
        self.note_start(name, volume, None);
        self.started_loose(class, asked, &buf);
        if self.log {
            println!("sound: {name} pan={pan}");
        }
        let (l, r) = pan_db_gains(pan);
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(panned(buf, l, r));
        player.detach();
    }

    /// Play a sound at `at` (map space), panned between the ears and faded by its distance from
    /// the listener over the range `soundvol.txt` gives it (see `distance_gain`)
    pub fn play_at(&mut self, name: &str, at: [f32; 3], listener: Listener, gain: f32) {
        self.play_3d(Class::Ambient, name, at, None, listener, gain);
    }

    /// `play_at` for a bounce of the grenade numbered `flight`: not started while the sound of its last one still plays
    pub fn play_bounce(&mut self, flight: u32, name: &str, at: [f32; 3], listener: Listener, gain: f32) {
        let now = std::time::Instant::now();
        if flight != 0 && self.voices.iter().any(|v| v.bounce == Some(flight) && v.alive(now)) {
            return;
        }
        let before = self.started;
        self.play_at_priority(name, at, listener, gain, BOUNCE_PRIORITY);
        if self.started != before {
            if let Some(v) = self.voices.last_mut() {
                v.bounce = Some(flight);
            }
        }
    }

    /// `play_at` for a character's voice: with no `soundvol.txt` line it is heard over the
    /// speech emitter's range, 300 to 3000 units
    pub fn play_speech_at(&mut self, name: &str, at: [f32; 3], listener: Listener, gain: f32) {
        self.play_3d_as(Class::Ambient, name, at, None, listener, gain, true, None, None);
    }

    /// A 3D sound of `class` at `at`, which follows `follow` while it plays when it has one. It
    /// is a live voice: each frame (`update_voices`) its gains and pan are worked out again from
    /// where it and the listener are. A sound out of its range as it starts does not start. A
    /// gun-fire sound has a priority and a place in one of two pools of voices: when the pool is
    /// full the request takes the place of a looping voice of lower priority, or is dropped.
    pub fn play_3d(&mut self, class: Class, name: &str, at: [f32; 3], follow: Option<Follow>, listener: Listener, gain: f32) {
        self.play_3d_as(class, name, at, follow, listener, gain, false, None, None);
    }

    /// `play_at` for a sound with a priority of its own (a door's, `DOOR_PRIORITY`): it has a
    /// place in one of the two pools of voices, as gun-fire has
    pub fn play_at_priority(&mut self, name: &str, at: [f32; 3], listener: Listener, gain: f32, priority: u8) {
        self.play_3d_as(Class::Ambient, name, at, None, listener, gain, false, Some(priority), None);
    }

    /// `play_at` for a sound that spreads from a room of its own (`room`, a room number: a thrown
    /// grenade's blast, from the grenade's room) rather than from the room it is found in
    pub fn play_at_in_room(&mut self, name: &str, at: [f32; 3], room: Option<u32>, listener: Listener, gain: f32) {
        self.play_3d_as(Class::Ambient, name, at, None, listener, gain, false, None, room);
    }

    /// `play_3d` for a character's voice (see `play_speech_at`)
    pub fn play_speech_3d(&mut self, class: Class, name: &str, at: [f32; 3], follow: Option<Follow>, listener: Listener, gain: f32) {
        self.play_3d_as(class, name, at, follow, listener, gain, true, None, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn play_3d_as(&mut self, class: Class, name: &str, at: [f32; 3], follow: Option<Follow>, listener: Listener, gain: f32, speech: bool, asked: Option<u8>, own_room: Option<u32>) {
        let vol = self.volume_for(class, name, speech);
        self.play_3d_at(class, name, at, follow, listener, gain, vol, asked, own_room);
    }

    /// A one-shot at volume and range `vol`, whatever `soundvol.txt` has for its file
    fn play_3d_vol(&mut self, class: Class, name: &str, at: [f32; 3], listener: Listener, vol: Volume) {
        self.play_3d_at(class, name, at, None, listener, 1.0, vol, None, None);
    }

    fn play_3d_at(&mut self, class: Class, name: &str, at: [f32; 3], follow: Option<Follow>, listener: Listener, gain: f32, vol: Volume, asked: Option<u8>, own_room: Option<u32>) {
        let who = self.asked(name, class);
        let weapon = std::mem::take(&mut self.next_weapon);
        let room = self.reverb;
        let base = self.played_at(class, vol, gain);
        let d = distance(at, listener.pos);
        if self.muted() {
            return self.refused(&who, "sound off", d, false);
        }
        let direct = if self.extras.soft_edge { soft_distance_gain(d, vol.min, vol.max) } else { distance_gain(d, vol.min, vol.max) };
        if direct <= 0.0 {
            return self.refused(&who, "out of reach", d, false);
        }
        let Some(buf) = self.load(name) else { return self.refused(&who, "file missing", d, false) };
        let now = std::time::Instant::now();
        let priority = asked.or((class == Class::Gunshot).then_some(GUN_PRIORITY));
        self.voices.retain(|v| v.alive(now));
        if let Some(p) = priority {
            let held: Vec<Option<u8>> = self.voices.iter().map(|v| v.priority).collect();
            match admission(&held, self.pool, p) {
                Admission::Start => {}
                Admission::Steal(v) => self.let_go(v, Some("voice taken")),
                Admission::Drop => {
                    if self.log {
                        println!("sound: {name} dropped, the pool of {} voices is full", self.pool);
                    }
                    return self.refused(&who, "no free voice", d, false);
                }
            }
        }
        self.note_start(name, base * direct, Some((at, d)));
        self.noted(&who, "start", None, d, false);
        let length = buf.total_duration().map_or(0.0, |t| t.as_secs_f32());
        let control = Arc::new(VoiceControl::new());
        control.set(mix_of(listener, at, base, vol.min, vol.max, self.extras.soft_edge, room, Render::NEUTRAL));
        let aim = self.hrtf_aim(listener, at);
        control.set_aim(aim);
        // A headless run has no one to hear it, but the voice holds its place all the same
        let player = self.device.is_some().then(|| {
            let binaural = self.hrtf.as_ref().filter(|_| self.hrtf_on).map(|set| Binaural::new(set.clone(), aim.0, aim.1));
            let player = Player::connect_new(&self.bus);
            player.append(spatial_voice(buf, control.clone(), self.sends.clone(), self.bus_format, binaural));
            player
        });
        let ends_at = now + std::time::Duration::from_secs_f32(length + 0.1);
        self.voices.push(Voice { player, control, at, follow, class, vol, gain, was: at, pitched: false, priority, ends_at, name: name.to_string(), logged: false, by: who.by, periodic: who.periodic, began: now, distance: d, looped: None, room: own_room, bounce: None, hit: false, weapon });
    }

    /// Hold, or stop holding, the 3D loop of key `key` (an animated object): `on` with the sound
    /// `name` at `at` plays it over and over until it is let go, moving it to `at` each time it is
    /// said again; not `on` stops it. Unlike a one-shot it starts whatever the distance, and is
    /// heard over the range `soundvol.txt` gives it, else 100 to 1200 units. It has a priority
    /// of its own (`LOOP_PRIORITY`) in the pools; one the pool had no room for is not asked again
    /// until it has been stopped.
    pub fn hold_loop(&mut self, key: usize, name: &str, at: [f32; 3], on: bool, listener: Listener) {
        self.hold(LoopKey::Object(key), name, at, on, listener);
    }

    /// A mission's placed sound `key`, played once: heard over `range` at volume 100
    pub fn play_placed(&mut self, key: usize, name: &str, at: [f32; 3], range: (f32, f32), listener: Listener) {
        self.next_by = Some(placed_maker(key));
        let vol = Volume { gain: 1.0, min: range.0, max: range.1 };
        self.play_3d_vol(Class::Ambient, name, at, listener, vol);
    }

    /// Stops what `play_placed` of `key` started
    pub fn stop_placed(&mut self, key: usize) {
        let by = placed_maker(key);
        while let Some(i) = self.voices.iter().position(|v| v.by == by) {
            self.voices.remove(i);
        }
    }

    /// Hold, or stop holding, the loop of a mission's placed sound `key`, heard over `range` at volume 100
    pub fn hold_placed_loop(&mut self, key: usize, name: &str, at: [f32; 3], range: (f32, f32), on: bool, listener: Listener) {
        self.hold(LoopKey::Placed(key, range.0.to_bits(), range.1.to_bits()), name, at, on, listener);
    }

    /// Hold, or stop holding, the loop of a smoke column of key `key`, heard over 100 to 500 units
    pub fn hold_smoke_loop(&mut self, key: usize, name: &str, at: [f32; 3], on: bool, listener: Listener) {
        self.hold(LoopKey::Smoke(key), name, at, on, listener);
    }

    /// Hold, or stop holding, the full-auto loop of the gun of the man in `slot`, as `hold_loop`
    /// does an object's: gun-fire, at gun-fire's priority (`GUN_PRIORITY`), heard over the range
    /// a gunshot is, and moving with the man while it plays
    /// Hold, or stop holding, a vehicle's loop of key `key` (its running sound or its horn), heard over `range`
    pub fn hold_vehicle_loop(&mut self, key: usize, name: &str, at: [f32; 3], on: bool, range: (f32, f32), listener: Listener) {
        self.hold(LoopKey::Vehicle(key, range.0.to_bits(), range.1.to_bits()), name, at, on, listener);
    }

    pub fn hold_gun_loop(&mut self, slot: usize, name: &str, at: [f32; 3], on: bool, listener: Listener) {
        self.hold(LoopKey::Gun(slot), name, at, on, listener);
    }

    fn hold(&mut self, key: LoopKey, name: &str, at: [f32; 3], on: bool, listener: Listener) {
        let held = self.voices.iter().position(|v| v.looped == Some(key));
        // What the caller said of it is used up here, whether or not anything starts
        let by = self.next_by.take();
        self.next_gunfire = false;
        match (held, on) {
            (Some(i), false) => self.let_go(i, None),
            (None, false) => {
                self.loops_dropped.retain(|k| *k != key);
            }
            (Some(i), true) => self.voices[i].at = at,
            (None, true) if self.loops_dropped.contains(&key) || self.muted() => {}
            (None, true) => {
                self.next_by = by;
                self.start_loop(key, name, at, listener)
            }
        }
    }

    fn start_loop(&mut self, key: LoopKey, name: &str, at: [f32; 3], listener: Listener) {
        let (class, priority, follow) = match key {
            LoopKey::Object(_) | LoopKey::Vehicle(..) | LoopKey::Smoke(_) | LoopKey::Placed(..) => (Class::Ambient, LOOP_PRIORITY, None),
            LoopKey::Gun(slot) => (Class::Gunshot, GUN_PRIORITY, Some(Follow::Player(slot))),
        };
        let by = match key {
            LoopKey::Object(i) => format!("object {i}"),
            LoopKey::Gun(slot) => format!("p{slot}"),
            LoopKey::Vehicle(i, ..) => format!("vehicle {}", i / 2),
            LoopKey::Smoke(i) => format!("object {}", i >> 8),
            LoopKey::Placed(i, ..) => placed_maker(i),
        };
        let mut asked = self.asked(name, class);
        if asked.by == "game" {
            asked.by = by;
        }
        // A loop starts once: a gun's loop that starts over and over is no cadence
        asked.periodic = false;
        let vol = match key {
            LoopKey::Object(_) => self.volumes.get(&name.to_ascii_lowercase()).copied().unwrap_or(Volume::LOOP_UNLISTED),
            LoopKey::Gun(_) => self.volume_in(class, name),
            LoopKey::Smoke(_) => Volume { min: SMOKE_RANGE.0, max: SMOKE_RANGE.1, ..Volume::LOOP_UNLISTED },
            LoopKey::Vehicle(_, min, max) => Volume { min: f32::from_bits(min), max: f32::from_bits(max), ..Volume::LOOP_UNLISTED },
            LoopKey::Placed(_, min, max) => Volume { gain: 1.0, min: f32::from_bits(min), max: f32::from_bits(max) },
        };
        let room = self.reverb;
        let base = self.played_at(class, vol, 1.0);
        let d = distance(at, listener.pos);
        let Some(buf) = self.load_loop(name) else { return self.refused(&asked, "file missing", d, true) };
        let now = std::time::Instant::now();
        self.voices.retain(|v| v.alive(now));
        let held: Vec<Option<u8>> = self.voices.iter().map(|v| v.priority).collect();
        match admission(&held, self.pool, priority) {
            Admission::Start => {}
            Admission::Steal(v) => self.let_go(v, Some("voice taken")),
            Admission::Drop => {
                self.loops_dropped.push(key);
                if self.log {
                    println!("sound: {name} (loop) dropped, the pool of {} voices is full", self.pool);
                }
                return self.refused(&asked, "no free voice", d, true);
            }
        }
        self.noted(&asked, "start", None, d, true);
        self.note_start(&format!("{name} (loop)"), base * distance_gain(d, vol.min, vol.max), Some((at, d)));
        let control = Arc::new(VoiceControl::new());
        control.set(mix_of(listener, at, base, vol.min, vol.max, self.extras.soft_edge, room, Render::NEUTRAL));
        let aim = self.hrtf_aim(listener, at);
        control.set_aim(aim);
        let player = self.device.is_some().then(|| {
            let binaural = self.hrtf.as_ref().filter(|_| self.hrtf_on).map(|set| Binaural::new(set.clone(), aim.0, aim.1));
            let player = Player::connect_new(&self.bus);
            player.append(spatial_loop(buf, control.clone(), self.sends.clone(), self.bus_format, binaural));
            player
        });
        // For ever, as far as a mission goes
        let ends_at = now + std::time::Duration::from_secs(60 * 60 * 24 * 365);
        self.voices.push(Voice { player, control, at, follow, class, vol, gain: 1.0, was: at, pitched: false, priority: Some(priority), ends_at, name: name.to_string(), logged: false, by: asked.by, periodic: asked.periodic, began: now, distance: d, looped: Some(key), room: None, bounce: None, hit: false, weapon: false });
    }

    /// Move the 3D sounds that are playing: each takes its emitter's place (`where_is` says
    /// where a character is now), is heard from the listener as it is now and is muffled by what
    /// the level puts in its way (`way` says, for a place and the near and far range the sound is
    /// heard over). Sounds that have finished are let go.
    pub fn update_voices(&mut self, listener: Listener, where_is: &dyn Fn(Follow) -> Option<[f32; 3]>, way: &dyn Fn([f32; 3], f32, f32, Option<u32>) -> Render) {
        let now = std::time::Instant::now();
        let dt = self.last_update.map_or(0.0, |(t, _)| now.duration_since(t).as_secs_f32());
        // Where the listener was a frame ago, for the Doppler shift
        let listener_was = self.last_update.map_or(listener.pos, |(_, p)| p);
        self.last_update = Some((now, listener.pos));
        self.voices.retain(|v| v.alive(now));
        let (levels, master, extras) = (self.levels, self.master, self.extras);
        let room = self.reverb;
        let log = self.log;
        let low_angle = self.hrtf_low_angle;
        for v in &mut self.voices {
            if let Some(p) = v.follow.and_then(where_is) {
                v.at = p;
            }
            let base = volume_gain(levels.of(v.class) * v.vol.gain * v.gain * 100.0) * master;
            let level = way(v.at, v.vol.min, v.vol.max, v.room);
            let mix = mix_of(listener, v.at, base, v.vol.min, v.vol.max, extras.soft_edge, room, level);
            if log && !v.logged {
                v.logged = true;
                // What it would be in an empty level, to say what the level did
                let bare = mix_of(listener, v.at, base, v.vol.min, v.vol.max, extras.soft_edge, room, Render::NEUTRAL);
                println!("sound: mix {} d={:.0} direct={:.4} (bare {:.4}) hf={:.3} lf={:.3} send={:.4} (bare {:.4}) kept={:.3}",
                    v.name, distance(v.at, listener.pos), mix.left.max(mix.right), bare.left.max(bare.right), mix.hf, mix.lf, mix.send, bare.send, level.volume);
            }
            v.control.set(mix);
            let (dir, metres) = aim_of(listener, v.at);
            v.control.set_aim((hrtf_direction(dir, low_angle), metres));
            if let Some(player) = v.player.as_ref() {
                if extras.doppler && dt > 1e-3 {
                    let receding = (distance(v.at, listener.pos) - distance(v.was, listener_was)) / dt;
                    player.set_speed(doppler_pitch(receding));
                    v.pitched = true;
                } else if !extras.doppler && v.pitched {
                    player.set_speed(1.0);
                    v.pitched = false;
                }
            }
            v.was = v.at;
        }
    }

    /// Where a sound at `at` is from the listener for the ears' responses: `aim_of`, no lower than
    /// `hrtf_low_angle` allows
    fn hrtf_aim(&self, listener: Listener, at: [f32; 3]) -> ([f32; 3], f32) {
        let (dir, metres) = aim_of(listener, at);
        (hrtf_direction(dir, self.hrtf_low_angle), metres)
    }

    /// Whether 3D sounds that start now are heard through the ears' responses: 3D HEADPHONE SOUND
    /// is on and the data set is installed
    pub fn binaural(&self) -> bool {
        self.hrtf_on && self.hrtf.is_some()
    }

    /// The sound of a bullet's hit (`HIT_PRIORITY`), one at a time: while one plays, each new hit
    /// counts its own tick and is silent until the count is past `HIT_GAP`, and that hit cuts
    /// the old sound. The count is by the ticks of the hits, so no frame rate changes it, and
    /// whether one plays goes by the hit's time, `time`, so that hits which arrive together
    /// (`now`) are taken as they came. A hit that would have ended by now is not played.
    pub fn play_hit(&mut self, name: &str, at: [f32; 3], listener: Listener, time: f32, now: f32) {
        let Some(length) = self.load(name).and_then(|b| rodio::Source::total_duration(&b)).map(|t| t.as_secs_f32()) else { return };
        if now - time >= length {
            return;
        }
        let real = std::time::Instant::now();
        self.voices.retain(|v| v.alive(real));
        let playing = self.voices.iter().position(|v| v.hit);
        if playing.is_some() && time < self.hit_ends {
            self.hit_clock += crate::sim::TICK;
            if self.hit_clock <= HIT_GAP {
                return;
            }
        }
        // One that would not be heard cuts nothing
        let vol = self.volume_for(Class::Ambient, name, false);
        let d = distance(at, listener.pos);
        let direct = if self.extras.soft_edge { soft_distance_gain(d, vol.min, vol.max) } else { distance_gain(d, vol.min, vol.max) };
        if self.muted() || direct <= 0.0 {
            return;
        }
        if let Some(playing) = playing {
            self.let_go(playing, None);
        }
        self.play_3d_as(Class::Ambient, name, at, None, listener, 1.0, false, Some(HIT_PRIORITY), None);
        if let Some(new) = self.voices.last_mut().filter(|v| v.began >= real) {
            new.hit = true;
            self.hit_clock = 0.0;
            self.hit_ends = time + length;
        }
    }

    /// Whether a gun is heard now: a shot's sound still playing, or a man's full-auto loop held
    /// here (the player's own loop's player is the caller's)
    pub fn gunfire_playing(&self) -> bool {
        let now = std::time::Instant::now();
        self.voices.iter().any(|v| (v.class == Class::Gunshot || v.weapon) && (v.looped.is_some() || v.alive(now)))
            || self.loose.iter().any(|l| l.class == Class::Gunshot && !l.looped && l.ends.is_some_and(|e| now < e))
    }

    /// How many 3D sounds are playing
    pub fn voices_playing(&self) -> usize {
        self.voices.len()
    }

    /// USE MAXIMAL SOUNDS: the 3D voice pools double. It is read when a mission starts.
    pub fn set_maximal(&mut self, maximal: bool) {
        self.pool = pool_size(maximal);
    }

    /// How many 3D voices each of the two pools has
    pub fn pool(&self) -> usize {
        self.pool
    }

    /// The listener is in the room whose reverb environment is preset `number` (none: no room
    /// is known, or the mission names no environment for it), with the reverb `on` or not. The
    /// reverb changes only when the environment does, at once (ours: over a second and a half
    /// with `Extras::room_fade`). Without the preset table there is none.
    pub fn set_room(&mut self, number: Option<usize>, on: bool) {
        let number = number.filter(|_| on);
        if number == self.room {
            return;
        }
        self.room = number;
        self.reverb = number.and_then(|n| self.presets.room(n));
        let ramp = if self.extras.room_fade { ROOM_FADE_SAMPLES } else { crate::reverb::QUICK_RAMP };
        self.control.set(self.reverb.unwrap_or(Room::OFF), ramp);
        if self.log {
            let name = |n: usize| crate::eax::PRESET_NAMES.get(n).copied().unwrap_or("?");
            match (number, self.reverb) {
                (Some(n), Some(_)) => println!("sound: room reverb {}", name(n)),
                (Some(n), None) => println!("sound: room reverb {} (no preset table)", name(n)),
                (None, _) => println!("sound: room reverb off"),
            }
        }
    }

    /// How loud the room's echo is: `gain` on the echo only (1: as the environment gives it)
    pub fn set_echo_level(&mut self, gain: f32) {
        self.control.set_level(gain);
    }

    /// The reverb's environment now, when there is one
    pub fn reverb(&self) -> Option<Room> {
        self.reverb
    }

    /// Whether the preset table is installed
    pub fn has_presets(&self) -> bool {
        !self.presets.is_empty()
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

    /// The ringing in the ears after a flashbang: `ringing.wav`, repeating while `level` (0..1 of
    /// its own loudness) is above nothing. Like the ringing of `ring`, it ignores `master`.
    pub fn ringing_at(&mut self, level: f32) {
        if level <= 0.0 {
            self.ringing = None;
            return;
        }
        if self.ringing.is_none() {
            let Some(buf) = self.load_loop("ringing.wav") else { return };
            self.note_start("ringing.wav", level, None);
            let player = Player::connect_new(self.direct());
            player.append(buf.looped());
            self.ringing = Some(player);
        }
        let gain = self.volume("ringing.wav").gain * level.min(1.0);
        if let Some(player) = &self.ringing {
            player.set_volume(gain);
        }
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
        self.play_loop_as(Class::Ambient, name, gain)
    }

    /// As `play_loop`, for a sound of `class`
    pub fn play_loop_as(&mut self, class: Class, name: &str, gain: f32) -> Option<Player> {
        let mut asked = self.asked(name, class);
        asked.periodic = false;
        if self.muted() {
            self.refused(&asked, "sound off", 0.0, true);
            return None;
        }
        let Some(buf) = self.load_loop(name) else {
            self.refused(&asked, "file missing", 0.0, true);
            return None;
        };
        let volume = self.output_volume_as(class, name, gain);
        self.note_start(&format!("{name} (loop)"), volume, None);
        self.noted(&asked, "start", None, 0.0, true);
        self.loose.push(Loose { class, name: asked.name, by: asked.by, looped: true, began: std::time::Instant::now(), ends: None });
        let player = Player::connect_new(&self.bus);
        player.set_volume(volume);
        player.append(buf.looped());
        Some(player)
    }

    /// Start a music file (OGG or WAV) playing at `volume` (already the setting times the
    /// master: music does not go through the muffling, and `soundvol.txt` is not asked), over
    /// and over when `looped`, else once, which stops when the returned player is dropped
    pub fn play_music(&mut self, path: &Path, volume: f32, looped: bool) -> Option<Player> {
        let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let mut asked = self.asked(&name, Class::Interface);
        if asked.by == "game" {
            asked.by = "music".to_string();
        }
        let file = match std::fs::File::open(path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("music {}: {e}", path.display());
                self.refused(&asked, "file missing", 0.0, looped);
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
        self.note_start(&format!("music {name} ({})", if looped { "loop" } else { "once" }), volume, None);
        self.noted(&asked, "start", None, 0.0, looped);
        Some(player)
    }

    /// Sound made as it plays, straight to the device at MASTER; None without a device
    pub fn play_stream(&mut self, source: impl rodio::Source + Send + 'static) -> Option<Player> {
        self.device.as_ref()?;
        let player = Player::connect_new(self.direct());
        player.set_volume(self.master.clamp(0.0, 1.0));
        player.append(source);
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

/// The data set for 3D headphone sound in `dir`, at the bus's `rate`; none (said in one line)
/// when there is none, and 3D sounds are then panned between the ears as without the setting
fn load_hrtf(dir: &Path, rate: u32, log: bool) -> Option<Arc<HrtfSet>> {
    match HrtfSet::load(dir, rate) {
        Ok((path, set)) => {
            if log {
                println!("sound: 3D headphone sound through {} ({} directions, {}-sample responses at {rate} Hz)", path.display(), set.responses(), set.len);
            }
            Some(Arc::new(set))
        }
        Err(e) => {
            println!("sound: no 3D headphone data ({e}): 3D sounds are panned between the ears");
            None
        }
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

/// The range each sound is heard over, by its lowercase name: from where it starts to fall to
/// the farthest it is heard, from the text of `soundvol.txt`
pub fn ranges(text: &str) -> HashMap<String, (f32, f32)> {
    parse_volumes(text).into_iter().map(|(name, v)| (name, (v.min, v.max))).collect()
}

/// Every `soundvol.txt` of the search path as one text, from `files` with the most important first: they are read from the
/// game's own to the last mod's, and the last line for a sound is the one it has
pub fn volumes_text(files: Vec<Vec<u8>>) -> String {
    files.iter().rev().map(|f| String::from_utf8_lossy(f).into_owned()).collect::<Vec<_>>().join("\n")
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

/// How long a wav plays, in seconds: its data's bytes over its bytes a second (`None` when it is no wav)
pub fn wav_seconds(bytes: &[u8]) -> Option<f32> {
    wav_seconds_of(bytes, bytes.len())
}

/// As `wav_seconds`, for a file of `file_len` bytes whose first bytes are `head`: a data size past the file's end (0xFFFFFFFF,
/// the open size of a stream, among them) counts only the bytes the file has
pub fn wav_seconds_of(head: &[u8], file_len: usize) -> Option<f32> {
    if head.get(0..4)? != b"RIFF" || head.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut rate, mut data) = (12usize, None, None);
    while let (Some(id), Some(len)) = (head.get(at..at + 4), head.get(at + 4..at + 8)) {
        let len = u32::from_le_bytes(len.try_into().ok()?) as usize;
        match id {
            b"fmt " => rate = Some(u32::from_le_bytes(head.get(at + 16..at + 20)?.try_into().ok()?)),
            b"data" => data = Some(len.min(file_len.saturating_sub(at + 8))),
            _ => {}
        }
        if rate.is_some() && data.is_some() {
            break;
        }
        at = at.saturating_add(8).saturating_add(len).saturating_add(len & 1);
    }
    let rate = rate.filter(|&r| r > 0)?;
    Some(data? as f32 / rate as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::TICK;

    // A briefing voice is as loud as MASTER times SHELL SOUND, and not started when that is next to nothing
    #[test]
    fn a_briefing_voice_follows_master_and_shell_sound() {
        let mut l = Levels::default();
        assert_eq!(briefing_voice_level(&l), Some(1.0));
        l.master.volume = 0.5;
        l.interface.volume = 0.5;
        assert_eq!(briefing_voice_level(&l), Some(0.25));
        l.interface.volume = 0.001;
        assert_eq!(briefing_voice_level(&l), None);
        l.interface.volume = 1.0;
        l.interface.on = false;
        assert_eq!(briefing_voice_level(&l), None);
    }

    /// A short mono wav of 4 samples at `rate`
    fn write_wav(path: &std::path::Path, rate: u32) {
        let data: Vec<u8> = [0i16, 1000, -1000, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(&data);
        std::fs::write(path, &wav).unwrap();
    }

    /// A headless sound over an empty folder
    fn headless() -> Sound {
        let dir = std::env::temp_dir().join("rr-snd-headless-none");
        Sound::open_as(dir, true, false).expect("a headless sound")
    }

    /// A headless sound over a folder with a one-shot `s.wav`, ranged 100 to 1000
    fn noted_sound(tag: &str) -> (Sound, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("rr-snd-notes-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("s.wav"), 44100);
        write_wav(&dir.join("l.wav"), 44100);
        std::fs::write(dir.join("soundvol.txt"), "s.wav 1.0 100 1000\n").unwrap();
        (Sound::open_as(dir.clone(), true, false).expect("a headless sound"), dir)
    }

    const EAR: Listener = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };

    fn said(snd: &mut Sound) -> Vec<(String, String, &'static str, Option<&'static str>, bool, bool)> {
        snd.take_notes().into_iter().map(|n| (n.name, n.by, n.state, n.why, n.looped, n.periodic)).collect()
    }

    #[test]
    fn each_sound_sliders_arrows_have_their_test_sound() {
        let files: Vec<_> = [57, 59, 61, 63, 65, 67].into_iter().map(|id| test_sound(id).unwrap()).collect();
        assert_eq!(files, [(0, "l_vheli.wav"), (1, "a_lgdog.wav"), (2, "c_ps45.wav"), (3, "f_gwpud1.wav"), (4, "english/tm_ack.wav"), (5, "i_error.wav")]);
        assert_eq!(test_sound(69), None);
        assert_eq!(test_sound(58), None);
        let on = |volume| Channel { on: true, volume };
        let mut l = Levels { master: on(0.5), ambient: on(0.25), gunshot: on(1.0), footstep: on(0.75), radio: on(0.1), interface: on(0.9) };
        assert_eq!([0, 1, 2, 3, 4, 5].map(|row| test_level(&l, row)), [0.5, 0.25, 1.0, 0.75, 0.1, 0.9]);
        l.gunshot.on = false;
        assert_eq!(test_level(&l, 2), 0.0);
    }

    #[test]
    fn each_sound_that_starts_or_is_refused_is_noted_with_who_and_why() {
        let (mut snd, dir) = noted_sound("start");
        snd.from("p3").play_at("s.wav", [0.0, 0.0, 200.0], EAR, 1.0);
        snd.play_at("s.wav", [0.0, 0.0, 5000.0], EAR, 1.0);
        snd.from("n1").play("gone.wav", 1.0);
        snd.from("p0").play_as(Class::Gunshot, "s.wav", 1.0);
        snd.from("bullet").gunfire().play_at("s.wav", [0.0, 0.0, 200.0], EAR, 1.0);
        let n = said(&mut snd);
        let row = |name: &str, by: &str, state, why, periodic| (name.to_string(), by.to_string(), state, why, false, periodic);
        assert_eq!(n, [
            row("s.wav", "p3", "start", None, false),
            row("s.wav", "game", "refused", Some("out of reach"), false),
            row("gone.wav", "n1", "refused", Some("file missing"), false),
            row("s.wav", "p0", "start", None, true),
            row("s.wav", "bullet", "start", None, true),
        ]);
        assert!(said(&mut snd).is_empty(), "taken once");
        snd.levels.master.on = false;
        snd.from("p3").play("s.wav", 1.0);
        assert_eq!(said(&mut snd), [row("s.wav", "p3", "refused", Some("sound off"), false)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_loop_is_noted_when_it_starts_and_when_it_stops_and_a_full_pool_refuses() {
        let (mut snd, dir) = noted_sound("loop");
        snd.from("object 7").hold_loop(7, "l.wav", [0.0, 0.0, 100.0], true, EAR);
        snd.from("object 7").hold_loop(7, "l.wav", [0.0, 0.0, 100.0], true, EAR);
        snd.from("object 7").hold_loop(7, "l.wav", [0.0, 0.0, 100.0], false, EAR);
        let n = said(&mut snd);
        assert_eq!(n.iter().map(|n| (n.1.as_str(), n.2, n.4)).collect::<Vec<_>>(), [("object 7", "start", true), ("object 7", "stop", true)]);
        let held = snd.from("room").play_loop_as(Class::Ambient, "l.wav", 1.0);
        assert!(held.is_some());
        snd.stopped("l.wav", "room");
        assert_eq!(said(&mut snd).iter().map(|n| (n.2, n.4)).collect::<Vec<_>>(), [("start", true), ("stop", true)]);
        for _ in 0..7 {
            snd.from("p1").play_3d(Class::Gunshot, "s.wav", [0.0, 0.0, 100.0], None, EAR, 1.0);
        }
        assert_eq!(said(&mut snd).last().map(|n| (n.2, n.3)), Some(("refused", Some("no free voice"))));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_dump_lists_the_voices_playing_and_the_last_sounds() {
        let (mut snd, dir) = noted_sound("dump");
        snd.from("n4").play_at("s.wav", [0.0, 0.0, 300.0], EAR, 1.0);
        snd.from("object 2").hold_loop(2, "l.wav", [0.0, 0.0, 100.0], true, EAR);
        let text = snd.dump_lines().join("\n");
        assert!(text.contains("playing: l.wav by object 2, loop"), "{text}");
        assert!(text.contains("s.wav by n4, 300 away"), "{text}");
        assert!(text.contains("started"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sound_from_a_man_who_fired_is_gunfires() {
        use crate::sim::SoundBy::{Npc, Player};
        assert_eq!(maker(Some(Player(2)), &[Player(2)]), ("p2".to_string(), true));
        assert_eq!(maker(Some(Npc(4)), &[Player(4)]), ("n4".to_string(), false));
        assert_eq!(maker(None, &[]), ("world".to_string(), false));
    }

    #[test]
    fn a_sounds_line_and_a_far_footstep() {
        let n = SoundNote { name: "s.wav".into(), by: "p1".into(), state: "refused", why: Some("no free voice"), distance: 12.4, looped: false, periodic: false };
        let t = n.note();
        assert_eq!((t.event, t.name.as_str(), t.by.as_str(), t.fields.as_str(), t.counts), ("sound", "s.wav", "p1", "\"state\":\"refused\",\"why\":\"no free voice\",\"distance\":12,\"loop\":false", true));
        // Every far walker's steps are one line a second
        let far = SoundNote { name: "step3.wav".into(), by: "n9".into(), why: Some("out of reach"), periodic: true, ..n.clone() }.note();
        assert_eq!((far.name.as_str(), far.by.as_str()), ("out of reach gunfire and footsteps", "*"));
        assert!(!SoundNote { state: "stop", why: None, ..n.clone() }.note().counts);
        assert!(!SoundNote { why: Some("sound off"), ..n }.note().counts, "a player's own switch is no fault");
    }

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
    fn the_volume_curve_is_the_directsound_one() {
        assert_eq!(volume_gain(100.0), 1.0);
        assert_eq!(volume_gain(150.0), 1.0);
        assert_eq!(volume_gain(0.0), 0.0);
        assert_eq!(volume_gain(-5.0), 0.0);
        assert_eq!(volume_gain(f32::NAN), 0.0);
        // 50 is 15 dB down, 25 is 30 down, 10 is 50 down (to the hundredth of a dB, cut off)
        for (v, db) in [(50.0f32, -15.0f32), (25.0, -30.0), (10.0, -50.0)] {
            let want = 10f32.powf(db / 20.0);
            assert!((volume_gain(v) - want).abs() < want * 0.02, "{v}: {} against {want}", volume_gain(v));
        }
        // Exactly the formula: 5000 log10(v/100) hundredths of a dB, cut at the hundredth
        assert!((volume_gain(50.0) - 10f32.powf(-1505.0 / 2000.0)).abs() < 1e-6);
        // It rises with the volume
        let mut last = 0.0;
        for i in 1..=100 {
            let g = volume_gain(i as f32);
            assert!(g >= last && g <= 1.0, "{i}");
            last = g;
        }
    }

    #[test]
    fn a_mods_soundvol_adds_to_the_games_and_its_lines_win() {
        let text = volumes_text(vec![b"C_40mm.wav 100 100 2200\r\nSTEP.WAV 100 10 90".to_vec(), b"c_sb1sds.wav 100 100 985\r\nstep.wav 80 20 400\r\n".to_vec()]);
        let ranges = ranges(&text);
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges["c_sb1sds.wav"], (100.0, 985.0));
        assert_eq!(ranges["step.wav"], (10.0, 90.0));
    }

    #[test]
    fn the_volume_is_master_times_class_times_soundvol_then_the_curve_once() {
        let mut snd = headless();
        let unit = Volume { gain: 0.5, min: 100.0, max: 1000.0 };
        // V = (M * 0.01 * C) * soundvol * 0.01 with M = C = 100 and soundvol 50, asked at 50%: 25
        let v = snd.played_at(Class::Ambient, unit, 0.5);
        assert!((v - volume_gain(25.0)).abs() < 1e-6, "{v}");
        // Master at 50 and a footstep row at 50: 100 * 0.5 * 0.5 * 50 / 100 = 12.5, one curve
        snd.levels.master.volume = 0.5;
        snd.levels.footstep.volume = 0.5;
        let v = snd.played_at(Class::Footstep, unit, 1.0);
        assert!((v - volume_gain(12.5)).abs() < 1e-6, "{v}");
        // A class off is silence; the others are not
        snd.levels.footstep.on = false;
        assert_eq!(snd.played_at(Class::Footstep, unit, 1.0), 0.0);
        assert!(snd.played_at(Class::Gunshot, unit, 1.0) > 0.0);
        // The scale of a deafened player comes after the curve
        snd.levels = Levels::default();
        snd.master = 0.5;
        assert!((snd.played_at(Class::Ambient, Volume { gain: 1.0, ..unit }, 1.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn each_class_reads_its_own_row_and_the_shell_row_is_the_interface_sounds() {
        let mut l = Levels::default();
        l.interface.on = false;
        assert_eq!(l.of(Class::Interface), 0.0);
        assert_eq!(l.of(Class::Ambient), 1.0);
        l.ambient.volume = 0.25;
        assert_eq!((l.of(Class::Ambient), l.of(Class::Gunshot)), (0.25, 1.0));
        l.master.volume = 0.5;
        assert_eq!(l.of(Class::Ambient), 0.125);
        l.master.on = false;
        for c in [Class::Ambient, Class::Gunshot, Class::Footstep, Class::Radio, Class::Interface] {
            assert_eq!(l.of(c), 0.0, "{c:?}");
        }
    }

    #[test]
    fn with_master_off_nothing_new_starts() {
        let mut snd = headless();
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        snd.levels.master.on = false;
        snd.play("t.wav", 1.0);
        snd.play_as(Class::Gunshot, "t.wav", 1.0);
        snd.play_panned(Class::Ambient, "t.wav", 1.0, 100);
        snd.play_at("t.wav", [0.0, 0.0, 10.0], ear, 1.0);
        assert!(snd.play_loop("t.wav", 1.0).is_none());
        assert_eq!(snd.started, 0);
        assert_eq!(snd.voices_playing(), 0);
    }

    #[test]
    fn a_gunshot_with_no_soundvol_line_is_heard_from_1000_to_10000_at_the_class_volume() {
        let snd = headless();
        let g = snd.volume_in(Class::Gunshot, "nothing.wav");
        assert_eq!((g.gain, g.min, g.max), (1.0, 1000.0, 10000.0));
        // Any other class has no range for one
        let f = snd.volume_in(Class::Footstep, "nothing.wav");
        assert_eq!(f.gain, 1.0);
        assert_eq!(f.min, 100.0);
        assert!(f.max.is_infinite());
    }

    #[test]
    fn a_far_bark_with_no_soundvol_line_is_not_as_loud_as_a_near_one() {
        let snd = headless();
        // A terrorist's bark and the death cry of a shot character have no line in soundvol.txt:
        // speech, full inside 300 units and out of earshot past 3000
        for name in ["t2/t2_ded1.wav", "English/re_inc1.wav"] {
            let v = snd.volume_for(Class::Ambient, name, true);
            assert_eq!((v.gain, v.min, v.max), (1.0, 300.0, 3000.0));
            let loud = |d: f32| {
                let m = mix_of(Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] }, [0.0, 0.0, d], 1.0, v.min, v.max, false, None, Render::NEUTRAL);
                m.left.max(m.right)
            };
            println!("{name} d=50 {:.4} d=2900 {:.4} d=3100 {:.4} d=10000 {:.4}", loud(50.0), loud(2900.0), loud(3100.0), loud(10_000.0));
            assert!(loud(50.0) > 0.5);
            assert!(loud(2900.0) > 0.0 && loud(2900.0) < loud(300.0));
            assert_eq!(loud(3100.0), 0.0);
            assert_eq!(loud(10_000.0), 0.0);
        }
    }

    #[test]
    fn speech_keeps_a_soundvol_line_and_other_sounds_keep_the_old_default() {
        let mut snd = headless();
        snd.volumes.insert("listed.wav".to_string(), Volume { gain: 0.5, min: 40.0, max: 90.0 });
        let v = snd.volume_for(Class::Ambient, "Listed.wav", true);
        assert_eq!((v.gain, v.min, v.max), (0.5, 40.0, 90.0));
        let u = snd.volume_for(Class::Ambient, "nothing.wav", false);
        assert_eq!((u.min, u.max.is_infinite()), (100.0, true));
    }

    #[test]
    fn a_pan_turns_one_channel_down_by_hundredths_of_a_decibel() {
        assert_eq!(pan_db_gains(0), (1.0, 1.0));
        let (l, r) = pan_db_gains(2000);
        assert!((l - 0.1).abs() < 1e-6 && r == 1.0, "{l} {r}");
        let (l, r) = pan_db_gains(-3000);
        assert!(l == 1.0 && (r - 10f32.powf(-1.5)).abs() < 1e-6, "{l} {r}");
        // Positive is the left ear's turn down, and no sign turns both
        let (l, r) = pan_db_gains(3000);
        assert!(l < 1.0 && r == 1.0);
    }

    #[test]
    fn the_pools_are_six_and_six_or_twelve_and_twelve_split_at_priority_seven() {
        assert_eq!((pool_size(false), pool_size(true)), (6, 12));
        assert_eq!((pool_of(7), pool_of(8), pool_of(10), pool_of(6), pool_of(0)), (0, 0, 0, 1, 1));
        assert_eq!(VOICES_2D, 10);
        let mut snd = headless();
        assert_eq!(snd.pool(), 6);
        snd.set_maximal(true);
        assert_eq!(snd.pool(), 12);
        snd.set_maximal(false);
        assert_eq!(snd.pool(), 6);
    }

    #[test]
    fn a_door_sounds_priority_is_seven_in_the_gun_fire_pool() {
        assert_eq!(DOOR_PRIORITY, 7);
        assert_eq!(pool_of(DOOR_PRIORITY), pool_of(GUN_PRIORITY));
    }

    #[test]
    fn a_full_pool_of_one_shots_drops_a_new_door_sound() {
        // Six voices of the first pool held (gun-fire and doors): the seventh door sound is dropped,
        // and so is gun-fire; a request of the other pool still has its slots
        let mut held: Vec<Option<u8>> = vec![Some(GUN_PRIORITY), Some(DOOR_PRIORITY), Some(GUN_PRIORITY), Some(DOOR_PRIORITY), Some(DOOR_PRIORITY), Some(GUN_PRIORITY)];
        assert_eq!(admission(&held, pool_size(false), DOOR_PRIORITY), Admission::Drop);
        assert_eq!(admission(&held, pool_size(false), GUN_PRIORITY), Admission::Drop);
        assert_eq!(admission(&held, pool_size(false), 3), Admission::Start);
        // With a slot free, or with the larger pools, a door sound starts
        held.pop();
        assert_eq!(admission(&held, pool_size(false), DOOR_PRIORITY), Admission::Start);
        held.push(Some(DOOR_PRIORITY));
        assert_eq!(admission(&held, pool_size(true), DOOR_PRIORITY), Admission::Start);
        // A voice with no priority (the rest of the sounds) takes no slot of either pool
        assert_eq!(admission(&[None; 12], pool_size(false), DOOR_PRIORITY), Admission::Start);
    }

    #[test]
    fn only_a_looping_voice_of_lower_priority_is_stolen_and_the_lowest_number_loses() {
        // A pool of one-shots drops the request
        assert_eq!(steal_victim(&[(5, false), (4, false)], 9), None);
        // The lowest priority number among the looping ones
        assert_eq!(steal_victim(&[(8, true), (3, true), (5, true)], 9), Some(1));
        // Strictly lower wins the first slot of equals
        assert_eq!(steal_victim(&[(5, true), (3, true), (3, true)], 9), Some(1));
        // Equal priority never steals, nor a higher one
        assert_eq!(steal_victim(&[(8, true)], 8), None);
        assert_eq!(steal_victim(&[(9, true)], 8), None);
        // A one-shot of lower priority is not a candidate
        assert_eq!(steal_victim(&[(1, false), (6, true)], 8), Some(1));
        // A voice of priority 11 or more is never a victim
        assert_eq!(steal_victim(&[(11, true), (12, true)], 20), None);
        assert_eq!(steal_victim(&[], 8), None);
    }

    #[test]
    fn a_looping_voice_stops_after_three_and_a_half_seconds_unless_it_is_a_machine_gun_loop() {
        assert!(!loop_expired("c_sbmp5b.wav", 3.5));
        assert!(loop_expired("c_sbmp5b.wav", 3.6));
        assert!(loop_expired("C_SB5KB.WAV", 10.0));
        for name in ["c_mmgn1a.wav", "C_MMGN2A.WAV", "c_mmgn3a", "c_mgm60l.wav", "C_SMGM12L.WAV"] {
            assert!(!loop_expired(name, 100.0), "{name}");
        }
        // Only the exact names: another M60 loop is not exempt
        assert!(loop_expired("c_mgm60b.wav", 4.0));
    }

    #[test]
    fn a_full_pool_of_gunshots_drops_the_next_and_frees_a_place_when_one_is_over() {
        let dir = std::env::temp_dir().join(format!("rr-snd-pool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("g.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        for _ in 0..9 {
            snd.play_3d(Class::Gunshot, "g.wav", [0.0, 0.0, 100.0], None, ear, 1.0);
        }
        assert_eq!(snd.voices_playing(), 6, "six in the pool, the rest dropped");
        assert_eq!(snd.started, 6);
        // Maximal sounds: twelve
        snd.set_maximal(true);
        for _ in 0..9 {
            snd.play_3d(Class::Gunshot, "g.wav", [0.0, 0.0, 100.0], None, ear, 1.0);
        }
        assert_eq!(snd.voices_playing(), 12);
        // Sounds that are not gun-fire are not in the pools
        for _ in 0..4 {
            snd.play_3d(Class::Footstep, "g.wav", [0.0, 0.0, 100.0], None, ear, 1.0);
        }
        assert_eq!(snd.voices_playing(), 16);
        // They are let go a tenth of a second after they end (4 samples at 8000 a second)
        std::thread::sleep(std::time::Duration::from_millis(150));
        snd.update_voices(ear, &|_| None, &|_, _, _, _| Render::NEUTRAL);
        assert_eq!(snd.voices_playing(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A mission's placed sound goes by the range it is given and volume 100, whatever the list says of its file, and can be
    // stopped by its number
    #[test]
    fn a_placed_sound_plays_over_its_range_at_full_volume_and_is_stopped_by_its_number() {
        let dir = std::env::temp_dir().join(format!("rr-snd-placed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("p.wav"), 8000);
        std::fs::write(dir.join("soundvol.txt"), "P.WAV 40 50 400\n").unwrap();
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        snd.play_placed(3, "p.wav", [0.0, 0.0, 600.0], (200.0, 900.0), ear);
        assert_eq!(snd.voices_playing(), 1);
        assert_eq!((snd.voices[0].vol.gain, snd.voices[0].vol.min, snd.voices[0].vol.max), (1.0, 200.0, 900.0));
        snd.play_placed(4, "p.wav", [0.0, 0.0, 600.0], (200.0, 900.0), ear);
        snd.stop_placed(3);
        assert_eq!(snd.voices_playing(), 1);
        // Round and round: held from the first ask whatever the distance, let go when told
        snd.stop_placed(4);
        snd.hold_placed_loop(5, "p.wav", [0.0, 0.0, 50_000.0], (200.0, 900.0), true, ear);
        assert_eq!((snd.voices_playing(), snd.voices[0].vol.gain, snd.voices[0].vol.max), (1, 1.0, 900.0));
        snd.hold_placed_loop(5, "p.wav", [0.0, 0.0, 50_000.0], (200.0, 900.0), false, ear);
        assert_eq!(snd.voices_playing(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // An animated object's loop: held from the first ask whatever the distance, moved with its
    // object, let go only when told, and heard over the line's range or else 100 to 1200
    #[test]
    fn a_held_loop_starts_far_off_follows_its_object_and_stops_only_when_told() {
        let dir = std::env::temp_dir().join(format!("rr-snd-loop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("l.wav"), 8000);
        write_wav(&dir.join("m.wav"), 8000);
        std::fs::write(dir.join("soundvol.txt"), "M.WAV 100 50 400\n").unwrap();
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        // Far past any range: it still starts, and is asked again each frame without starting again
        let far = [0.0, 0.0, 50_000.0];
        snd.hold_loop(7, "l.wav", far, true, ear);
        snd.hold_loop(7, "l.wav", [0.0, 0.0, 49_000.0], true, ear);
        assert_eq!((snd.voices_playing(), snd.started), (1, 1));
        assert_eq!(snd.voices[0].at, [0.0, 0.0, 49_000.0], "it follows its object");
        assert_eq!((snd.voices[0].vol.min, snd.voices[0].vol.max, snd.voices[0].priority), (100.0, 1200.0, Some(LOOP_PRIORITY)), "no line: 100 to 1200, priority 4");
        // A line replaces the range
        snd.hold_loop(8, "m.wav", far, true, ear);
        let m = snd.voices.iter().find(|v| v.looped == Some(LoopKey::Object(8))).unwrap();
        assert_eq!((m.vol.min, m.vol.max), (50.0, 400.0));
        // It outlasts the one-shots' length (a few samples at 8000 a second)
        std::thread::sleep(std::time::Duration::from_millis(150));
        snd.update_voices(ear, &|_| None, &|_, _, _, _| Render::NEUTRAL);
        assert_eq!(snd.voices_playing(), 2, "a loop is not let go with its sound's length");
        // Only the ask to stop stops it, and it may start again
        snd.hold_loop(7, "l.wav", far, false, ear);
        assert_eq!(snd.voices_playing(), 1);
        snd.hold_loop(7, "l.wav", far, true, ear);
        assert_eq!(snd.voices_playing(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_vehicles_loop_is_heard_over_the_range_it_is_given() {
        let dir = std::env::temp_dir().join(format!("rr-snd-car-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("run.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        // A car's running sound and its horn are two loops
        for key in [0, 1] {
            snd.hold_vehicle_loop(key, "run.wav", [0.0, 0.0, 500.0], true, (1000.0, 10000.0), ear);
        }
        assert_eq!(snd.voices_playing(), 2);
        assert_eq!((snd.voices[0].vol.min, snd.voices[0].vol.max), (1000.0, 10000.0));
        snd.hold_vehicle_loop(0, "run.wav", [0.0; 3], false, (1000.0, 10000.0), ear);
        assert_eq!(snd.voices_playing(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A grenade that bounces again while it is still heard is not heard twice; another one's bounce is
    #[test]
    fn a_grenades_bounce_does_not_start_over_the_one_before() {
        let dir = std::env::temp_dir().join(format!("rr-snd-bounce-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("b.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let mut bounce = |snd: &mut Sound, flight: u32| {
            snd.play_bounce(flight, "b.wav", [0.0, 0.0, 100.0], ear, 1.0);
            snd.started
        };
        assert_eq!((bounce(&mut snd, 1), bounce(&mut snd, 1), bounce(&mut snd, 2), bounce(&mut snd, 1)), (1, 1, 2, 2));
        std::thread::sleep(std::time::Duration::from_millis(150));
        snd.update_voices(ear, &|_| None, &|_, _, _, _| Render::NEUTRAL);
        assert_eq!(bounce(&mut snd, 1), 3, "the last one is over");
        // One that is numbered nowhere is always heard
        assert_eq!((bounce(&mut snd, 0), bounce(&mut snd, 0)), (4, 5));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_hit_that_cannot_be_heard_cuts_nothing() {
        let (mut snd, dir) = noted_sound("hit-unheard");
        write_wav(&dir.join("s.wav"), 4);
        let near = [0.0, 0.0, 100.0];
        snd.play_hit("s.wav", near, EAR, 0.0, 0.0);
        let first = snd.voices[0].ends_at;
        // Past the gap: one out of reach, and one with no file
        for k in 1..=20 {
            snd.play_hit("s.wav", [0.0, 0.0, 9000.0], EAR, TICK * k as f32, TICK * k as f32);
            snd.play_hit("none.wav", near, EAR, TICK * k as f32, TICK * k as f32);
        }
        assert_eq!((snd.started, snd.voices_playing(), snd.voices[0].ends_at), (1, 1, first));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hits_that_arrive_together_are_taken_by_their_own_times_and_an_old_one_is_not_played() {
        let (mut snd, dir) = noted_sound("hit-together");
        write_wav(&dir.join("s.wav"), 4);
        let near = [0.0, 0.0, 100.0];
        // A second long: two hits 0.9 s and 2.1 s ago come in one frame, the first still to be heard
        snd.play_hit("s.wav", near, EAR, 9.1, 10.0);
        snd.play_hit("s.wav", near, EAR, 10.0, 10.0);
        assert_eq!(snd.started, 1, "while the first plays, one tick is no gap");
        let (mut snd, _) = noted_sound("hit-together");
        write_wav(&dir.join("s.wav"), 4);
        snd.play_hit("s.wav", near, EAR, 7.9, 10.0);
        assert_eq!(snd.started, 0, "too old to matter");
        snd.play_hit("s.wav", near, EAR, 9.5, 10.0);
        snd.play_hit("s.wav", near, EAR, 10.6, 10.6);
        assert_eq!((snd.started, snd.voices_playing()), (2, 1), "the first had ended by the second's time");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_guns_own_sound_is_gunfire_whatever_its_class() {
        let (mut snd, dir) = noted_sound("weapon-voice");
        snd.play_at("s.wav", [0.0, 0.0, 200.0], EAR, 1.0);
        assert!(!snd.gunfire_playing());
        snd.weapon().play_at("s.wav", [0.0, 0.0, 200.0], EAR, 1.0);
        assert!(snd.gunfire_playing());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // One hit sound in the world: while it plays, each new hit counts its tick and is silent until
    // the count is past a fifth of a second; that hit cuts the old sound and plays
    #[test]
    fn a_hit_while_the_hit_sound_plays_waits_for_the_ticks_of_the_hits() {
        let (mut snd, dir) = noted_sound("hit-sound");
        // Four samples at 4 a second: a second long
        write_wav(&dir.join("s.wav"), 4);
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let near = [0.0, 0.0, 100.0];
        // Each hit at the time of its tick
        let mut time = 0.0;
        let mut hit = |snd: &mut Sound, after: f32| {
            time += after;
            snd.play_hit("s.wav", near, ear, time, time);
        };
        for _ in 0..3 {
            hit(&mut snd, TICK);
        }
        assert_eq!((snd.started, snd.voices_playing()), (1, 1), "three hits, one sound");
        // However long after: only the hits' own ticks are counted
        std::thread::sleep(std::time::Duration::from_millis(300));
        hit(&mut snd, TICK);
        assert_eq!(snd.started, 1);
        for _ in 3..11 {
            hit(&mut snd, TICK);
        }
        assert_eq!(snd.started, 1, "eleven ticks are short of it");
        for _ in 0..3 {
            hit(&mut snd, TICK);
        }
        assert_eq!((snd.started, snd.voices_playing()), (2, 1), "past it: the old one cut, a new one");
        assert_eq!(snd.voices[0].priority, Some(HIT_PRIORITY));
        // Once it has ended the next hit plays at once
        std::thread::sleep(std::time::Duration::from_millis(1200));
        hit(&mut snd, 1.2);
        assert_eq!(snd.started, 3);
        assert_eq!((HIT_PRIORITY, HIT_GAP), (4, 0.2));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_with_no_file_do_not_fill_the_cache_without_limit() {
        let (mut snd, dir) = noted_sound("missing-names");
        assert!(snd.load("s.wav").is_some());
        for i in 0..MISSING_KEPT * 3 {
            assert!(snd.load(&format!("no{i}.wav")).is_none());
        }
        assert!(snd.cache.len() <= MISSING_KEPT + 1, "{}", snd.cache.len());
        assert!(snd.cache.contains_key(&Sound::key("s.wav", false)), "a sound that was found stays");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A gun is heard while a shot's sound or a man's loop plays; other sounds are no gun
    #[test]
    fn gunfire_is_playing_while_a_shot_or_a_loop_of_a_gun_is_heard() {
        let (mut snd, dir) = noted_sound("gunfire-playing");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        // Four samples at 8 a second: half a second
        write_wav(&dir.join("s.wav"), 8);
        assert!(!snd.gunfire_playing());
        snd.play("s.wav", 1.0);
        assert!(!snd.gunfire_playing(), "not a gun's");
        snd.play_as(Class::Gunshot, "s.wav", 1.0);
        assert!(snd.gunfire_playing(), "the player's own shot");
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert!(!snd.gunfire_playing());
        snd.hold_gun_loop(1, "l.wav", [0.0, 0.0, 100.0], true, ear);
        assert!(snd.gunfire_playing());
        snd.hold_gun_loop(1, "l.wav", [0.0, 0.0, 100.0], false, ear);
        assert!(!snd.gunfire_playing());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A man's full-auto loop: gun-fire, at gun-fire's priority, moving with the man, held apart
    // from an object's loop of the same number, and stopped only when told
    #[test]
    fn a_gun_loop_is_gunfire_that_follows_its_shooter_until_let_go() {
        let dir = std::env::temp_dir().join(format!("rr-snd-gunloop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("b.wav"), 8000);
        write_wav(&dir.join("l.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let near = [0.0, 0.0, 100.0];
        snd.hold_loop(1, "l.wav", near, true, ear);
        snd.hold_gun_loop(1, "b.wav", near, true, ear);
        snd.hold_gun_loop(1, "b.wav", near, true, ear);
        assert_eq!(snd.voices_playing(), 2, "one each, asked again without starting again");
        let gun = snd.voices.iter().find(|v| v.name == "b.wav").unwrap();
        assert_eq!((gun.class, gun.priority, gun.follow), (Class::Gunshot, Some(GUN_PRIORITY), Some(Follow::Player(1))));
        std::thread::sleep(std::time::Duration::from_millis(150));
        snd.update_voices(ear, &|_| Some([0.0, 0.0, 300.0]), &|_, _, _, _| Render::NEUTRAL);
        assert_eq!(snd.voices_playing(), 2, "a loop is not let go with its sound's length");
        assert_eq!(snd.voices.iter().find(|v| v.name == "b.wav").unwrap().at, [0.0, 0.0, 300.0], "it follows its shooter");
        snd.hold_gun_loop(1, "b.wav", near, false, ear);
        assert_eq!(snd.voices_playing(), 1);
        assert!(snd.voices.iter().all(|v| v.name == "l.wav"), "the object's loop of the same number plays on");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_in_the_way_is_a_shelf_on_the_direct_path() {
        let two = std::num::NonZero::new(2u16).unwrap();
        let rate = std::num::NonZero::new(44100u32).unwrap();
        let control = Arc::new(VoiceControl::new());
        control.set(Mix { left: 1.0, right: 1.0, send: 0.0, lf: 1.0, hf: 0.1 });
        let tone = |hz: f32| -> Vec<f32> { (0..44100).flat_map(|i| { let v = (i as f32 / 44100.0 * hz * std::f32::consts::TAU).sin(); [v, v] }).collect() };
        let loudest = |v: &[f32]| v[v.len() / 2..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let heard = |hz: f32| -> f32 {
            let mut v = Spatial::new(SamplesBuffer::new(two, rate, tone(hz)), control.clone(), Arc::new(SendBus::default()));
            // Start from the filter's settled gains
            v.now = control.get();
            loudest(&v.by_ref().collect::<Vec<f32>>())
        };
        assert!(heard(100.0) > 0.95, "the lows pass: {}", heard(100.0));
        assert!(heard(15000.0) < 0.5, "the highs are cut: {}", heard(15000.0));
        // Nothing in the way: the sound as it is
        let clear = Arc::new(VoiceControl::new());
        clear.set(Mix { left: 1.0, right: 1.0, send: 0.0, lf: 1.0, hf: 1.0 });
        let mut v = Spatial::new(SamplesBuffer::new(two, rate, tone(15000.0)), clear, Arc::new(SendBus::default()));
        v.now = [1.0, 1.0, 0.0, 1.0, 1.0];
        assert_eq!(v.by_ref().collect::<Vec<f32>>(), tone(15000.0));
    }

    #[test]
    fn a_sound_is_full_inside_its_near_range_and_silent_beyond_its_far_one() {
        // A footstep: 300 to 1500
        assert_eq!(distance_gain(0.0, 300.0, 1500.0), 1.0);
        assert_eq!(distance_gain(300.0, 300.0, 1500.0), 1.0);
        assert!(distance_gain(1500.0, 300.0, 1500.0) > 0.0, "still there at its far range: it is muted beyond it");
        assert_eq!(distance_gain(1500.1, 300.0, 1500.0), 0.0);
        assert_eq!(distance_gain(5000.0, 300.0, 1500.0), 0.0);
        // Beyond the near range it is the inverse of the distance: 6 dB a doubling
        assert!((distance_gain(600.0, 300.0, 1500.0) - 0.5).abs() < 1e-6);
        assert!((distance_gain(1200.0, 300.0, 3000.0) - 0.25).abs() < 1e-6);
        // It never rises, and a sound with no range has no distance
        let mut last = 1.0;
        for i in 0..=200 {
            let g = distance_gain(i as f32 * 10.0, 300.0, 1500.0);
            assert!(g <= last + 1e-6, "{i}");
            last = g;
        }
        assert_eq!(distance_gain(1e9, f32::INFINITY, f32::INFINITY), 1.0);
    }

    #[test]
    fn the_soft_edge_is_ours_and_eases_out_the_last_quarter() {
        assert_eq!(soft_distance_gain(300.0, 300.0, 1500.0), 1.0);
        assert_eq!(soft_distance_gain(1500.0, 300.0, 1500.0), 0.0);
        assert_eq!(soft_distance_gain(5000.0, 300.0, 1500.0), 0.0);
        assert!((soft_distance_gain(600.0, 300.0, 1500.0) - 0.5).abs() < 1e-6);
        let mut last = 1.0;
        for i in 0..=300 {
            let g = soft_distance_gain(i as f32 * 10.0, 300.0, 2000.0);
            assert!(g <= last + 1e-6 && (0.0..=1.0).contains(&g), "{i}: {g}");
            assert!(last - g < 0.05, "a jump at {}: {last} to {g}", i * 10);
            last = g;
        }
        // Where the law is the same, so is the soft one
        assert_eq!(soft_distance_gain(500.0, 1000.0, 10000.0), distance_gain(500.0, 1000.0, 10000.0));
    }

    #[test]
    fn a_sound_with_no_far_limit_has_no_soft_edge_and_stays_a_number() {
        // A sound with no line in soundvol.txt is heard from 100 units with no far limit: with the soft
        // edge on it gave NaN past 100, which spoiled the whole mix while it played
        for d in [100.01, 200.0, 300.0, 1000.0, 3000.0, f32::MAX] {
            let g = soft_distance_gain(d, 100.0, f32::INFINITY);
            assert!(g.is_finite(), "{d}: {g}");
            assert_eq!(g, distance_gain(d, 100.0, f32::INFINITY), "{d}");
        }
        let m = mix_of(Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] }, [0.0, 0.0, 300.0], 1.0, 100.0, f32::INFINITY, true, None, Render::NEUTRAL);
        assert!(m.left.is_finite() && m.right.is_finite() && m.send.is_finite(), "{m:?}");
    }

    #[test]
    fn the_send_to_the_room_falls_by_the_environments_rolloff() {
        // Rolloff 0: the same send at any distance inside the range
        assert_eq!(send_gain(900.0, 100.0, 1000.0, 0.0), 1.0);
        assert_eq!(send_gain(1001.0, 100.0, 1000.0, 0.0), 0.0);
        // Rolloff 1 is the direct law, 2 falls twice as fast
        assert!((send_gain(300.0, 100.0, 1000.0, 1.0) - distance_gain(300.0, 100.0, 1000.0)).abs() < 1e-6);
        assert!((send_gain(300.0, 100.0, 1000.0, 2.0) - 100.0 / 500.0).abs() < 1e-6);
        assert_eq!(send_gain(50.0, 100.0, 1000.0, 2.0), 1.0);
    }

    /// `g` in decibels
    fn db(g: f32) -> f32 {
        20.0 * g.log10()
    }

    #[test]
    fn the_send_falls_with_distance_by_the_reverbs_decay_time() {
        let inf = f32::INFINITY;
        // Inside its minimum distance, or in a room with no decay, nothing is taken off
        assert_eq!(room_auto_gain(50.0, 100.0, inf, 1.49), 1.0);
        assert_eq!(room_auto_gain(100.0, 100.0, inf, 1.49), 1.0);
        assert_eq!(room_auto_gain(5000.0, 100.0, inf, 0.0), 1.0);
        // A minimum of 0 turns the direct path's distance law off, and this with it
        assert_eq!(room_auto_gain(500.0, 0.0, 1000.0, 1.49), 1.0);
        // Over the distance sound travels in the decay time (343.3 m/s, 100 units a metre) it
        // falls by 60 dB, from all of it toward the direct path's own level (min / d)
        let d = 100.0 + 1.49 * 34_330.0;
        let dry = 100.0 / d;
        assert!((room_auto_gain(d, 100.0, inf, 1.49) - (0.001 * (1.0 - dry) + dry)).abs() < 1e-6);
        // Farther is less, a room that dies away sooner takes more off, and it never goes below
        // the direct path's law
        let generic = |d: f32| room_auto_gain(d, 100.0, inf, 1.49);
        assert!(generic(1000.0) > generic(5000.0) && generic(5000.0) > generic(10000.0));
        assert!(room_auto_gain(5000.0, 100.0, inf, 0.4) < generic(5000.0));
        assert!(room_auto_gain(1e7, 100.0, inf, 0.4) >= 100.0 / 1e7);
        // Beyond its far range the direct law stops at min / max, the decay goes on
        let at_max = room_auto_gain(10000.0, 1000.0, 10000.0, 1.49);
        assert!(room_auto_gain(20000.0, 1000.0, 10000.0, 1.49) < at_max);
        assert!(room_auto_gain(1e9, 1000.0, 10000.0, 1.49) >= 0.1 - 1e-6);
    }

    #[test]
    fn a_far_unlisted_sound_sends_less_to_the_room_than_a_near_one() {
        // A non-speech sound with no soundvol.txt line: full inside 100 units, no far range. Heard
        // outdoors (PLAIN, 1.49 s) as on rm05, 100 m and 165 m away
        let v = Volume::UNLISTED;
        let room = Room { decay_time: 1.49, ..Room::OFF };
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let send = |d: f32| mix_of(ear, [0.0, 0.0, d], 1.0, v.min, v.max, false, Some(room), Render::NEUTRAL).send;
        let near = send(50.0);
        assert_eq!(near, 1.0);
        let (far, farther) = (db(send(10_000.0) / near), db(send(16_500.0) / near));
        println!("unlisted send: 100 m {far:.2} dB, 165 m {farther:.2} dB");
        assert!((far - -11.37).abs() < 0.05, "{far}");
        assert!((farther - -18.82).abs() < 0.05, "{farther}");
    }

    #[test]
    fn a_shot_upstairs_sends_less_to_the_yard_than_one_beside_the_listener() {
        // cl01: a shot (range 1000 to 10000 units) in an upstairs room, 4448 units from a
        // listener in the yard (CITY, 1.49 s), the portals between leaving 0.562 of its send
        let room = Room { decay_time: 1.49, ..Room::OFF };
        let way = Render { send: 0.562, ..Render::NEUTRAL };
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let send = |d: f32| mix_of(ear, [0.0, 0.0, d], 1.0, 1000.0, 10_000.0, false, Some(room), way).send;
        let near = send(500.0);
        assert!((near - 0.562).abs() < 1e-6, "{near}");
        let fall = db(send(4448.0) / near);
        println!("upstairs shot send: {fall:.2} dB below a near one");
        assert!((fall - -2.96).abs() < 0.05, "{fall}");
    }

    #[test]
    fn with_no_room_the_send_falls_as_in_the_default_environment() {
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let at = [0.0, 0.0, 3000.0];
        let none = mix_of(ear, at, 1.0, 100.0, f32::INFINITY, false, None, Render::NEUTRAL);
        let generic = Room { decay_time: DEFAULT_DECAY_TIME, ..Room::OFF };
        let some = mix_of(ear, at, 1.0, 100.0, f32::INFINITY, false, Some(generic), Render::NEUTRAL);
        assert_eq!(DEFAULT_DECAY_TIME, 1.49);
        assert_eq!(none.send, some.send);
        assert!(none.send < 1.0);
        // The environment's own rolloff comes on top of it
        let rolled = mix_of(ear, at, 1.0, 100.0, f32::INFINITY, false, Some(Room { room_rolloff: 1.0, ..generic }), Render::NEUTRAL);
        assert!((rolled.send - some.send * send_gain(3000.0, 100.0, f32::INFINITY, 1.0)).abs() < 1e-6);
    }

    #[test]
    fn a_sound_pitches_down_as_it_recedes_and_up_as_it_closes() {
        assert_eq!(doppler_pitch(0.0), 1.0);
        assert!(doppler_pitch(1000.0) < 1.0 && doppler_pitch(-1000.0) > 1.0);
        assert!((doppler_pitch(SPEED_OF_SOUND) - 0.5).abs() < 1e-6);
        assert!(doppler_pitch(-1e9) <= 2.0 && doppler_pitch(1e9) >= 0.5);
    }

    #[test]
    fn the_mix_follows_the_emitter_and_the_listener() {
        let at = [0.0, 0.0, 200.0];
        let ahead = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let m = mix_of(ahead, at, 0.5, 100.0, 1000.0, false, None, Render::NEUTRAL);
        // Ahead: both ears, the sound's own distance law (100/200)
        assert!((m.left - 0.25).abs() < 1e-4 && (m.right - 0.25).abs() < 1e-4, "{m:?}");
        // and all of it to the room, less what the reverb's decay takes off at its distance
        let auto = room_auto_gain(200.0, 100.0, 1000.0, DEFAULT_DECAY_TIME);
        assert!((m.send - 0.5 * auto).abs() < 1e-6, "{m:?}");
        // The listener turns so that its right is away from the sound: the sound is on its left
        let turned = Listener { pos: [0.0; 3], right: [0.0, 0.0, -1.0], forward: [1.0, 0.0, 0.0] };
        let m = mix_of(turned, at, 0.5, 100.0, 1000.0, false, None, Render::NEUTRAL);
        assert!(m.left > 0.3 && m.right < 1e-4, "{m:?}");
        // Turned the other way, it is on its right
        let other = Listener { pos: [0.0; 3], right: [0.0, 0.0, 1.0], forward: [-1.0, 0.0, 0.0] };
        let m = mix_of(other, at, 0.5, 100.0, 1000.0, false, None, Render::NEUTRAL);
        assert!(m.right > 0.3 && m.left < 1e-4, "{m:?}");
        // The emitter moves out of range: nothing, direct or sent
        let m = mix_of(ahead, [0.0, 0.0, 2000.0], 0.5, 100.0, 1000.0, false, None, Render::NEUTRAL);
        assert_eq!((m.left, m.right, m.send), (0.0, 0.0, 0.0));
        // What is in the way muffles the highs and the send, and leaves the lows
        let way = Render { hf: 0.1, lf: 0.8, send: 0.5, volume: 1.0 };
        let m = mix_of(ahead, at, 0.5, 100.0, 1000.0, false, None, way);
        assert_eq!((m.hf, m.lf), (0.1, 0.8));
        assert!((m.send - 0.25 * auto).abs() < 1e-6, "{m:?}");
    }

    #[test]
    fn the_volume_a_sound_keeps_through_portals_goes_through_the_curve_for_the_direct_path_and_the_send() {
        let at = [0.0, 0.0, 200.0];
        let ahead = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let whole = mix_of(ahead, at, 0.5, 100.0, 1000.0, false, None, Render::NEUTRAL);
        // Half of its volume is (1/2)^2.5 of its gain, both heard and sent
        let half = mix_of(ahead, at, 0.5, 100.0, 1000.0, false, None, Render { volume: 0.5, ..Render::NEUTRAL });
        let k = volume_gain(50.0);
        assert!((k - 0.5f32.powf(2.5)).abs() < 0.01, "{k}");
        assert!((half.left - whole.left * k).abs() < 1e-6 && (half.right - whole.right * k).abs() < 1e-6);
        assert!((half.send - whole.send * k).abs() < 1e-6);
        // Not heard at all: nothing, whatever else
        let muted = mix_of(ahead, at, 0.5, 100.0, 1000.0, false, None, Render::MUTED);
        assert_eq!((muted.left, muted.right, muted.send), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_headless_run_says_how_the_level_mixes_each_voice_once() {
        let dir = std::env::temp_dir().join(format!("rr-snd-mix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = [0i16, 1000, -1000, 0].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wav = Vec::new();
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
        std::fs::write(dir.join("soundvol.txt"), "T.WAV 100 100 1000\n").unwrap();
        let mut snd = Sound::open_as(dir.clone(), true, true).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        snd.play_at("t.wav", [0.0, 0.0, 200.0], ear, 1.0);
        // The level is asked the sound's place and its range
        let asked = std::cell::Cell::new(None);
        snd.update_voices(ear, &|_| None, &|at, near, far, _| { asked.set(Some((at, near, far))); Render { volume: 0.0, ..Render::NEUTRAL } });
        assert_eq!(asked.get(), Some(([0.0, 0.0, 200.0], 100.0, 1000.0)));
        assert!(snd.voices[0].logged);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // A 3D voice: two channels through gains that can be changed while it plays
    #[test]
    fn a_live_voice_takes_new_gains_while_it_plays_and_feeds_the_room() {
        let two = std::num::NonZero::new(2u16).unwrap();
        let rate = std::num::NonZero::new(8000u32).unwrap();
        let control = Arc::new(VoiceControl::new());
        control.set(Mix { left: 1.0, right: 0.0, send: 0.5, lf: 1.0, hf: 1.0 });
        let sends = Arc::new(SendBus::default());
        let buf = SamplesBuffer::new(two, rate, vec![1.0f32; 20_000]);
        let mut v = Spatial::new(buf, control.clone(), sends.clone());
        let first: Vec<f32> = v.by_ref().take(2000).collect();
        assert!(first.iter().step_by(2).all(|&x| (x - 1.0).abs() < 1e-5), "left at 1");
        assert!(first.iter().skip(1).step_by(2).all(|&x| x == 0.0), "right at 0");
        // What it sent: half of the signal in each channel
        assert!((sends.take(0) - 1000.0 * 0.5).abs() < 1.0);
        // The emitter swings round to the right ear
        control.set(Mix { left: 0.0, right: 1.0, send: 0.0, lf: 1.0, hf: 1.0 });
        let later: Vec<f32> = v.by_ref().take(4000).collect();
        let (l, r) = (later[later.len() - 2], later[later.len() - 1]);
        assert!(l < 0.01 && r > 0.99, "{l} {r}");
        // The move is smooth, not a click
        let step = later.windows(4).map(|w| (w[2] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(step < 0.05, "{step}");
    }

    /// What takes the send bus once a frame on the mixer, as the room's reverb does, and keeps it
    struct TakesTheSends {
        bus: Arc<SendBus>,
        got: Arc<std::sync::Mutex<Vec<f32>>>,
        rate: rodio::SampleRate,
        channel: usize,
    }

    impl Iterator for TakesTheSends {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            let ch = self.channel;
            self.channel = (ch + 1) % 2;
            if ch == 0 {
                self.got.lock().unwrap().push(self.bus.take(0) + self.bus.take(1));
            }
            Some(0.0)
        }
    }

    impl Source for TakesTheSends {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> rodio::ChannelCount { std::num::NonZero::new(2).unwrap() }
        fn sample_rate(&self) -> rodio::SampleRate { self.rate }
        fn total_duration(&self) -> Option<std::time::Duration> { None }
    }

    // The game's sounds are at 22050 Hz and the bus at the device's rate. The room must get the
    // sound on every frame of the bus: one that gets it on some frames and nothing on the rest
    // hears it chopped, and its echo buzzes.
    #[test]
    fn the_room_is_sent_a_sound_on_every_frame_of_the_bus_whatever_the_sounds_own_rate() {
        let two = std::num::NonZero::new(2u16).unwrap();
        let mono = std::num::NonZero::new(1u16).unwrap();
        for sound_rate in [11_025u32, 22_050, 44_100] {
            let bus_rate = std::num::NonZero::new(48_000u32).unwrap();
            let (bus, mut mixed) = rodio::mixer::mixer(two, bus_rate);
            let sends = Arc::new(SendBus::default());
            let got = Arc::new(std::sync::Mutex::new(Vec::new()));
            bus.add(TakesTheSends { bus: sends.clone(), got: got.clone(), rate: bus_rate, channel: 0 });
            let control = Arc::new(VoiceControl::new());
            control.set(Mix { left: 1.0, right: 1.0, send: 1.0, lf: 1.0, hf: 1.0 });
            // One second of a steady signal
            let buf = SamplesBuffer::new(mono, std::num::NonZero::new(sound_rate).unwrap(), vec![1.0f32; sound_rate as usize]);
            let player = Player::connect_new(&bus);
            player.append(spatial_voice(buf, control, sends, (two, bus_rate), None));
            // Three quarters of a second of the bus
            for _ in 0..2 * 36_000 {
                mixed.next();
            }
            let got = got.lock().unwrap();
            // The middle of it, clear of the start
            let middle = &got[12_000..30_000];
            let empty = middle.iter().filter(|v| v.abs() < 1e-3).count();
            assert_eq!(empty, 0, "at {sound_rate} Hz the room got nothing on {empty} of {} frames", middle.len());
            // Each frame is the steady signal from both ears, once
            assert!(middle.iter().all(|v| (v - 2.0).abs() < 0.05), "at {sound_rate} Hz: {:?}", &middle[..8]);
        }
    }

    #[test]
    fn the_rooms_reverb_is_set_from_the_listeners_room_and_nothing_without_the_table() {
        let mut snd = headless();
        // No table: the room is noted and there is no reverb
        snd.presets = Presets::default();
        snd.set_room(Some(2), true);
        assert!(snd.reverb().is_none() && !snd.has_presets());
        snd.presets = Presets::parse("[ROOM]\ngain = 0.5\ngain_hf = 0.8\ndecay_time = 0.4\nroom_rolloff = 0.5\n[HALLWAY]\ngain = 0.4\ngain_hf = 0.7\ndecay_time = 1.2\n");
        assert!(snd.has_presets());
        // The same room again changes nothing; a new table is read when the room next changes
        snd.set_room(Some(2), true);
        assert!(snd.reverb().is_none());
        snd.set_room(Some(12), true);
        assert_eq!(snd.reverb().map(|r| r.decay_time), Some(1.2));
        snd.set_room(Some(2), true);
        assert_eq!(snd.reverb().map(|r| (r.decay_time, r.room_rolloff)), Some((0.4, 0.5)));
        // A room the mission names nothing for, and the setting off, are neutral
        snd.set_room(None, true);
        assert!(snd.reverb().is_none());
        snd.set_room(Some(2), false);
        assert!(snd.reverb().is_none());
        snd.set_room(Some(2), true);
        assert!(snd.reverb().is_some());
        snd.set_room(Some(2), false);
        assert!(snd.reverb().is_none());
        // A preset the table lacks (CAVE, 8) is neutral
        snd.set_room(Some(8), true);
        assert!(snd.reverb().is_none());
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
        let mut snd = Sound::open_as(dir.clone(), true, true).expect("a headless sound");
        assert!(snd.log && snd.device.is_none());
        let at_ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        snd.play("t.wav", 1.0);
        // Half of the near range, so full: 0.5 from soundvol
        snd.play_at("t.wav", [0.0, 0.0, 50.0], at_ear, 1.0);
        // At 400 units: 100/400 of it
        snd.play_at("t.wav", [0.0, 0.0, 400.0], at_ear, 1.0);
        // Out of range: nothing starts
        snd.play_at("t.wav", [0.0, 0.0, 1200.0], at_ear, 1.0);
        assert_eq!(snd.started, 3);
        assert_eq!(snd.voices_playing(), 2, "a headless run has no one to hear them, but they hold their places");
        assert_eq!(snd.range_of("T.wav"), (0.5, 100.0, 1000.0));
        // A sound with no line in soundvol.txt is played as asked, with no range
        assert_eq!(snd.range_of("other.wav").0, 1.0);
        assert_eq!(snd.range_of("other.wav").1, 100.0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_volume_lines() {
        let v = parse_volumes("F_TWINT1.WAV 15 200 500\nbad line\n\nC_SB5K3.WAV 100 1000 10000\n");
        assert_eq!(v.len(), 2);
        let f = v["f_twint1.wav"];
        assert_eq!((f.gain, f.min, f.max), (0.15, 200.0, 500.0));
    }

    #[test]
    fn a_sound_is_aimed_by_where_it_is_from_the_listeners_head() {
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
        let ahead = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let (dir, metres) = aim_of(ahead, [0.0, 0.0, 300.0]);
        assert!(near(dir, [0.0, 0.0, 1.0]) && (metres - 3.0).abs() < 1e-5, "{dir:?} {metres}");
        assert!(near(aim_of(ahead, [-200.0, 0.0, 0.0]).0, [-1.0, 0.0, 0.0]), "left");
        assert!(near(aim_of(ahead, [200.0, 0.0, 0.0]).0, [1.0, 0.0, 0.0]), "right");
        assert!(near(aim_of(ahead, [0.0, 0.0, -200.0]).0, [0.0, 0.0, -1.0]), "behind");
        assert!(near(aim_of(ahead, [0.0, 500.0, 0.0]).0, [0.0, 1.0, 0.0]), "above");
        // Turned to face along x (the right then along -z): what is along x is ahead, along z on the left
        let turned = Listener { pos: [0.0; 3], right: [0.0, 0.0, -1.0], forward: [1.0, 0.0, 0.0] };
        assert!(near(aim_of(turned, [100.0, 0.0, 0.0]).0, [0.0, 0.0, 1.0]));
        assert!(near(aim_of(turned, [0.0, 0.0, 100.0]).0, [-1.0, 0.0, 0.0]));
        // Looking straight up: what is above is ahead, and what was ahead is below the chin
        let up = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 1.0, 0.0] };
        assert!(near(aim_of(up, [0.0, 100.0, 0.0]).0, [0.0, 0.0, 1.0]));
        assert!(near(aim_of(up, [0.0, 0.0, 100.0]).0, [0.0, -1.0, 0.0]));
    }

    /// A click in both channels of frame 4, through a voice at `at` from a listener looking ahead,
    /// heard through `binaural` or panned: the left and the right ear
    fn click_heard(at: [f32; 3], binaural: Option<Binaural>) -> (Vec<f32>, Vec<f32>) {
        let two = std::num::NonZero::new(2u16).unwrap();
        let rate = std::num::NonZero::new(48_000u32).unwrap();
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let control = Arc::new(VoiceControl::new());
        control.set(mix_of(ear, at, 1.0, 1000.0, 10000.0, false, None, Render::NEUTRAL));
        control.set_aim(aim_of(ear, at));
        let mut click = vec![0.0f32; 2 * 64];
        click[8] = 1.0;
        click[9] = 1.0;
        let out: Vec<f32> = Spatial::new(SamplesBuffer::new(two, rate, click), control, Arc::new(SendBus::default())).through(binaural).collect();
        (out.iter().step_by(2).copied().collect(), out.iter().skip(1).step_by(2).copied().collect())
    }

    fn onset(v: &[f32]) -> usize {
        v.iter().position(|x| x.abs() > 1e-4).unwrap_or(usize::MAX)
    }

    #[test]
    fn with_3d_headphone_sound_a_click_from_the_left_is_louder_and_sooner_in_the_left_ear() {
        let set = Arc::new(HrtfSet::parse(&crate::hrtf::tests::hand_made(48000)).unwrap());
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let at = [-500.0, 0.0, 0.0];
        let (dir, metres) = aim_of(ear, at);
        let (l, r) = click_heard(at, Some(Binaural::new(set.clone(), dir, metres)));
        assert_eq!((onset(&l), onset(&r)), (4, 6), "the far ear two samples later");
        let energy = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&l) > 4.0 * energy(&r), "{} against {}", energy(&l), energy(&r));
        // At the sound's own gain: the pan's two gains (all in the left, at the square root of 2)
        // become the one the near ear's response of 1 is heard at
        assert!((l[4] - 1.0).abs() < 1e-3, "{}", l[4]);
        // From the right, the other way round
        let at = [500.0, 0.0, 0.0];
        let (dir, metres) = aim_of(ear, at);
        let (l, r) = click_heard(at, Some(Binaural::new(set, dir, metres)));
        assert_eq!((onset(&l), onset(&r)), (6, 4));
    }

    #[test]
    fn without_the_data_set_3d_sounds_are_panned_as_before() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_hrtf(dir.path(), 48_000, false).is_none());
        let mut snd = headless();
        snd.hrtf = None;
        assert!(snd.hrtf_on, "on by default, as the game ships");
        assert!(!snd.binaural(), "nothing to hear them through");
        snd.hrtf = Some(Arc::new(HrtfSet::parse(&crate::hrtf::tests::hand_made(44_100)).unwrap()));
        assert!(snd.binaural());
        snd.hrtf_on = false;
        assert!(!snd.binaural(), "the setting off");
        // Panned: all in the left ear, at once, at the pan's gain
        let (l, r) = click_heard([-500.0, 0.0, 0.0], None);
        assert_eq!(onset(&l), 4);
        assert!((l[4] - std::f32::consts::SQRT_2).abs() < 1e-3 && r.iter().all(|x| x.abs() < 1e-4), "{} {:?}", l[4], &r[..8]);
    }

    /// Not a check: a pair of recordings for listening on headphones, into the folder
    /// `RR_HRTF_AB` names (nothing without it). A click four times a second goes round the
    /// listener's head, clockwise from ahead, once every four seconds, twice, 2 m away at ear
    /// height: panned between the ears (`pan.wav`) and through the ears' responses in
    /// `addons/hrtf` (`hrtf.wav`), at the same gain. Then the frag grenade's blast
    /// (`C_GRFRAG.WAV` from the game's `data/sound`, brought to the rate as the game loads it) a
    /// metre away straight ahead, panned (`frag_pan.wav`) and through the responses at 0, 30 and 60
    /// degrees below ear level, as it is (`frag_e0.wav`, `frag_e-30.wav`, `frag_e-60.wav`) and
    /// with `hrtf_low_angle` at its default (`frag_e-30_low.wav` and so on). Run with `--ignored`.
    #[test]
    #[ignore]
    fn write_the_headphone_ab_pair() {
        let Some(out) = std::env::var_os("RR_HRTF_AB").map(PathBuf::from) else { return };
        let rate = 48_000u32;
        let (path, set) = HrtfSet::load(Path::new(crate::hrtf::DIR), rate).expect("a data set in addons/hrtf");
        println!("hrtf: {}", path.display());
        let set = Arc::new(set);
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        let place = |frame: usize| {
            let a = std::f32::consts::TAU * frame as f32 / (4 * rate) as f32;
            [200.0 * a.sin(), 0.0, 200.0 * a.cos()]
        };
        // The click: 3 ms of noise dying away, the same each time
        let mut seed = 0x1234_5678u32;
        let click: Vec<f32> = (0..rate as usize * 3 / 1000).map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * (-(i as f32) / 30.0).exp()
        }).collect();
        let frames = 8 * rate as usize;
        let (dir, metres) = aim_of(ear, place(0));
        let mut b = Binaural::new(set.clone(), dir, metres);
        let (mut pan, mut hrtf) = (Vec::with_capacity(frames * 2), Vec::with_capacity(frames * 2));
        for f in 0..frames {
            let x = click.get(f % (rate as usize / 4)).copied().unwrap_or(0.0) * 0.5;
            let at = place(f);
            let d = distance(at, ear.pos);
            let (l, r) = pan_gains([at[0] / d, at[1] / d, at[2] / d], ear.right);
            pan.extend([x * l, x * r]);
            if f % STEER_EVERY as usize == 0 {
                let (dir, metres) = aim_of(ear, at);
                b.steer(dir, metres);
            }
            hrtf.extend(b.process(x));
        }
        std::fs::create_dir_all(&out).unwrap();
        let write = |name: &str, samples: &[f32]| {
            let data: Vec<u8> = samples.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
            let mut wav = Vec::new();
            wav.extend(b"RIFF");
            wav.extend((36 + data.len() as u32).to_le_bytes());
            wav.extend(b"WAVEfmt ");
            wav.extend(16u32.to_le_bytes());
            wav.extend(1u16.to_le_bytes());
            wav.extend(2u16.to_le_bytes());
            wav.extend(rate.to_le_bytes());
            wav.extend((rate * 4).to_le_bytes());
            wav.extend(4u16.to_le_bytes());
            wav.extend(16u16.to_le_bytes());
            wav.extend(b"data");
            wav.extend((data.len() as u32).to_le_bytes());
            wav.extend(data);
            std::fs::write(out.join(name), wav).unwrap();
        };
        write("pan.wav", &pan);
        write("hrtf.wav", &hrtf);
        let peak = |v: &[f32]| v.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        println!("hrtf: wrote pan.wav (peak {:.3}) and hrtf.wav (peak {:.3}) to {}", peak(&pan), peak(&hrtf), out.display());
        // The frag's blast at the feet
        let data = std::env::var_os("RR_DATA").map_or_else(|| PathBuf::from("data"), PathBuf::from).join("sound");
        let frag = crate::util::find_path(&data, "C_GRFRAG.WAV").and_then(|p| load_wav(&p)).expect("C_GRFRAG.WAV in the game's data/sound");
        let frag = at_rate(frag, std::num::NonZero::new(rate).unwrap());
        let channels = frag.channels().get() as usize;
        let mono: Vec<f32> = frag.collect::<Vec<f32>>().chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32 * 0.5).collect();
        let (l, r) = pan_gains([0.0, 0.0, 1.0], ear.right);
        let tail = vec![0.0f32; rate as usize / 2];
        let panned: Vec<f32> = mono.iter().chain(&tail).flat_map(|&x| [x * l, x * r]).collect();
        write("frag_pan.wav", &panned);
        for below in [0, 30, 60] {
            let e = -(below as f32).to_radians();
            let dir = [0.0, e.sin(), e.cos()];
            for (suffix, low_angle) in [("", HRTF_LOW_ANGLE_ORIGINAL), ("_low", HRTF_LOW_ANGLE)] {
                let mut b = Binaural::new(set.clone(), hrtf_direction(dir, low_angle), 1.0);
                let heard: Vec<f32> = mono.iter().chain(&tail).flat_map(|&x| b.process(x)).collect();
                let name = if below == 0 { format!("frag_e0{suffix}.wav") } else { format!("frag_e-{below}{suffix}.wav") };
                println!("hrtf: wrote {name} (peak {:.3})", peak(&heard));
                write(&name, &heard);
            }
        }
    }

    fn elevation_deg(d: [f32; 3]) -> f32 {
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        (d[1] / len).asin().to_degrees()
    }

    fn azimuth_deg(d: [f32; 3]) -> f32 {
        d[0].atan2(d[2]).to_degrees()
    }

    #[test]
    fn the_ears_take_a_low_sound_no_lower_than_the_setting_says_and_keep_its_azimuth() {
        // 60 degrees below ear level, 45 degrees to the right
        let (e, a) = (-60.0f32.to_radians(), 45.0f32.to_radians());
        let low = [e.cos() * a.sin(), e.sin(), e.cos() * a.cos()];
        let d = hrtf_direction(low, 20.0);
        assert!((elevation_deg(d) + 20.0).abs() < 0.01, "{}", elevation_deg(d));
        assert!((azimuth_deg(d) - 45.0).abs() < 0.01, "{}", azimuth_deg(d));
        assert!(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - 1.0).abs() < 1e-5, "a unit direction");
        // Straight down: as low as allowed, ahead (the azimuth the responses take for it)
        let d = hrtf_direction([0.0, -1.0, 0.0], 20.0);
        assert!((elevation_deg(d) + 20.0).abs() < 0.01 && azimuth_deg(d).abs() < 0.01, "{d:?}");
        // At or above the limit, and above ear level: as it is
        let at_limit = [0.0, -(15.0f32.to_radians().sin()), 15.0f32.to_radians().cos()];
        assert_eq!(hrtf_direction(at_limit, 20.0), at_limit);
        assert_eq!(hrtf_direction([0.3, 0.8, 0.52], 20.0), [0.3, 0.8, 0.52]);
        // At 90, no limit: every direction as it is
        assert_eq!(hrtf_direction(low, HRTF_LOW_ANGLE_ORIGINAL), low);
        assert_eq!(hrtf_direction([0.0, -1.0, 0.0], HRTF_LOW_ANGLE_ORIGINAL), [0.0, -1.0, 0.0]);
    }

    #[test]
    fn a_3d_voice_is_aimed_for_the_ears_no_lower_than_the_setting_says() {
        let dir = std::env::temp_dir().join(format!("rr-snd-lowangle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("g.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        assert_eq!(snd.hrtf_low_angle, HRTF_LOW_ANGLE, "the setting's own value by default");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        // A blast at the feet, a metre ahead: 60 degrees below ear level
        let feet = [0.0, -100.0 * 3.0f32.sqrt(), 100.0];
        snd.hrtf_low_angle = 20.0;
        snd.play_3d(Class::Ambient, "g.wav", feet, None, ear, 1.0);
        let (d, metres) = snd.voices[0].control.aim();
        assert!((elevation_deg(d) + 20.0).abs() < 0.01, "{}", elevation_deg(d));
        assert!((metres - 2.0).abs() < 1e-3, "the distance is kept: {metres}");
        // Each frame's new aim is taken the same way
        snd.update_voices(ear, &|_| None, &|_, _, _, _| Render::NEUTRAL);
        assert!((elevation_deg(snd.voices[0].control.aim().0) + 20.0).abs() < 0.01);
        // At 90, no limit: the aim is where the sound is
        snd.hrtf_low_angle = HRTF_LOW_ANGLE_ORIGINAL;
        snd.update_voices(ear, &|_| None, &|_, _, _, _| Render::NEUTRAL);
        assert_eq!(snd.voices[0].control.aim(), aim_of(ear, feet));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sound_is_loaded_at_the_bus_rate_once_at_the_same_length() {
        let dir = std::env::temp_dir().join(format!("rr-snd-rate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let samples: Vec<i16> = (0..8000).map(|n| ((n as f32 * 0.3).sin() * 8000.0) as i16).collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wav = Vec::new();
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
        std::fs::write(dir.join("s.wav"), &wav).unwrap();
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let bus = snd.bus_format.1;
        let buf = snd.load("s.wav").unwrap();
        assert_eq!(buf.sample_rate(), bus, "brought to the bus's rate");
        assert_eq!(buf.channels().get(), 1);
        let seconds = buf.total_duration().unwrap().as_secs_f32();
        assert!((seconds - 1.0).abs() < 1e-3, "{seconds}");
        // Played faster (a radio speaker's rate): also at the bus's rate, shorter by as much
        let fast = snd.load_at_speed("s.wav", 1.25).unwrap();
        assert_eq!(fast.sample_rate(), bus);
        let seconds = fast.total_duration().unwrap().as_secs_f32();
        assert!((seconds - 0.8).abs() < 1e-3, "{seconds}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A mono wav of `seconds` of a 220 Hz sine at `rate`
    fn write_tone(path: &std::path::Path, rate: u32, seconds: f32) {
        write_tone_at(path, rate, seconds, 220.0);
    }

    /// A mono wav of `seconds` of a `hz` sine at `rate`
    fn write_tone_at(path: &std::path::Path, rate: u32, seconds: f32, hz: f32) {
        let samples: Vec<i16> = (0..(rate as f32 * seconds) as usize).map(|n| ((std::f64::consts::TAU * hz as f64 * n as f64 / rate as f64).sin() * 8000.0) as i16).collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + data.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(&data);
        std::fs::write(path, &wav).unwrap();
    }

    // A level's long loops (rain, a generator) are made ready while the level loads: moving into
    // their rooms during play converts nothing on the game's thread
    #[test]
    fn a_levels_ambience_is_ready_before_play_and_a_room_change_converts_nothing() {
        let dir = std::env::temp_dir().join(format!("rr-snd-prepare-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // As long as RM17's rain and BHD3's generator loop
        write_tone(&dir.join("l_rain1.wav"), 22050, 9.67);
        write_tone(&dir.join("a_mogloop.wav"), 22050, 23.23);
        write_tone(&dir.join("a_crikt.wav"), 22050, 0.5);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let def = crate::ambience::parse("AMBIENT_LOOPS\n  l_rain1.wav\n    1 50\n  a_mogloop.wav\n    888 80\nAMBIENT_SPOT_SOUNDS\n  1 0 0\n    a_crikt.wav 10 20\nend\n");
        assert_eq!(def.loops.len(), 2, "{def:?}");
        let start = std::time::Instant::now();
        snd.prepare(&def.sounds());
        println!("prepare: 9.67 s and 23.23 s loops and a spot sound at 22050 Hz: {:.1} ms while the level loads", start.elapsed().as_secs_f64() * 1e3);
        let before = snd.conversions;
        let mut amb = crate::ambience::Ambience::new(def);
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        amb.update(&mut snd, Some("1"), &["1"], ear, 0.0, 0.1);
        amb.update(&mut snd, Some("888"), &["888"], ear, 10.0, 0.1);
        amb.update(&mut snd, Some("1"), &["1"], ear, 20.0, 0.1);
        assert_eq!(snd.conversions, before, "nothing converted while playing");
        assert!(snd.started >= 3, "the loops and a spot sound started: {}", snd.started);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_loop_is_converted_round_its_join_and_kept_apart_from_the_one_shot() {
        let dir = std::env::temp_dir().join(format!("rr-snd-loopjoin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 2205 Hz for a second: whole cycles, a seamless loop
        write_tone_at(&dir.join("l.wav"), 22050, 1.0, 2205.0);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let once: Vec<f32> = snd.load("l.wav").unwrap().collect();
        let looped: Vec<f32> = snd.load_loop("l.wav").unwrap().collect();
        assert_eq!(once.len(), looped.len());
        // Its last samples run on into its first as the tone does; the one-shot's are pulled
        // toward the silence after it
        let rate = snd.bus_format.1.get() as f32;
        let tone = |n: usize| (std::f64::consts::TAU * 2205.0 * n as f64 / rate as f64).sin() as f32 * 8000.0 / 32768.0;
        let off = |v: &[f32]| (v.len() - 24..v.len()).chain(0..24).map(|n| (v[n] - tone(n)).abs()).fold(0.0f32, f32::max);
        assert!(off(&looped) < 2e-3, "the loop is off by {}", off(&looped));
        assert!(off(&once) > 1e-2, "the one-shot is off by only {}", off(&once));
        let made = snd.conversions;
        snd.load_loop("l.wav");
        snd.load("l.wav");
        assert_eq!(snd.conversions, made, "both kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // The game's sound (`stream`): a line at a speaker's pitch is neither read nor converted on the thread that
    // asks for it. It starts at once, as long as ever, and its samples are the ones made on that thread
    #[test]
    fn a_streaming_sound_converts_nothing_on_the_asking_thread_and_plays_the_same_samples() {
        let dir = std::env::temp_dir().join(format!("rr-snd-stream-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("english")).unwrap();
        write_tone(&dir.join("english/tm_stat.wav"), 22050, 1.0);
        let mut here = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let mut aside = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        aside.stream();
        for speed in [1.0f32, 1.03, 0.95] {
            let want: Vec<f32> = here.load_at_speed("english/tm_stat.wav", speed).unwrap().collect();
            let got = aside.load_at_speed("English/TM_STAT.wav", speed).unwrap();
            assert_eq!(got.seconds(), here.load_at_speed("english/tm_stat.wav", speed).unwrap().seconds(), "{speed}");
            while !got.ready() {
                std::thread::yield_now();
            }
            assert_eq!(got.collect::<Vec<f32>>(), want, "{speed}");
        }
        assert_eq!(aside.duration("english/tm_stat.wav"), here.duration("english/tm_stat.wav"));
        aside.play_as_at_rate(Class::Radio, "english/tm_stat.wav", 1.0, 1.1);
        assert_eq!((aside.started, aside.conversions), (1, 0));
        assert!(aside.load("none.wav").is_none(), "a file there is not stays missing");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_speakers_rate_out_of_bounds_plays_at_the_lines_own_rate() {
        let dir = std::env::temp_dir().join(format!("rr-snd-speed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_tone(&dir.join("s.wav"), 22050, 1.0);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let own = snd.load("s.wav").unwrap().total_duration().unwrap().as_secs_f32();
        let made = snd.conversions;
        // A mod's pitch of 1 (a thousandth of the rate) or of a million
        for speed in [0.001f32, 1000.0] {
            let b = snd.load_at_speed("s.wav", speed).unwrap();
            assert!((b.total_duration().unwrap().as_secs_f32() - own).abs() < 1e-3, "{speed}");
        }
        assert_eq!(snd.conversions, made, "nothing converted for them");
        // Within the bounds it is pitched
        let b = snd.load_at_speed("s.wav", SPEED_RANGE.1).unwrap();
        assert!((b.total_duration().unwrap().as_secs_f32() - own / SPEED_RANGE.1).abs() < 1e-3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_blast_carrying_its_room_is_asked_its_way_from_that_room() {
        let dir = std::env::temp_dir().join(format!("rr-snd-room-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_wav(&dir.join("b.wav"), 8000);
        let mut snd = Sound::open_as(dir.clone(), true, false).expect("a headless sound");
        let ear = Listener { pos: [0.0; 3], right: [1.0, 0.0, 0.0], forward: [0.0, 0.0, 1.0] };
        snd.play_at_in_room("b.wav", [0.0, 0.0, 100.0], Some(9), ear, 1.0);
        snd.play_at("b.wav", [0.0, 0.0, 100.0], ear, 1.0);
        let asked = std::cell::RefCell::new(Vec::new());
        snd.update_voices(ear, &|_| None, &|_, _, _, own| { asked.borrow_mut().push(own); Render::NEUTRAL });
        assert_eq!(asked.into_inner(), vec![Some(9), None]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
