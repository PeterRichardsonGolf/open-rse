//! Plays the movie the menus ask for: its pictures by the clock of its sound.

use std::num::NonZero;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use rogue_reborn::shell::Shell;
use rogue_reborn::shell::movie::Clock;
use rogue_reborn::sound::Sound;
use rogue_reborn::video::{Movie, Picture, Pictures};

/// How many pieces of sound (1152 samples a channel each) are decoded before the mixer asks
const AHEAD_PIECES: usize = 32;

/// Decodes `pieces` on a thread of their own, as far ahead as the queue has room. The thread ends
/// with the pieces, or when the queue is let go.
fn decode_ahead(pieces: impl Iterator<Item = Vec<f32>> + Send + 'static) -> Receiver<Vec<f32>> {
    let (send, queue) = std::sync::mpsc::sync_channel(AHEAD_PIECES);
    std::thread::spawn(move || {
        for piece in pieces {
            if send.send(piece).is_err() {
                break;
            }
        }
    });
    queue
}

/// A movie's sound as the mixer takes it, counted: silence until the sound's time, then the queue
struct Stream {
    queue: Receiver<Vec<f32>>,
    piece: std::vec::IntoIter<f32>,
    /// Samples of silence still to come before the first
    lead: u64,
    channels: NonZero<u16>,
    rate: NonZero<u32>,
    taken: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
}

impl Stream {
    fn new(queue: Receiver<Vec<f32>>, lead: u64, channels: NonZero<u16>, rate: NonZero<u32>, taken: Arc<AtomicU64>, ended: Arc<AtomicBool>) -> Stream {
        Stream { queue, piece: Vec::new().into_iter(), lead, channels, rate, taken, ended }
    }
}

impl Iterator for Stream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        loop {
            let sample = if self.lead > 0 {
                self.lead -= 1;
                Some(0.0)
            } else {
                self.piece.next()
            };
            if let Some(sample) = sample {
                self.taken.fetch_add(1, Ordering::Relaxed);
                return Some(sample);
            }
            match self.queue.try_recv() {
                Ok(piece) => self.piece = piece.into_iter(),
                // Not decoded yet: silence, and the movie's time stands
                Err(TryRecvError::Empty) => return Some(0.0),
                Err(TryRecvError::Disconnected) => {
                    self.ended.store(true, Ordering::Relaxed);
                    return None;
                }
            }
        }
    }
}

impl rodio::Source for Stream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

/// The movie's sound while it is heard
struct Heard {
    /// Dropped with the movie, which stops it
    _player: rodio::Player,
    taken: Arc<AtomicU64>,
    ended: Arc<AtomicBool>,
    samples_a_second: f64,
}

struct Playing {
    serial: u32,
    pictures: Pictures,
    next: Option<Picture>,
    size: (usize, usize),
    sound: Option<Heard>,
    clock: Clock,
    /// Seconds since the movie started, and when they were last counted
    real: f64,
    counted: Option<Instant>,
    time: f64,
    /// When the picture last due has had its time
    end: f64,
    /// The picture due now, as colours, and its number
    rgba: Vec<u8>,
    number: u64,
}

/// What there is to draw
pub struct Shown<'a> {
    pub rgba: &'a [u8],
    pub size: (usize, usize),
    /// Changes when the picture does
    pub key: (u32, u64),
}

#[derive(Default)]
pub struct MoviePlayer {
    playing: Option<Playing>,
}

fn open(path: &Path, serial: u32, sound: Option<&mut Sound>) -> Result<Playing, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let Movie { mut pictures, sounds } = Movie::read(file).map_err(|e| e.to_string())?.ok_or("not an MPEG-1 movie")?;
    let next = pictures.next();
    if next.is_none() {
        return Err("no picture in it".to_string());
    }
    let sound = sound.and_then(|snd| {
        let (channels, rate) = (NonZero::new(sounds.channels())?, NonZero::new(sounds.sample_rate())?);
        let (taken, ended) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let lead = (sounds.offset() * rate.get() as f64).round() as u64 * channels.get() as u64;
        let stream = Stream::new(decode_ahead(sounds.map(|p| p.samples)), lead, channels, rate, taken.clone(), ended.clone());
        let samples_a_second = rate.get() as f64 * channels.get() as f64;
        Some(Heard { _player: snd.play_stream(stream)?, taken, ended, samples_a_second })
    });
    let size = pictures.size();
    Ok(Playing { serial, pictures, next, size, sound, clock: Clock::default(), real: 0.0, counted: None, time: 0.0, end: 0.0, rgba: Vec::new(), number: 0 })
}

impl Playing {
    /// Moves on by one frame of the display; false when the movie has ended
    fn advance(&mut self, step: Option<f64>) -> bool {
        let now = Instant::now();
        self.real += match (step, self.counted) {
            (Some(step), Some(_)) => step,
            (None, Some(then)) => now.duration_since(then).as_secs_f64(),
            (_, None) => 0.0,
        };
        self.counted = Some(now);
        let heard = self.sound.as_ref().filter(|h| !h.ended.load(Ordering::Relaxed)).map(|h| {
            h.taken.load(Ordering::Relaxed) as f64 / h.samples_a_second
        });
        self.time = self.clock.read(self.real, heard);
        let mut due = None;
        while self.next.as_ref().is_some_and(|p| p.time <= self.time) {
            due = self.next.take();
            self.next = self.pictures.next();
        }
        if let Some(picture) = due {
            self.rgba = picture.rgba(self.size.0, self.size.1);
            self.number += 1;
            // The last picture has its own time on the screen
            self.end = picture.time + 1.0 / self.pictures.frame_rate();
        }
        self.next.is_some() || self.time < self.end
    }
}

impl MoviePlayer {
    /// One frame: opens the movie the shell asks for when it is a new one, moves it on, and tells
    /// the shell when it is over or cannot be read. `step` fixes the real time a frame takes.
    pub fn update(&mut self, shell: &mut Shell, sound: Option<&mut Sound>, step: Option<f64>) {
        let Some((path, serial)) = shell.movie() else {
            self.playing = None;
            return;
        };
        if self.playing.as_ref().is_none_or(|p| p.serial != serial) {
            self.playing = None;
            match open(path, serial, sound) {
                Ok(p) => {
                    println!("movie: {} ({}x{})", path.display(), p.size.0, p.size.1);
                    self.playing = Some(p);
                }
                Err(why) => return shell.movie_failed(&why),
            }
        }
        if let Some(p) = self.playing.as_mut()
            && !p.advance(step)
        {
            self.playing = None;
            shell.movie_over();
        }
    }

    /// Seconds into the movie that plays
    pub fn time(&self) -> Option<f64> {
        self.playing.as_ref().map(|p| p.time)
    }

    pub fn shown(&self) -> Option<Shown<'_>> {
        let p = self.playing.as_ref().filter(|p| !p.rgba.is_empty())?;
        Some(Shown { rgba: &p.rgba, size: p.size, key: (p.serial, p.number) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    fn sound_is_decoded_ahead_on_another_thread_into_a_queue_with_an_end() {
        let made = Arc::new(AtomicUsize::new(0));
        let elsewhere = Arc::new(AtomicBool::new(true));
        let (count, other, here) = (made.clone(), elsewhere.clone(), std::thread::current().id());
        let queue = decode_ahead((0..).map(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            if std::thread::current().id() == here {
                other.store(false, Ordering::Relaxed);
            }
            vec![0.5; 4]
        }));
        std::thread::sleep(Duration::from_millis(200));
        let ahead = made.load(Ordering::Relaxed);
        assert!(ahead >= AHEAD_PIECES && ahead <= AHEAD_PIECES + 2, "{ahead}");
        assert!(elsewhere.load(Ordering::Relaxed));
        assert_eq!(queue.recv().unwrap(), vec![0.5; 4]);
    }

    #[test]
    fn sound_waits_for_its_time_and_an_empty_queue_is_silence_that_does_not_count() {
        let (send, queue) = std::sync::mpsc::sync_channel(4);
        let (taken, ended) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let one = NonZero::new(1).unwrap();
        // Two samples of silence before the movie's sound starts.
        let mut s = Stream::new(queue, 2, one, NonZero::new(2).unwrap(), taken.clone(), ended.clone());
        send.send(vec![0.25, 0.5]).unwrap();
        assert_eq!([s.next(), s.next(), s.next(), s.next()], [Some(0.0), Some(0.0), Some(0.25), Some(0.5)]);
        assert_eq!(s.next(), Some(0.0), "nothing decoded yet");
        assert_eq!(taken.load(Ordering::Relaxed), 4);
        drop(send);
        assert_eq!(s.next(), None);
        assert!(ended.load(Ordering::Relaxed));
    }
}
