//! Movies: an MPEG-1 program stream (ISO 11172-1) with MPEG-1 video (ISO 11172-2) and MPEG
//! audio layer II (ISO 11172-3), decoded from the published standards. Uses the standard
//! library only. A broken or cut file ends, or goes on at the next picture or frame.

mod audio;
mod bits;
mod ps;
mod tables;
mod video;
mod window;

#[cfg(test)]
mod tests;

pub use audio::Sounds;
pub use video::Pictures;

/// One decoded picture: full-size luma, chroma at half the width and height (rounded up).
pub struct Picture {
    pub y: Vec<u8>,
    pub cb: Vec<u8>,
    pub cr: Vec<u8>,
    /// Seconds from the start of the movie.
    pub time: f64,
}

impl Picture {
    /// The picture as `width` by `height` pixels of red, green, blue and opacity: luma 16 to 235
    /// and chroma about 128, as ITU-R BT.601 has them.
    pub fn rgba(&self, width: usize, height: usize) -> Vec<u8> {
        let chroma_width = width.div_ceil(2);
        let mut out = vec![255; width * height * 4];
        for (row, (pixels, luma)) in out.chunks_exact_mut(width * 4).zip(self.y.chunks_exact(width)).enumerate() {
            let at = row / 2 * chroma_width;
            for (col, (pixel, y)) in pixels.chunks_exact_mut(4).zip(luma).enumerate() {
                let (cb, cr) = (self.cb[at + col / 2] as i32 - 128, self.cr[at + col / 2] as i32 - 128);
                // In 256ths: 1.164, 1.596, 0.392, 0.813, 2.017.
                let y = 298 * (*y as i32 - 16) + 128;
                for (out, value) in pixel.iter_mut().zip([y + 409 * cr, y - 100 * cb - 208 * cr, y + 516 * cb]) {
                    *out = (value >> 8).clamp(0, 255) as u8;
                }
            }
        }
        out
    }
}

/// One piece of sound: interleaved samples at full scale 1.0.
pub struct Sound {
    pub samples: Vec<f32>,
    pub time: f64,
}

/// An open movie. Its pictures and its sound are read on their own, in any order.
pub struct Movie {
    pub pictures: Pictures,
    pub sounds: Sounds,
}

/// The largest file that is taken for a movie, in bytes.
const MAX_FILE: u64 = 256 * 1024 * 1024;

/// Time stamps count 90,000 a second in 33 bits, and then from 0 again.
const TICKS: f64 = 90_000.0;
const WRAP: u64 = 1 << 33;

impl Movie {
    /// None when `data` is not a program stream with MPEG-1 video.
    pub fn new(data: &[u8]) -> Option<Movie> {
        let (video, audio) = ps::split(data).filter(|_| data.len() as u64 <= MAX_FILE)?;
        Movie::of(video, audio)
    }

    fn of(video: ps::Stream, audio: ps::Stream) -> Option<Movie> {
        let (mut seen, mut heard) = (video.stamp, audio.stamp);
        // The two streams' stamps share a clock: half its round apart, one of them has wrapped.
        if let (Some(v), Some(a)) = (&mut seen, &mut heard) {
            if v.1 + WRAP / 2 < a.1 {
                v.1 += WRAP;
            } else if a.1 + WRAP / 2 < v.1 {
                a.1 += WRAP;
            }
        }
        let mut pictures = Pictures::new(video.bytes)?;
        let mut sounds = Sounds::new(audio.bytes);
        // Where each stream begins on that clock, in seconds: its stamp, less what comes before
        // what the stamp is of. A picture's place is that in the order they are shown.
        let seen = seen.map(|(at, t)| t as f64 / TICKS - pictures.place_after(at) as f64 / pictures.frame_rate());
        let heard = heard.filter(|_| sounds.sample_rate() > 0).map(|(at, t)| {
            t as f64 / TICKS - sounds.samples_before(at) as f64 / sounds.sample_rate() as f64
        });
        // The earlier one is the movie's start.
        let start = seen.into_iter().chain(heard).fold(f64::INFINITY, f64::min);
        pictures.offset = seen.map_or(0.0, |t| t - start);
        sounds.offset = heard.map_or(0.0, |t| t - start);
        Some(Movie { pictures, sounds })
    }

    /// As `new`, from a reader. The file is let go before the first picture is decoded.
    pub fn read(reader: impl std::io::Read) -> std::io::Result<Option<Movie>> {
        Movie::read_within(reader, MAX_FILE)
    }

    fn read_within(reader: impl std::io::Read, limit: u64) -> std::io::Result<Option<Movie>> {
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(reader, limit + 1), &mut data)?;
        if data.len() as u64 > limit {
            return Ok(None);
        }
        let streams = ps::split(&data);
        drop(data);
        Ok(streams.and_then(|(video, audio)| Movie::of(video, audio)))
    }
}
