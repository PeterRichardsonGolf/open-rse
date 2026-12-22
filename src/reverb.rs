//! The room reverb: one send bus the 3D sounds add to, and one reverb that turns it into the
//! room's echo, following the meaning of the standard environment parameters:
//! - `room` is the level of all of the echo (at low frequencies), `room_hf` its level above the
//!   high-frequency reference;
//! - the early reflections start `reflections_delay` after the sound, and their energy in each ear
//!   is `(room * reflections)^2` of the sound's;
//! - the late echo starts `reverb_delay` after them, its energy in each ear is `(room * reverb)^2`
//!   of the sound's, and it falls 60 dB in `decay_time` (in `decay_time * decay_hf_ratio` at the
//!   high-frequency reference).
//!
//! The late echo is a feedback network of sixteen delay lines mixed by an energy-keeping matrix,
//! with all-pass diffusers before it, so it builds up dense and smooth like a room's tail instead
//! of a few echoes that repeat at a pitch. Changing environment ramps the levels, so nothing
//! clicks.

use crate::eax::Room;
use rodio::{ChannelCount, SampleRate, Source};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// Ours: how many delay lines the late echo has (a power of two, for the mixing matrix). With
/// sixteen, each line's own round is a sixteenth of what an ear hears, too little to be a pitch
const N: usize = 16;
/// Ours: the late echo's line lengths in samples at 48 kHz, all prime, spread evenly (on a log
/// scale) from 24 to 72 ms, so that no two lines' echoes fall together and no period stands out
const LINES: [usize; N] = [1151, 1223, 1319, 1423, 1523, 1657, 1777, 1901, 2053, 2203, 2371, 2557, 2749, 2963, 3187, 3433];
/// Ours: the all-passes the late echo's input goes through first (samples at 48 kHz, prime),
/// which turn a click into a dense burst before it reaches the lines, and their coefficient. Short
/// and mild, so that they do not ring at their own period in a small room's short tail
const INPUT_DIFFUSERS: [usize; 5] = [41, 67, 107, 163, 241];
const INPUT_DIFFUSION: f32 = 0.5;
/// Ours: the signs with which the lines make the left and the right ear, and with which the input
/// goes into them. Each of the three is spread evenly over all of the mixing matrix's rows (the
/// matrix turns it into signs of one size), so no line's round is heard more than another's: the
/// same input in every line, say, would be summed by the matrix into one line, whose round would
/// then be heard as a pitch. The three are orthogonal, so the ears do not hear the same echo.
const LEFT: [f32; N] = [1.0, 1.0, 1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, 1.0, 1.0, -1.0, -1.0, -1.0, -1.0, 1.0];
const RIGHT: [f32; N] = [1.0, 1.0, 1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0];
const INTO: [f32; N] = [1.0, 1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0];
/// Ours: the early reflections, each ear's taps after the reflections delay (samples at 48 kHz)
/// and their relative gains; each ear's taps are scaled together to the reflections' energy
const LEFT_TAPS: [(usize, f32); 4] = [(0, 1.0), (197, 0.85), (431, 0.7), (691, 0.6)];
const RIGHT_TAPS: [(usize, f32); 4] = [(89, 1.0), (307, 0.85), (563, 0.7), (829, 0.6)];
/// Samples a parameter change takes at the least (10 ms at 48 kHz)
pub const QUICK_RAMP: u32 = 480;
/// The longest delay the pre-delay line needs
const MAX_DELAY: usize = 48_000;

/// The values the sample loop uses, ramped toward their targets
#[derive(Debug, Clone, Copy, PartialEq)]
struct Params {
    room: f32,
    room_hf: f32,
    /// The early reflections' level (each ear's taps together have an energy of 1)
    reflections: f32,
    /// The late echo's output gain: the reverb level, with the network's own gain taken out
    late: f32,
    /// Per line: the gain at low frequencies, and the one-pole damping that brings it to the
    /// high-frequency decay at the reference
    g_lo: [f32; N],
    damp: [f32; N],
}

/// A delay line read at a fixed distance behind its write head
#[derive(Debug, Clone)]
struct Delay {
    buf: Vec<f32>,
    at: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], at: 0 }
    }

    fn push(&mut self, x: f32) {
        self.at = (self.at + 1) % self.buf.len();
        self.buf[self.at] = x;
    }

    /// The sample written `d` samples ago (0: the last one)
    fn tap(&self, d: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.at + n - d.min(n - 1)) % n]
    }
}

/// A line that gives back what it was given exactly its length ago
#[derive(Debug, Clone)]
struct Line {
    buf: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(1)], at: 0 }
    }

    fn out(&self) -> f32 {
        self.buf[self.at]
    }

    fn put(&mut self, x: f32) {
        self.buf[self.at] = x;
        self.at = (self.at + 1) % self.buf.len();
    }

    fn len(&self) -> usize {
        self.buf.len()
    }
}

/// An all-pass: every frequency passes at the same level, each delayed by a different amount
#[derive(Debug, Clone)]
struct AllPass {
    line: Line,
    a: f32,
}

impl AllPass {
    fn new(len: usize, a: f32) -> Self {
        Self { line: Line::new(len), a }
    }

    fn run(&mut self, x: f32) -> f32 {
        let d = self.line.out();
        let v = x + self.a * d;
        self.line.put(v);
        d - self.a * v
    }
}

/// The reverb, at one sample rate
#[derive(Debug, Clone)]
pub struct Reverb {
    rate: f32,
    cur: Params,
    target: Params,
    ramp: f32,
    /// Samples from the input to the first reflection and to the late reverb
    early_delay: usize,
    late_delay: usize,
    /// The input after the room's high-frequency low-pass, its one-pole coefficient
    in_lp: f32,
    hf_coef: f32,
    pre: Delay,
    input: [AllPass; 5],
    lines: [Line; N],
    damp: [f32; N],
    left_taps: [(usize, f32); 4],
    right_taps: [(usize, f32); 4],
}

/// The one-pole low-pass coefficient for a corner at `hz`
fn coef(hz: f32, rate: f32) -> f32 {
    (-2.0 * std::f32::consts::PI * hz / rate).exp()
}

/// The one-pole coefficient `b` of a line filter `g_lo (1 - b) / (1 - b z^-1)` whose gain at `hz`
/// is `g_hf` (a line's high-frequency decay). 0 when the high frequencies decay no faster
fn damping(g_lo: f32, g_hf: f32, hz: f32, rate: f32) -> f32 {
    if g_lo <= 0.0 || g_hf >= g_lo {
        return 0.0;
    }
    let r = (g_hf / g_lo).powi(2);
    let c = (2.0 * std::f32::consts::PI * hz / rate).cos();
    let p = 1.0 - r * c;
    let q = 1.0 - r;
    ((p - (p * p - q * q).max(0.0).sqrt()) / q).clamp(0.0, 0.999)
}

/// Mixes the lines into each other keeping their energy: the Hadamard matrix over the square
/// root of its size
fn mix(y: &mut [f32; N]) {
    let mut h = 1;
    while h < N {
        for i in (0..N).step_by(2 * h) {
            for j in i..i + h {
                let (a, b) = (y[j], y[j + h]);
                y[j] = a + b;
                y[j + h] = a - b;
            }
        }
        h *= 2;
    }
    let k = 1.0 / (N as f32).sqrt();
    y.iter_mut().for_each(|v| *v *= k);
}

impl Reverb {
    pub fn new(rate: u32) -> Self {
        let zero = Params { room: 0.0, room_hf: 1.0, reflections: 0.0, late: 0.0, g_lo: [0.0; N], damp: [0.0; N] };
        let rate = rate.max(8000) as f32;
        let k = rate / 48_000.0;
        let at = |n: usize| ((n as f32 * k).round() as usize).max(1);
        let taps = |t: [(usize, f32); 4]| {
            let e = t.iter().map(|&(_, g)| g * g).sum::<f32>().sqrt();
            t.map(|(d, g)| ((d as f32 * k).round() as usize, g / e))
        };
        Self {
            rate,
            cur: zero,
            target: zero,
            ramp: QUICK_RAMP as f32,
            early_delay: 0,
            late_delay: 0,
            in_lp: 0.0,
            hf_coef: coef(5000.0, rate),
            pre: Delay::new(MAX_DELAY.max((0.2 * rate) as usize)),
            input: INPUT_DIFFUSERS.map(|n| AllPass::new(at(n), INPUT_DIFFUSION)),
            lines: LINES.map(|n| Line::new(at(n))),
            damp: [0.0; N],
            left_taps: taps(LEFT_TAPS),
            right_taps: taps(RIGHT_TAPS),
        }
    }

    /// How many samples a change of environment takes (at least `QUICK_RAMP`)
    pub fn set_ramp(&mut self, samples: u32) {
        self.ramp = samples.max(QUICK_RAMP) as f32;
    }

    /// Moves toward the environment `r` (the delays change at once, the levels over the ramp)
    pub fn set_target(&mut self, r: &Room) {
        let max = self.pre.buf.len() / 2;
        self.early_delay = ((r.reflections_delay * self.rate) as usize).min(max);
        self.late_delay = (((r.reflections_delay + r.reverb_delay) * self.rate) as usize).min(max);
        self.hf_coef = coef(r.hf_reference.max(1000.0), self.rate);
        let decay = r.decay_time.max(0.1);
        let rounds: [usize; N] = std::array::from_fn(|k| self.lines[k].len());
        let gain = |len: usize, t60: f32| 10f32.powf(-3.0 * len as f32 / (self.rate * t60));
        let g_lo = rounds.map(|n| gain(n, decay));
        // Over the whole tail the lines give out what they are given times g^2 + g^4 + ... =
        // g^2 / (1 - g^2), shared among the lines, and an ear takes one line's share of it: take
        // that out, so that the late echo's energy in each ear is the reverb level's
        let g2 = g_lo.iter().map(|g| g * g).sum::<f32>() / N as f32;
        let norm = (N as f32 * (1.0 - g2) / g2.max(1e-6)).sqrt();
        self.target = Params {
            room: r.room,
            room_hf: r.room_hf,
            reflections: r.reflections,
            late: r.reverb * norm,
            g_lo,
            damp: std::array::from_fn(|k| damping(g_lo[k], gain(rounds[k], decay * r.decay_hf_ratio.clamp(0.1, 2.0)), r.hf_reference.max(1000.0), self.rate)),
        };
    }

    /// The most a round of the late lines can give back of what went in, at any frequency (the
    /// mixing matrix keeps the energy; the line filters are largest at the lows). Under 1: every
    /// echo dies away
    pub fn loop_gain(&self) -> f32 {
        self.target.g_lo.iter().chain(&self.cur.g_lo).fold(0.0f32, |m, &g| m.max(g))
    }

    /// Jumps to the target at once
    pub fn settle(&mut self) {
        self.cur = self.target;
    }

    fn step_params(&mut self) {
        let k = 1.0 / self.ramp;
        let r = |c: &mut f32, t: f32| *c += (t - *c) * k;
        let t = self.target;
        r(&mut self.cur.room, t.room);
        r(&mut self.cur.room_hf, t.room_hf);
        r(&mut self.cur.reflections, t.reflections);
        r(&mut self.cur.late, t.late);
        for i in 0..N {
            r(&mut self.cur.g_lo[i], t.g_lo[i]);
            r(&mut self.cur.damp[i], t.damp[i]);
        }
    }

    /// One frame: the reverb's left and right for the send's `input` (already one channel)
    pub fn frame(&mut self, input: f32) -> (f32, f32) {
        self.step_params();
        let p = self.cur;
        let a = self.hf_coef;
        // The part above the reference at `room_hf`, the rest as it is
        self.in_lp = (1.0 - a) * input + a * self.in_lp;
        let x = p.room * (self.in_lp + p.room_hf * (input - self.in_lp));
        self.pre.push(x);
        // Early reflections: each ear its own taps
        let (mut l, mut r) = (0.0, 0.0);
        for &(d, g) in &self.left_taps {
            l += self.pre.tap(self.early_delay + d) * g;
        }
        for &(d, g) in &self.right_taps {
            r += self.pre.tap(self.early_delay + d) * g;
        }
        l *= p.reflections;
        r *= p.reflections;
        // Late: the input diffused, then shared among the lines
        let mut feed = self.pre.tap(self.late_delay);
        for ap in &mut self.input {
            feed = ap.run(feed);
        }
        let feed = feed / (N as f32).sqrt();
        let mut y = [0.0f32; N];
        for k in 0..N {
            let s = self.lines[k].out();
            let b = p.damp[k];
            self.damp[k] = (1.0 - b) * s + b * self.damp[k];
            y[k] = p.g_lo[k] * self.damp[k];
        }
        let (mut late_l, mut late_r) = (0.0, 0.0);
        for k in 0..N {
            late_l += LEFT[k] * y[k];
            late_r += RIGHT[k] * y[k];
        }
        let out = p.late / (N as f32).sqrt();
        l += out * late_l;
        r += out * late_r;
        mix(&mut y);
        for k in 0..N {
            self.lines[k].put(y[k] + INTO[k] * feed);
        }
        (l, r)
    }
}

/// What the sounds add to, one channel each, and the reverb takes from. All of it runs on the
/// audio thread, one sample at a time, so a plain load and store is a safe add.
#[derive(Debug, Default)]
pub struct SendBus {
    acc: [AtomicU32; 2],
}

impl SendBus {
    pub fn add(&self, ch: usize, v: f32) {
        let a = &self.acc[ch & 1];
        a.store((f32::from_bits(a.load(Ordering::Relaxed)) + v).to_bits(), Ordering::Relaxed);
    }

    pub fn take(&self, ch: usize) -> f32 {
        f32::from_bits(self.acc[ch & 1].swap(0, Ordering::Relaxed))
    }
}

/// The echo levels a player can pick (the setting's values): as the game ships it, half as loud
/// (6 dB down) and a quarter (12 dB down)
pub const ECHO_LEVELS: [&str; 3] = ["full", "half", "quarter"];

/// The gain on the echo of the echo level `name`; an unknown name is full
pub fn echo_level_gain(name: &str) -> f32 {
    match name {
        "half" => 0.5,
        "quarter" => 0.25,
        _ => 1.0,
    }
}

/// What the game thread tells the reverb: the environment to be in, how slowly to move to it,
/// and how loud the echo is
#[derive(Debug)]
pub struct Control {
    generation: AtomicU32,
    room: Mutex<Room>,
    ramp: AtomicU32,
    level: AtomicU32,
}

impl Control {
    pub fn new() -> Control {
        Control { generation: AtomicU32::new(0), room: Mutex::new(Room::OFF), ramp: AtomicU32::new(QUICK_RAMP), level: AtomicU32::new(1f32.to_bits()) }
    }

    /// The echo's gain (1: as the environment gives it); the sounds themselves are not touched
    pub fn set_level(&self, gain: f32) {
        self.level.store(gain.max(0.0).to_bits(), Ordering::Relaxed);
    }

    /// Go to environment `room`, over `ramp` samples
    pub fn set(&self, room: Room, ramp: u32) {
        if let Ok(mut r) = self.room.lock() {
            *r = room;
        }
        self.ramp.store(ramp, Ordering::Relaxed);
        self.generation.fetch_add(1, Ordering::Release);
    }
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}

/// The reverb as a source on the mixer: silence plus the echo of what the bus holds
pub struct ReverbSource {
    reverb: Reverb,
    bus: Arc<SendBus>,
    control: Arc<Control>,
    seen: u32,
    rate: SampleRate,
    channel: usize,
    right: f32,
    /// The echo's gain now, moving toward the control's
    level: f32,
}

impl ReverbSource {
    pub fn new(rate: SampleRate, bus: Arc<SendBus>, control: Arc<Control>) -> ReverbSource {
        let level = f32::from_bits(control.level.load(Ordering::Relaxed));
        ReverbSource { reverb: Reverb::new(rate.get()), bus, control, seen: 0, rate, channel: 0, right: 0.0, level }
    }
}

impl Iterator for ReverbSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let ch = self.channel;
        self.channel = (ch + 1) % 2;
        if ch == 1 {
            return Some(self.right);
        }
        let generation = self.control.generation.load(Ordering::Acquire);
        if generation != self.seen {
            self.seen = generation;
            if let Ok(room) = self.control.room.lock() {
                self.reverb.set_ramp(self.control.ramp.load(Ordering::Relaxed));
                self.reverb.set_target(&room);
            }
        }
        let input = 0.5 * (self.bus.take(0) + self.bus.take(1));
        let (l, r) = self.reverb.frame(input);
        // A change of level glides over a few milliseconds, so it does not click
        let to = f32::from_bits(self.control.level.load(Ordering::Relaxed));
        self.level += (to - self.level) / QUICK_RAMP as f32;
        self.right = r * self.level;
        Some(l * self.level)
    }
}

impl Source for ReverbSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        std::num::NonZero::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hall() -> Room {
        Room { room: 0.3162, room_hf: 0.8913, reflections: 0.05, reflections_delay: 0.007, reverb: 1.2589, reverb_delay: 0.011, decay_time: 1.49, decay_hf_ratio: 0.83, room_rolloff: 0.0, hf_reference: 5000.0 }
    }

    fn tail(rev: &mut Reverb, frames: usize) -> Vec<(f32, f32)> {
        (0..frames).map(|i| rev.frame(if i == 0 { 1.0 } else { 0.0 })).collect()
    }

    #[test]
    fn no_environment_is_silence() {
        let mut r = Reverb::new(48_000);
        r.settle();
        assert!(tail(&mut r, 5000).iter().all(|&(l, rr)| l == 0.0 && rr == 0.0));
    }

    #[test]
    fn an_impulse_echoes_after_the_reflections_delay_and_dies_away() {
        let mut r = Reverb::new(48_000);
        r.set_target(&hall());
        r.settle();
        let t = tail(&mut r, 48_000 * 6);
        // Nothing before the first reflection (7 ms is 336 samples, taps alternate sides)
        assert!(t[..300].iter().all(|&(l, rr)| l == 0.0 && rr == 0.0));
        let loud = |a: usize, b: usize| t[a..b].iter().fold(0.0f32, |m, &(l, rr)| m.max(l.abs()).max(rr.abs()));
        assert!(loud(300, 5000) > 0.001, "an echo");
        // It decays: the last second is far quieter than the first
        assert!(loud(48_000 * 5, 48_000 * 6) < 0.05 * loud(0, 48_000), "{} {}", loud(48_000 * 5, 48_000 * 6), loud(0, 48_000));
        assert!(t.iter().all(|&(l, rr)| l.is_finite() && rr.is_finite()));
    }

    #[test]
    fn a_longer_decay_time_rings_longer() {
        let energy_late = |decay: f32| {
            let mut r = Reverb::new(48_000);
            r.set_target(&Room { decay_time: decay, ..hall() });
            r.settle();
            let t = tail(&mut r, 48_000 * 3);
            t[48_000 * 2..].iter().map(|&(l, rr)| l * l + rr * rr).sum::<f32>()
        };
        assert!(energy_late(4.0) > 10.0 * energy_late(0.5));
    }

    #[test]
    fn a_change_of_environment_is_a_ramp_not_a_jump() {
        let mut r = Reverb::new(48_000);
        r.set_target(&hall());
        let first: Vec<(f32, f32)> = (0..2000).map(|i| r.frame(if i % 50 == 0 { 1.0 } else { 0.0 })).collect();
        // The levels start at nothing and rise: the first reflection's level is far below its target
        let peak = first.iter().fold(0.0f32, |m, &(l, rr)| m.max(l.abs()).max(rr.abs()));
        let mut settled = Reverb::new(48_000);
        settled.set_target(&hall());
        settled.settle();
        let full: Vec<(f32, f32)> = (0..2000).map(|i| settled.frame(if i % 50 == 0 { 1.0 } else { 0.0 })).collect();
        let full_peak = full.iter().fold(0.0f32, |m, &(l, rr)| m.max(l.abs()).max(rr.abs()));
        assert!(peak < full_peak, "{peak} {full_peak}");
        // A slower ramp is slower still
        let mut slow = Reverb::new(48_000);
        slow.set_ramp(48_000);
        slow.set_target(&hall());
        let s: Vec<(f32, f32)> = (0..2000).map(|i| slow.frame(if i % 50 == 0 { 1.0 } else { 0.0 })).collect();
        let slow_peak = s.iter().fold(0.0f32, |m, &(l, rr)| m.max(l.abs()).max(rr.abs()));
        assert!(slow_peak < peak, "{slow_peak} {peak}");
    }

    // The echo level scales the echo alone, by 1, 0.5 or 0.25, and glides there
    #[test]
    fn the_echo_level_scales_the_echo_by_its_gain() {
        assert_eq!(ECHO_LEVELS.map(echo_level_gain), [1.0, 0.5, 0.25]);
        assert_eq!(echo_level_gain("loud"), 1.0);
        for name in ECHO_LEVELS {
            let make = || {
                let bus = Arc::new(SendBus::default());
                let ctl = Arc::new(Control::new());
                let src = ReverbSource::new(std::num::NonZero::new(48_000).unwrap(), bus.clone(), ctl.clone());
                ctl.set(hall(), QUICK_RAMP);
                (bus, ctl, src)
            };
            let (full_bus, _full_ctl, mut full) = make();
            let (bus, ctl, mut src) = make();
            ctl.set_level(echo_level_gain(name));
            let mut heard = 0.0f32;
            for i in 0..48_000 {
                let x = if i % 4000 == 0 { 1.0 } else { 0.0 };
                full_bus.add(0, x);
                bus.add(0, x);
                for _ in 0..2 {
                    let (a, b) = (full.next().unwrap(), src.next().unwrap());
                    // Past the glide, the echo is the full one times the gain
                    if i > 20 * QUICK_RAMP as usize {
                        assert!((b - a * echo_level_gain(name)).abs() < 1e-5, "{name} at {i}: {b} against {a}");
                        heard = heard.max(b.abs());
                    }
                }
            }
            assert!(heard > 0.0, "{name}: an echo");
        }
    }

    #[test]
    fn the_send_bus_adds_and_empties_when_taken() {
        let b = SendBus::default();
        b.add(0, 0.25);
        b.add(0, 0.5);
        b.add(1, -1.0);
        assert_eq!((b.take(0), b.take(1)), (0.75, -1.0));
        assert_eq!((b.take(0), b.take(1)), (0.0, 0.0));
    }

    #[test]
    fn the_source_follows_the_control_and_never_ends() {
        let bus = Arc::new(SendBus::default());
        let ctl = Arc::new(Control::new());
        let mut src = ReverbSource::new(std::num::NonZero::new(48_000).unwrap(), bus.clone(), ctl.clone());
        // No environment: silence, though the bus is fed
        bus.add(0, 1.0);
        assert!(src.by_ref().take(20_000).all(|v| v == 0.0));
        ctl.set(hall(), QUICK_RAMP);
        let mut out = Vec::new();
        for _ in 0..48_000 {
            bus.add(0, 1.0);
            out.push(src.next().unwrap());
            out.push(src.next().unwrap());
        }
        assert!(out.iter().any(|v| v.abs() > 1e-3), "an echo of the send");
        // Back to none: the tail fades to nothing
        ctl.set(Room::OFF, QUICK_RAMP);
        let late: Vec<f32> = src.by_ref().skip(6 * 48_000).take(2000).collect();
        assert!(late.iter().all(|v| v.abs() < 1e-4), "{}", late.iter().fold(0.0f32, |m, v| m.max(v.abs())));
    }
}

/// Measurements of the echo for its tests: decay time, levels, ring, density
#[cfg(test)]
pub(crate) mod measure {
    use super::*;

    pub const RATE: usize = 48_000;

    /// The environments of the preset table the game loads, when it is there (none without it)
    pub fn presets() -> Vec<(&'static str, Room)> {
        let table = crate::eax::Presets::load(std::path::Path::new(crate::eax::PRESETS_FILE));
        crate::eax::PRESET_NAMES.iter().enumerate().filter_map(|(i, &n)| table.room(i).map(|r| (n, r))).collect()
    }

    /// Rooms of every kind the table can hold, made up: short and long decays, dull and bright,
    /// quiet and loud echoes
    pub fn made_up_rooms() -> Vec<Room> {
        let mut out = Vec::new();
        for &decay_time in &[0.2f32, 0.4, 0.8, 1.5, 2.5, 4.3, 7.0] {
            for &(room_hf, decay_hf_ratio) in &[(1.0f32, 1.0f32), (0.6, 0.6), (0.01, 0.1)] {
                out.push(Room {
                    room: 0.3, room_hf, reflections: 0.4, reflections_delay: 0.01, reverb: 1.5, reverb_delay: 0.02,
                    decay_time, decay_hf_ratio, room_rolloff: 0.0, hf_reference: 5000.0,
                });
            }
        }
        out
    }

    /// The echo's answer to one click, left and right, `secs` long
    pub fn impulse(room: &Room, secs: f32) -> (Vec<f32>, Vec<f32>) {
        let mut rev = Reverb::new(RATE as u32);
        rev.set_target(room);
        rev.settle();
        let n = (secs * RATE as f32) as usize;
        let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for i in 0..n {
            let (a, b) = rev.frame(if i == 0 { 1.0 } else { 0.0 });
            l.push(a);
            r.push(b);
        }
        (l, r)
    }

    /// The energy of each ear, averaged over the two
    pub fn ear_energy(ir: &(Vec<f32>, Vec<f32>)) -> f64 {
        0.5 * ir.0.iter().chain(&ir.1).map(|&v| (v as f64).powi(2)).sum::<f64>()
    }

    /// The time the echo takes to fall 60 dB: the backward-integrated energy's slope from -5 to
    /// -25 dB, carried on to 60 dB
    pub fn decay_time(ir: &(Vec<f32>, Vec<f32>)) -> f32 {
        let e: Vec<f64> = ir.0.iter().zip(&ir.1).map(|(&a, &b)| (a as f64).powi(2) + (b as f64).powi(2)).collect();
        let mut edc = vec![0.0f64; e.len()];
        let mut acc = 0.0;
        for i in (0..e.len()).rev() {
            acc += e[i];
            edc[i] = acc;
        }
        let total = edc[0].max(1e-30);
        let db = |i: usize| 10.0 * (edc[i] / total).log10();
        let at = |level: f64| (0..e.len()).find(|&i| db(i) <= level).unwrap_or(e.len() - 1);
        let (a, b) = (at(-5.0), at(-25.0));
        (60.0 / 20.0 * (b - a) as f64 / RATE as f64) as f32
    }

    /// An in-place complex FFT of a power-of-two length
    fn fft(re: &mut [f64], im: &mut [f64]) {
        let n = re.len();
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let ang = -2.0 * std::f64::consts::PI / len as f64;
            for start in (0..n).step_by(len) {
                for k in 0..len / 2 {
                    let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                    let (a, b) = (start + k, start + k + len / 2);
                    let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len <<= 1;
        }
    }

    /// The tail from `start` for `len` samples, its decay taken out (as if it held steady), so
    /// a ring stands out the same early or late (with an endless `t60`: the tail as it is heard)
    pub fn flat_tail(x: &[f32], start: usize, len: usize, t60: f32) -> Vec<f64> {
        (0..len).map(|i| x[start + i] as f64 * 10f64.powf(3.0 * i as f64 / (RATE as f64 * t60 as f64))).collect()
    }

    /// How far the strongest narrow peak of `x`'s spectrum (averaged over overlapping windows of
    /// 8192 samples, 5.9 Hz apart) stands above the median, in dB, from 80 Hz to 4 kHz; and the
    /// peaks' frequencies, strongest first
    pub fn peak_over_median(x: &[f64]) -> (f32, Vec<f32>) {
        const W: usize = 8192;
        let mut power = vec![0.0f64; W / 2];
        let mut start = 0;
        while start + W <= x.len() {
            let mut re: Vec<f64> = (0..W).map(|i| x[start + i] * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / W as f64).cos())).collect();
            let mut im = vec![0.0; W];
            fft(&mut re, &mut im);
            for k in 0..W / 2 {
                power[k] += re[k] * re[k] + im[k] * im[k];
            }
            start += W / 2;
        }
        let hz = |k: usize| k as f32 * RATE as f32 / W as f32;
        let band: Vec<usize> = (0..W / 2).filter(|&k| hz(k) >= 80.0 && hz(k) <= 4000.0).collect();
        let mut sorted: Vec<f64> = band.iter().map(|&k| power[k]).collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = sorted[sorted.len() / 2].max(1e-300);
        let mut peaks: Vec<usize> = band.iter().copied().filter(|&k| power[k] >= power[k - 1] && power[k] >= power[k + 1]).collect();
        peaks.sort_by(|&a, &b| power[b].partial_cmp(&power[a]).unwrap());
        let top = 10.0 * (power[peaks[0]] / median).log10();
        (top as f32, peaks.iter().take(5).map(|&k| hz(k)).collect())
    }

    /// The strongest repeat of the tail at a lag from 1 to 50 ms (normalised autocorrelation, 0
    /// for a noise-like tail, 1 for a tail that repeats itself exactly), and its lag in ms
    pub fn periodicity(x: &[f64]) -> (f32, f32) {
        let n = x.len();
        let e0: f64 = x.iter().map(|v| v * v).sum::<f64>().max(1e-300);
        let mut best = (0.0f64, 0usize);
        for lag in RATE / 1000..RATE / 20 {
            let c: f64 = (0..n - lag).map(|i| x[i] * x[i + lag]).sum::<f64>() / e0;
            if c > best.0 {
                best = (c, lag);
            }
        }
        (best.0 as f32, best.1 as f32 * 1000.0 / RATE as f32)
    }

    /// The echo density over 20 ms at `at` (1: as dense as noise; well under 1: separate echoes)
    pub fn echo_density(x: &[f32], at: usize) -> f32 {
        let w = &x[at..at + RATE / 50];
        let sd = (w.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
        let outside = w.iter().filter(|&&v| (v as f64).abs() > sd).count() as f64 / w.len() as f64;
        (outside / 0.3173) as f32
    }

    /// A decaying noise with `t60`, the ideal late tail, from a fixed seed
    pub fn ideal_tail(len: usize, t60: f32) -> Vec<f32> {
        let mut s: u32 = 0x1234_5678;
        (0..len)
            .map(|i| {
                // Sum of four uniforms: close enough to a normal distribution
                let mut g = 0.0f32;
                for _ in 0..4 {
                    s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    g += (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                }
                g * 10f32.powf(-3.0 * i as f32 / (RATE as f32 * t60))
            })
            .collect()
    }

    /// Where the late echo starts, in samples
    pub fn late_start(r: &Room) -> usize {
        ((r.reflections_delay + r.reverb_delay) * RATE as f32) as usize
    }
}

#[cfg(test)]
mod measured {
    use super::measure::*;
    use super::*;

    // Prints the table of the echo as it is, per environment (run with --nocapture)
    #[test]
    fn echo_measurement_table() {
        println!("ECHO env | T60 want got | early dB want got | late dB want got | decay taken out: peak/median dB (noise) top Hz | repeat r @ms | heard: peak/median (noise) | repeat r @ms | density 50ms 200ms | loop gain | wet dB want got (room HF cuts in)");
        for (name, r) in presets() {
            let t = r.decay_time.max(0.3);
            let ir = impulse(&r, (t * 1.2).max(1.0) + 0.5);
            // Times and levels without the high-frequency cuts, as they are defined at low frequencies
            let flat = Room { room_hf: 1.0, decay_hf_ratio: 1.0, ..r };
            let t60 = decay_time(&impulse(&Room { reflections: 0.0, ..flat }, (t * 1.2).max(1.0) + 0.5));
            let early = ear_energy(&impulse(&Room { reverb: 0.0, ..flat }, (t * 1.2).max(1.0) + 0.5));
            let late = ear_energy(&impulse(&Room { reflections: 0.0, ..flat }, (t * 1.2).max(1.0) + 0.5));
            let db = |e: f64| (10.0 * e.max(1e-30).log10()) as f32;
            let want_early = 20.0 * (r.room * r.reflections).max(1e-15).log10();
            let want_late = 20.0 * (r.room * r.reverb).max(1e-15).log10();
            let late_ir = impulse(&Room { reflections: 0.0, ..r }, 1.2);
            let start = late_start(&r) + RATE / 30;
            let flat_ir = impulse(&Room { reflections: 0.0, ..flat }, 1.5);
            let tail = flat_tail(&flat_ir.0, start, 32_768, r.decay_time);
            let (peak, hz) = peak_over_median(&tail);
            let ideal = ideal_tail(start + 32_768, r.decay_time);
            let (ideal_peak, _) = peak_over_median(&flat_tail(&ideal, start, 32_768, r.decay_time));
            let (rep, lag) = periodicity(&tail);
            let heard = flat_tail(&flat_ir.0, start, 32_768, f32::INFINITY);
            let (hpeak, _) = peak_over_median(&heard);
            let (hideal, _) = peak_over_median(&flat_tail(&ideal, start, 32_768, f32::INFINITY));
            let (hrep, hlag) = periodicity(&heard);
            let d50 = echo_density(&late_ir.0, late_start(&r) + RATE / 20);
            let d200 = echo_density(&late_ir.0, late_start(&r) + RATE / 5);
            let mut rev = Reverb::new(RATE as u32);
            rev.set_target(&r);
            let lg = rev.loop_gain();
            println!(
                "ECHO {name} | {:.2} {t60:.2} | {want_early:.1} {:.1} | {want_late:.1} {:.1} | {peak:.1} ({ideal_peak:.1}) {:?} | {rep:.2} @{lag:.1} | {hpeak:.1} ({hideal:.1}) | {hrep:.2} @{hlag:.1} | {d50:.2} {d200:.2} | {lg:.4} | {:.1} {:.1}",
                r.decay_time, db(early), db(late), &hz[..3], 20.0 * (r.room * r.room * (r.reflections * r.reflections + r.reverb * r.reverb)).max(1e-30).log10() / 2.0, db(ear_energy(&ir))
            );
        }
    }

    fn db(e: f64) -> f32 {
        (10.0 * e.max(1e-30).log10()) as f32
    }

    // The late echo falls 60 dB in the room's decay time (at low frequencies, where it is defined)
    #[test]
    fn the_late_echo_falls_60_db_in_the_rooms_decay_time() {
        for r in made_up_rooms().into_iter().filter(|r| r.decay_hf_ratio == 1.0) {
            let got = decay_time(&impulse(&r, r.decay_time * 1.2 + 0.5));
            assert!((got / r.decay_time - 1.0).abs() < 0.1, "decay {} measured {got}", r.decay_time);
        }
    }

    // Each ear's late echo has the energy (room * reverb)^2 of the sound, and its early reflections
    // (room * reflections)^2, whatever the decay time (at low frequencies, where they are defined)
    #[test]
    fn the_echo_has_the_level_its_gains_give() {
        for r in made_up_rooms().into_iter().filter(|r| r.room_hf == 1.0) {
            let secs = r.decay_time * 1.5 + 0.5;
            let late = db(ear_energy(&impulse(&Room { reflections: 0.0, ..r }, secs)));
            let early = db(ear_energy(&impulse(&Room { reverb: 0.0, ..r }, secs)));
            let want_late = 20.0 * (r.room * r.reverb).log10();
            let want_early = 20.0 * (r.room * r.reflections).log10();
            assert!((late - want_late).abs() < 1.5, "decay {}: late {late:.1} dB, want {want_late:.1}", r.decay_time);
            assert!((early - want_early).abs() < 1.0, "decay {}: early {early:.1} dB, want {want_early:.1}", r.decay_time);
        }
    }

    // The tail as it is heard is like a decaying noise: it does not repeat itself at a pitch (a
    // drone), and no narrow peak stands out of its spectrum more than out of a decaying noise's
    #[test]
    fn the_tail_does_not_ring_at_a_pitch() {
        for &decay_time in &[0.4f32, 1.5, 4.3] {
            let r = Room { room: 0.3, room_hf: 1.0, reflections: 0.0, reflections_delay: 0.01, reverb: 1.0, reverb_delay: 0.02, decay_time, decay_hf_ratio: 1.0, room_rolloff: 0.0, hf_reference: 5000.0 };
            let start = late_start(&r) + RATE / 30;
            let ir = impulse(&r, 1.5);
            let tail = flat_tail(&ir.0, start, 32_768, f32::INFINITY);
            let (repeat, lag) = periodicity(&tail);
            assert!(repeat < 0.15, "decay {decay_time}: the tail repeats at {lag} ms by {repeat}");
            let (peak, hz) = peak_over_median(&tail);
            let ideal = ideal_tail(start + 32_768, decay_time);
            let (ideal_peak, _) = peak_over_median(&flat_tail(&ideal, start, 32_768, f32::INFINITY));
            assert!(peak < ideal_peak + 3.0, "decay {decay_time}: a peak {peak:.1} dB over the median at {hz:?} Hz (noise: {ideal_peak:.1})");
        }
    }

    // Soon after it starts the late echo is as dense as noise, not separate echoes (a flutter)
    #[test]
    fn the_late_echo_is_dense_soon_after_it_starts() {
        for &decay_time in &[0.4f32, 1.5, 4.3] {
            let r = Room { room: 0.3, room_hf: 1.0, reflections: 0.0, reflections_delay: 0.01, reverb: 1.0, reverb_delay: 0.02, decay_time, decay_hf_ratio: 1.0, room_rolloff: 0.0, hf_reference: 5000.0 };
            let ir = impulse(&r, 0.5);
            let d = echo_density(&ir.0, late_start(&r) + RATE / 20);
            assert!(d > 0.6, "decay {decay_time}: echo density {d:.2} at 50 ms");
        }
    }

    // A round of the lines gives back less than went in, for every room and while it ramps from
    // one to another; and a loud late level (above 1) only scales what comes out: it still dies away
    #[test]
    fn every_echo_dies_away() {
        for &decay_time in &[0.1f32, 0.3, 1.0, 4.3, 10.0, 20.0] {
            for &decay_hf_ratio in &[0.1f32, 1.0, 2.0] {
                let r = Room { room: 0.3, room_hf: 1.0, reflections: 0.5, reflections_delay: 0.01, reverb: 3.3, reverb_delay: 0.02, decay_time, decay_hf_ratio, room_rolloff: 0.0, hf_reference: 5000.0 };
                let mut rev = Reverb::new(RATE as u32);
                rev.set_target(&r);
                assert!(rev.loop_gain() < 1.0, "decay {decay_time}: loop gain {}", rev.loop_gain());
            }
        }
        // A tail with a late level of 1.66 (as loud as a hallway's) falls window after window
        let r = Room { room: 0.3, room_hf: 0.7, reflections: 0.25, reflections_delay: 0.007, reverb: 1.66, reverb_delay: 0.011, decay_time: 1.49, decay_hf_ratio: 0.59, room_rolloff: 0.0, hf_reference: 5000.0 };
        let ir = impulse(&r, 3.0);
        let window = |i: usize| ir.0[i * RATE / 10..(i + 1) * RATE / 10].iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
        for i in 2..29 {
            assert!(window(i + 1) < window(i), "window {i}: {} then {}", window(i), window(i + 1));
        }
    }

    // What the 3D sounds send from both ears reaches the echo once, as one channel
    #[test]
    fn the_echo_takes_a_sound_sent_from_both_ears_once() {
        let bus = Arc::new(SendBus::default());
        let ctl = Arc::new(Control::new());
        let mut src = ReverbSource::new(std::num::NonZero::new(RATE as u32).unwrap(), bus.clone(), ctl.clone());
        let r = Room { room: 0.3, room_hf: 1.0, reflections: 0.4, reflections_delay: 0.01, reverb: 1.5, reverb_delay: 0.02, decay_time: 1.0, decay_hf_ratio: 1.0, room_rolloff: 0.0, hf_reference: 5000.0 };
        ctl.set(r, QUICK_RAMP);
        let mut alone = Reverb::new(RATE as u32);
        alone.set_target(&r);
        alone.set_ramp(QUICK_RAMP);
        for i in 0..20_000 {
            let x = ((i * 7919) % 1000) as f32 / 1000.0 - 0.5;
            // A sound in both ears sends x from each
            bus.add(0, x);
            bus.add(1, x);
            let (l, r) = (src.next().unwrap(), src.next().unwrap());
            let (wl, wr) = alone.frame(x);
            assert!((l - wl).abs() < 1e-6 && (r - wr).abs() < 1e-6, "frame {i}: {l} {r} against {wl} {wr}");
        }
    }

    // The cost of one frame of the echo
    #[test]
    fn echo_cost_per_frame() {
        let r = made_up_rooms()[15];
        let mut rev = Reverb::new(RATE as u32);
        rev.set_target(&r);
        rev.settle();
        let input = ideal_tail(RATE * 10, 1000.0);
        let start = std::time::Instant::now();
        let mut acc = 0.0f32;
        for &x in &input {
            let (l, rr) = rev.frame(x);
            acc += l + rr;
        }
        let ns = start.elapsed().as_nanos() as f64 / input.len() as f64;
        println!("ECHO cost {ns:.1} ns per frame, {:.2}% of one core at 48 kHz ({acc})", ns * 48_000.0 / 1e7);
    }
}
