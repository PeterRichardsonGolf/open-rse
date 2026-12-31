//! Sounds made ready off the game's thread. A `Clip` is a sound at the bus's rate whose samples may
//! still be on the way: its channels and length are known from the file's header, so a voice can be
//! started with it at once, and it plays silence (in whole frames) until the samples are there.
//! `Loader` reads, decodes and converts on threads of its own.

use rodio::buffer::SamplesBuffer;
use rodio::{ChannelCount, SampleRate, Source};
use std::collections::HashMap;
use std::io::Read;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

#[derive(Clone)]
pub struct Clip {
    data: Arc<OnceLock<Vec<f32>>>,
    /// The channels and frames of the samples (`data`)
    held: ChannelCount,
    rate: SampleRate,
    frames: usize,
    /// Heard as two channels, each given its gain
    pan: Option<(f32, f32)>,
    looped: bool,
    pos: usize,
    /// Samples of silence still owed to finish a frame begun before the samples arrived
    silent: u16,
}

impl Clip {
    /// A clip whose samples are still to come
    pub fn pending(channels: ChannelCount, rate: SampleRate, frames: usize) -> Clip {
        Clip { data: Arc::new(OnceLock::new()), held: channels, rate, frames, pan: None, looped: false, pos: 0, silent: 0 }
    }

    /// The samples have arrived
    pub fn fill(&self, samples: Vec<f32>) {
        let _ = self.data.set(samples);
    }

    pub fn ready(&self) -> bool {
        self.data.get().is_some()
    }

    /// As two channels, `left` and `right` of each frame's first and last channel
    pub fn panned(mut self, left: f32, right: f32) -> Clip {
        let (l, r) = self.pan.unwrap_or((1.0, 1.0));
        self.pan = Some((l * left, r * right));
        self.pos = 0;
        self
    }

    /// Played over and over
    pub fn looped(mut self) -> Clip {
        self.looped = true;
        self
    }

    pub fn seconds(&self) -> f32 {
        self.frames as f32 / self.rate.get() as f32
    }

    /// The samples of a ready clip brought to `rate`, on this thread
    pub fn brought_to(self, rate: SampleRate, looped: bool) -> Clip {
        let Some(data) = self.data.get().filter(|_| self.rate != rate) else { return self };
        let (n, from) = (self.held.get() as usize, self.rate.get());
        let out = if looped { crate::resample::resample_loop(data, n, from, rate.get()) } else { crate::resample::resample(data, n, from, rate.get()) };
        Clip { pan: self.pan, ..Clip::from(SamplesBuffer::new(self.held, rate, out)) }
    }
}

impl From<SamplesBuffer> for Clip {
    fn from(b: SamplesBuffer) -> Clip {
        let (channels, rate) = (b.channels(), b.sample_rate());
        let samples: Vec<f32> = b.collect();
        let clip = Clip::pending(channels, rate, samples.len() / channels.get() as usize);
        clip.fill(samples);
        clip
    }
}

impl Iterator for Clip {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.silent > 0 {
            self.silent -= 1;
            return Some(0.0);
        }
        let channels = self.channels().get();
        let Some(data) = self.data.get() else {
            self.silent = channels - 1;
            return Some(0.0);
        };
        let n = self.held.get() as usize;
        let len = match self.pan {
            Some(_) => data.len() / n * 2,
            None => data.len(),
        };
        if self.pos >= len {
            if !self.looped || len == 0 {
                return None;
            }
            self.pos = 0;
        }
        let at = self.pos;
        self.pos += 1;
        Some(match self.pan {
            Some((l, r)) => {
                let frame = at / 2 * n;
                if at % 2 == 0 { data[frame] * l } else { data[frame + n - 1] * r }
            }
            None => data[at],
        })
    }
}

impl Source for Clip {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        match self.pan {
            Some(_) => NonZero::new(2).expect("two"),
            None => self.held,
        }
    }

    fn sample_rate(&self) -> SampleRate {
        self.rate
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        (!self.looped).then(|| std::time::Duration::from_secs_f64(self.frames as f64 / self.rate.get() as f64))
    }
}

/// What a wav's header says of its sound
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub channels: ChannelCount,
    pub rate: SampleRate,
    pub frames: usize,
}

/// The header of a PCM wav of `file_len` bytes from its first bytes `head` (`None` when it is not one, or its data
/// starts past them)
pub fn parse_head(head: &[u8], file_len: usize) -> Option<Head> {
    if head.get(0..4)? != b"RIFF" || head.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut fmt) = (12usize, None);
    loop {
        let (id, len) = (head.get(at..at + 4)?, u32::from_le_bytes(head.get(at + 4..at + 8)?.try_into().ok()?) as usize);
        match id {
            b"fmt " => {
                let word = |o: usize| head.get(at + 8 + o..at + 10 + o).map(|b| u16::from_le_bytes([b[0], b[1]]));
                if word(0)? != 1 {
                    return None;
                }
                let rate = u32::from_le_bytes(head.get(at + 12..at + 16)?.try_into().ok()?);
                fmt = Some((NonZero::new(word(2)?)?, NonZero::new(rate)?, word(12)?));
            }
            b"data" => {
                let (channels, rate, align): (ChannelCount, SampleRate, u16) = fmt?;
                let bytes = len.min(file_len.saturating_sub(at + 8));
                return Some(Head { channels, rate, frames: bytes / (align.max(1) as usize) });
            }
            _ => {}
        }
        at = at.saturating_add(8).saturating_add(len).saturating_add(len & 1);
    }
}

/// The first bytes of a wav hold its header
const HEAD_BYTES: u64 = 4096;

pub fn read_head(path: &Path) -> Option<Head> {
    // A path already found: no second search for it
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    let mut head = Vec::new();
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    parse_head(&head, len)
}

/// Every wav under a sound folder by its path there (lower-case, `/`), with its header
pub type Listing = HashMap<String, (PathBuf, Head)>;

fn list_into(dir: &Path, under: &str, out: &mut Listing) {
    for path in crate::gamedata::files(dir) {
        let Some(name) = path.file_name().map(|n| crate::gamedata::fold(&n.to_string_lossy())) else { continue };
        if name.ends_with(".wav") {
            if let Some(head) = read_head(&path) {
                out.insert(format!("{under}{name}"), (path, head));
            }
        } else if path.is_dir() {
            list_into(&path, &format!("{under}{name}/"), out);
        }
    }
}

/// The key `name` (as a sound is asked for) has in a `Listing`
pub fn listing_key(name: &str) -> String {
    crate::gamedata::fold(&name.split(['/', '\\']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/"))
}

struct Job {
    path: PathBuf,
    /// The times its own rate it is played at
    speed: f32,
    looped: bool,
    clip: Clip,
}

fn work(jobs: &Mutex<Receiver<Job>>) {
    loop {
        let job = jobs.lock().map(|j| j.recv());
        let Ok(Ok(job)) = job else { return };
        // The listing found the file: no second search for it
        let samples = std::fs::File::open(&job.path).ok().and_then(decode).map(|b| convert(b, job.clip.rate, job.speed, job.looped));
        if samples.is_none() {
            eprintln!("sound {}: could not load", job.path.display());
        }
        job.clip.fill(samples.unwrap_or_default());
    }
}

/// `b`'s samples at `rate`, played at `speed` times its own rate, round its join when `looped`
pub fn convert(b: SamplesBuffer, rate: SampleRate, speed: f32, looped: bool) -> Vec<f32> {
    let n = b.channels().get() as usize;
    let from = ((b.sample_rate().get() as f32 * speed).round() as u32).max(1);
    let src: Vec<f32> = b.collect();
    if from == rate.get() {
        src
    } else if looped {
        crate::resample::resample_loop(&src, n, from, rate.get())
    } else {
        crate::resample::resample(&src, n, from, rate.get())
    }
}

/// How many frames `head`'s sound has at `rate`, played at `speed` times its own (as `convert` makes it)
pub fn frames_at_speed(head: Head, rate: SampleRate, speed: f32, looped: bool) -> usize {
    let from = ((head.rate.get() as f32 * speed).round() as u32).max(1);
    if from == rate.get() || head.frames == 0 {
        head.frames
    } else if looped {
        ((head.frames as f64 * rate.get() as f64 / from as f64).round() as usize).max(1)
    } else {
        crate::resample::frames_at(head.frames, from, rate.get())
    }
}

pub fn load_wav(path: &Path) -> Option<SamplesBuffer> {
    decode(crate::gamedata::open(path).ok()?)
}

fn decode(file: std::fs::File) -> Option<SamplesBuffer> {
    let decoder = rodio::Decoder::try_from(file).ok()?;
    let (channels, rate) = (decoder.channels(), decoder.sample_rate());
    let samples: Vec<_> = decoder.collect();
    Some(SamplesBuffer::new(channels, rate, samples))
}

/// How many threads make sounds ready (engine: enough that a long radio line does not hold back a shot)
const WORKERS: usize = 2;

/// The threads that make sounds ready, and the sound folder's listing
pub struct Loader {
    jobs: Sender<Job>,
    listing: OnceLock<Listing>,
    listing_on_the_way: Mutex<Option<JoinHandle<Listing>>>,
}

impl Loader {
    /// Start the threads; the folder `dir` is listed on one of its own, straight away
    pub fn start(dir: PathBuf) -> Loader {
        let (jobs, rx) = std::sync::mpsc::channel::<Job>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..WORKERS {
            let rx = rx.clone();
            std::thread::spawn(move || work(&rx));
        }
        let listing = std::thread::spawn(move || {
            let mut out = Listing::new();
            list_into(&dir, "", &mut out);
            out
        });
        Loader { jobs, listing: OnceLock::new(), listing_on_the_way: Mutex::new(Some(listing)) }
    }

    /// The listing, waited for if it is still being made
    pub fn listing(&self) -> &Listing {
        self.listing.get_or_init(|| self.listing_on_the_way.lock().ok().and_then(|mut h| h.take()).and_then(|h| h.join().ok()).unwrap_or_default())
    }

    /// Fill `clip` with the sound at `path`
    pub fn make(&self, path: PathBuf, speed: f32, looped: bool, clip: Clip) {
        let _ = self.jobs.send(Job { path, speed, looped, clip });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> ChannelCount {
        NonZero::new(2).unwrap()
    }

    // Silence comes in whole frames, so the left and right of what arrives stay in their own ears
    #[test]
    fn a_clip_still_on_the_way_is_silent_in_whole_frames_and_then_plays_from_its_start() {
        let rate = NonZero::new(44100).unwrap();
        let mut clip = Clip::pending(two(), rate, 2);
        let filled = clip.clone();
        assert_eq!(clip.next(), Some(0.0));
        filled.fill(vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(clip.collect::<Vec<_>>(), [0.0, 1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_pending_clip_knows_its_length_and_a_looped_one_goes_round() {
        let rate = NonZero::new(100).unwrap();
        let clip = Clip::pending(NonZero::new(1).unwrap(), rate, 250);
        assert_eq!(clip.total_duration(), Some(std::time::Duration::from_millis(2500)));
        clip.fill(vec![0.5, -0.5]);
        assert_eq!(clip.looped().panned(1.0, 0.0).take(6).collect::<Vec<_>>(), [0.5, 0.0, -0.5, 0.0, 0.5, 0.0]);
    }

    #[test]
    fn a_clip_whose_file_failed_ends() {
        let clip = Clip::pending(two(), NonZero::new(44100).unwrap(), 10).looped();
        clip.fill(Vec::new());
        assert_eq!(clip.collect::<Vec<f32>>(), Vec::<f32>::new());
    }
}
