use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Writes a stream bit by bit, so that the tests can build movies of their own.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    free: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().unwrap() |= (((value >> i) & 1) as u8) << self.free;
        }
    }
    fn code(&mut self, bits: &str) {
        for c in bits.chars().filter(|c| *c != ' ') {
            self.put((c == '1') as u32, 1);
        }
    }
    fn start(&mut self, code: u8) {
        self.free = 0;
        self.bytes.extend_from_slice(&[0, 0, 1, code]);
    }
}

/// Wraps elementary streams in a program stream of one pack and one packet each.
fn program(video: &[u8], audio: &[u8]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0xBA, 0x21, 0, 1, 0, 1, 0x80, 0, 1];
    for (id, es) in [(0xE0u8, video), (0xC0, audio)] {
        for chunk in es.chunks(2000) {
            out.extend_from_slice(&[0, 0, 1, id]);
            out.extend_from_slice(&((chunk.len() + 1) as u16).to_be_bytes());
            out.push(0x0F); // no time stamps
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&[0, 0, 1, 0xB9]);
    out
}

fn sequence(b: &mut Bits, width: u32, height: u32) {
    b.start(0xB3);
    b.put(width, 12);
    b.put(height, 12);
    b.put(1, 4);
    b.put(3, 4); // 25 pictures a second
    b.put(0x3FFFF, 18);
    b.put(1, 1);
    b.put(20, 10);
    b.put(0, 3);
    b.start(0xB8);
    b.put(0, 25);
    b.put(1, 1); // closed group
    b.put(0, 1);
}

fn picture(b: &mut Bits, temporal: u32, kind: u32) {
    b.start(0x00);
    b.put(temporal, 10);
    b.put(kind, 3);
    b.put(0xFFFF, 16);
    if kind >= 2 {
        b.put(0, 1);
        b.put(1, 3); // forward code 1: -16..15 half pixels
    }
    if kind == 3 {
        b.put(0, 1);
        b.put(1, 3);
    }
    b.put(0, 1);
}

fn slice(b: &mut Bits) {
    b.start(0x01);
    b.put(2, 5); // quantiser scale
    b.put(0, 1);
}

/// An intra macroblock of flat blocks: the first luma block steps by `diff`, the rest repeat.
fn flat_intra(b: &mut Bits, diff: i32) {
    let size = 32 - diff.unsigned_abs().leading_zeros();
    let luma = ["100", "00", "01", "101", "110", "1110", "11110", "111110"];
    for block in 0..4 {
        let (size, diff) = if block == 0 { (size, diff) } else { (0, 0) };
        b.code(luma[size as usize]);
        if size > 0 {
            let field = if diff > 0 { diff } else { diff + (1 << size) - 1 };
            b.put(field as u32, size);
        }
        b.code("10"); // end of block
    }
    for _ in 0..2 {
        b.code("00 10");
    }
}

/// An intra picture of two macroblocks side by side: 128 + `left` and 128 + `left` + `step`.
fn intra_picture(b: &mut Bits, temporal: u32, left: i32, step: i32) {
    picture(b, temporal, 1);
    slice(b);
    b.code("1"); // increment 1
    b.code("1"); // intra
    flat_intra(b, left);
    b.code("1");
    b.code("1");
    flat_intra(b, step);
}

fn luma(p: &Picture, width: usize, x: usize, y: usize) -> u8 {
    p.y[y * width + x]
}

#[test]
fn an_intra_picture_has_the_coded_shades() {
    let mut b = Bits::default();
    sequence(&mut b, 32, 16);
    intra_picture(&mut b, 0, 40, 20);
    b.start(0xB7);
    let mut movie = Movie::new(&program(&b.bytes, &[])).expect("opens");
    assert_eq!(movie.pictures.size(), (32, 16));
    assert_eq!(movie.pictures.frame_rate(), 25.0);
    let p = movie.pictures.next().expect("one picture");
    assert_eq!((p.y.len(), p.cb.len(), p.cr.len()), (512, 128, 128));
    assert_eq!(luma(&p, 32, 3, 3), 168);
    assert_eq!(luma(&p, 32, 20, 9), 188);
    assert_eq!((p.cb[0], p.cr[127]), (128, 128));
    assert_eq!(p.time, 0.0);
    assert!(movie.pictures.next().is_none());
}

#[test]
fn predicted_and_between_pictures_move_copy_and_average() {
    let mut b = Bits::default();
    sequence(&mut b, 32, 16);
    intra_picture(&mut b, 0, 40, 40); // shades 168 and 208
    // P, shown third: the left macroblock is the reference moved 8 pixels (16 half pixels back),
    // the right one is copied with no vector.
    picture(&mut b, 2, 2);
    slice(&mut b);
    b.code("1");
    b.code("001"); // forward only
    b.code("0000 0011 001"); // -16 half pixels
    b.code("1"); // no vertical motion
    b.code("1");
    b.code("001");
    b.code("0000 0011 001"); // from -16: the difference wraps back to 0
    b.code("1");
    // B, shown second: the average of both.
    picture(&mut b, 1, 3);
    slice(&mut b);
    b.code("1");
    b.code("10"); // both directions, no coefficients
    b.code("1 1 1 1"); // all vectors zero
    b.code("1");
    b.code("10");
    // The right one takes its earlier half 8 pixels to the left: 168 there, 208 in the later.
    b.code("0000 0011 001"); // forward, -16 half pixels
    b.code("1 1 1");
    b.start(0xB7);
    let mut movie = Movie::new(&program(&b.bytes, &[])).expect("opens");
    let shown: Vec<Picture> = movie.pictures.by_ref().collect();
    assert_eq!(shown.len(), 3);
    assert_eq!(shown.iter().map(|p| p.time).collect::<Vec<_>>(), [0.0, 0.04, 0.08]);
    let (i, between, p) = (&shown[0], &shown[1], &shown[2]);
    assert_eq!((luma(i, 32, 4, 4), luma(i, 32, 20, 4)), (168, 208));
    // The vector leaves the picture on the left: the edge is repeated.
    assert_eq!((luma(p, 32, 4, 4), luma(p, 32, 12, 4), luma(p, 32, 20, 4)), (168, 168, 208));
    assert_eq!(luma(between, 32, 4, 4), 168);
    // Halfway between the two references.
    assert_eq!(luma(between, 32, 20, 4), 188);
}

/// A layer II frame at 44.1 kHz, 192 kbit/s stereo, with no subband allocated: silence.
fn silent_frame() -> Vec<u8> {
    let mut frame = vec![0xFF, 0xFD, 0xA0, 0x00];
    frame.resize(144 * 192_000 / 44_100, 0);
    frame
}

#[test]
fn a_silent_sound_frame_gives_silence() {
    let mut b = Bits::default();
    sequence(&mut b, 32, 16);
    let audio = [silent_frame(), silent_frame()].concat();
    let mut movie = Movie::new(&program(&b.bytes, &audio)).expect("opens");
    assert_eq!(movie.sounds.sample_rate(), 44_100);
    assert_eq!(movie.sounds.channels(), 2);
    let first = movie.sounds.next().expect("a frame");
    let second = movie.sounds.next().expect("a frame");
    assert_eq!(first.samples.len(), 2 * 1152);
    assert!(first.samples.iter().all(|s| *s == 0.0));
    assert_eq!(first.time, 0.0);
    assert!((second.time - 1152.0 / 44_100.0).abs() < 1e-9);
    assert!(movie.sounds.next().is_none());
}

/// Every picture and frame of a movie, which must come to an end.
fn drain(data: &[u8]) -> (usize, usize) {
    let Some(mut movie) = Movie::new(data) else { return (0, 0) };
    let pictures = movie.pictures.by_ref().take(10_000).count();
    let sounds = movie.sounds.by_ref().take(10_000).count();
    assert!(pictures < 10_000 && sounds < 10_000, "runs on and on");
    (pictures, sounds)
}

fn small_movie() -> Vec<u8> {
    let mut b = Bits::default();
    sequence(&mut b, 32, 16);
    for n in 0..5 {
        intra_picture(&mut b, n, 40, 20);
    }
    let audio = [silent_frame(), silent_frame(), silent_frame()].concat();
    program(&b.bytes, &audio)
}

#[test]
fn a_cut_or_broken_file_ends() {
    let whole = small_movie();
    assert_eq!(drain(&whole), (5, 3));
    for end in 0..whole.len() {
        drain(&whole[..end]);
    }
    assert_eq!(drain(&vec![0; 100_000]), (0, 0));
    // Noise, alone and after real headers, and single damaged bytes.
    let mut seed = 0x2545_F491u32;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    for _ in 0..50 {
        let junk: Vec<u8> = (0..5_000).map(|_| noise()).collect();
        drain(&junk);
        drain(&[&whole[..60], &junk[..]].concat());
        let mut hurt = whole.clone();
        for _ in 0..8 {
            let at = u32::from_le_bytes([noise(), noise(), 0, 0]) as usize % hurt.len();
            hurt[at] = noise();
        }
        drain(&hurt);
    }
}

#[test]
fn a_file_that_is_no_program_stream_does_not_open() {
    assert!(Movie::new(b"RIFF\0\0\0\0AVI LIST").is_none());
    assert!(Movie::new(&[]).is_none());
}

/// The reference decoder's output for `file`: from the folder `RR_VIDEO_REF` (made beforehand),
/// else by running ffmpeg. None when neither is there.
fn reference(file: &Path, name: &str, video: bool) -> Option<Vec<u8>> {
    if let Some(dir) = std::env::var_os("RR_VIDEO_REF") {
        let ext = if video { "yuv" } else { "f32" };
        return std::fs::read(PathBuf::from(dir).join(format!("{name}.{ext}"))).ok();
    }
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error"]);
    if !video {
        ffmpeg.args(["-c:a", "mp2float"]);
    }
    ffmpeg.arg("-i").arg(file);
    if video {
        ffmpeg.args(["-frames:v", "300", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    } else {
        ffmpeg.args(["-t", "10", "-map", "0:a", "-f", "f32le", "-"]);
    }
    let out = ffmpeg.output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// The movies to compare: the game's intro, and any others named in `RR_VIDEO_FILES`
/// (paths separated by `:`).
fn real_movies() -> Vec<(String, PathBuf)> {
    let data = PathBuf::from(std::env::var_os("RR_DATA").unwrap_or_else(|| "data".into()));
    let mut files = vec![("bointro".to_string(), data.join("video/BOintro.mpg"))];
    if let Ok(more) = std::env::var("RR_VIDEO_FILES") {
        for path in more.split(':').filter(|p| !p.is_empty()).map(PathBuf::from) {
            let name = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
            files.push((name, path));
        }
    }
    files.retain(|(_, path)| path.is_file());
    files
}

#[test]
fn the_real_movies_decode_as_the_reference_decoder_does() {
    for (name, path) in real_movies() {
        let data = std::fs::read(&path).unwrap();
        let mut movie = Movie::new(&data).expect("a real movie opens");
        let (w, h) = movie.pictures.size();
        let Some(want) = reference(&path, &name, true) else {
            eprintln!("SKIPPED: no reference for {name}");
            continue;
        };
        let (luma, chroma) = (w * h, w.div_ceil(2) * h.div_ceil(2));
        let frame = luma + 2 * chroma;
        let count = (want.len() / frame).min(300);
        assert!(count > 0);
        let (mut worst, mut total) = (f64::INFINITY, 0.0);
        for (n, want) in want.chunks_exact(frame).take(count).enumerate() {
            let got = movie.pictures.next().unwrap_or_else(|| panic!("{name}: ends at picture {n}"));
            let sum: u64 = got
                .y
                .iter()
                .chain(&got.cb)
                .chain(&got.cr)
                .zip(want)
                .map(|(a, b)| (*a as i64 - *b as i64).pow(2) as u64)
                .sum();
            let psnr = 10.0 * (255.0 * 255.0 / (sum as f64 / frame as f64).max(1e-6)).log10();
            assert!(psnr > 45.0, "{name}: picture {n} is {psnr:.1} dB from the reference");
            worst = worst.min(psnr);
            total += psnr;
        }
        let want = reference(&path, &name, false).expect("the sound reference");
        let want: Vec<f32> =
            want.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let mut got = Vec::new();
        while got.len() < want.len() {
            match movie.sounds.next() {
                Some(piece) => got.extend(piece.samples),
                None => break,
            }
        }
        assert!(got.len() >= want.len(), "{name}: {} samples of {}", got.len(), want.len());
        let error = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(error < 0.001, "{name}: the sound is off by {error} of full scale");
        eprintln!(
            "{name} {w}x{h} {:.3}/s, {} Hz {} ch: {count} pictures, PSNR worst {worst:.1} dB mean {:.1} dB; \
             {} samples, worst error {error:.6}",
            movie.pictures.frame_rate(),
            movie.sounds.sample_rate(),
            movie.sounds.channels(),
            total / count as f64,
            want.len(),
        );
    }
}

/// `cargo test --release -- --ignored a_picture_decodes_well_under`
#[test]
#[ignore = "a timing, for release builds"]
fn a_picture_decodes_well_under_four_milliseconds() {
    for (name, path) in real_movies() {
        let mut movie = Movie::new(&std::fs::read(&path).unwrap()).unwrap();
        let start = std::time::Instant::now();
        let count = movie.pictures.by_ref().take(900).count();
        let each = start.elapsed().as_secs_f64() * 1000.0 / count as f64;
        eprintln!("{name}: {count} pictures, {each:.2} ms each");
        assert!(each < 4.0, "{name}: {each:.2} ms a picture");
    }
}

/// A program stream of one pack whose packets are given one by one, each with its time stamp.
fn stamped(packets: &[(u8, Option<u64>, &[u8])]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0xBA, 0x21, 0, 1, 0, 1, 0x80, 0, 1];
    for (id, time, es) in packets {
        let head = match time {
            Some(t) => vec![
                0x21 | (t >> 29 & 0x0E) as u8,
                (t >> 22) as u8,
                (t >> 14) as u8 | 1,
                (t >> 7) as u8,
                (t << 1) as u8 | 1,
            ],
            None => vec![0x0F],
        };
        out.extend_from_slice(&[0, 0, 1, *id]);
        out.extend_from_slice(&((head.len() + es.len()) as u16).to_be_bytes());
        out.extend_from_slice(&head);
        out.extend_from_slice(es);
    }
    out.extend_from_slice(&[0, 0, 1, 0xB9]);
    out
}

fn one_picture(temporal: u32, with_header: bool) -> Vec<u8> {
    let mut b = Bits::default();
    if with_header {
        sequence(&mut b, 32, 16);
    }
    intra_picture(&mut b, temporal, 40, 20);
    b.bytes
}

#[test]
fn time_stamps_that_wrap_at_33_bits_stay_together() {
    let (video, audio) = (one_picture(0, true), silent_frame());
    // The sound begins a tenth of a second after the picture, past the wrap.
    let movie = Movie::new(&stamped(&[(0xE0, Some((1 << 33) - 4500), &video), (0xC0, Some(4500), &audio)])).expect("opens");
    assert_eq!(movie.pictures.offset, 0.0);
    assert!((movie.sounds.offset() - 0.1).abs() < 1e-9, "{}", movie.sounds.offset());
}

#[test]
fn a_time_stamp_is_that_of_what_begins_in_its_packet() {
    let (first, second) = (one_picture(0, true), one_picture(1, false));
    let frame = silent_frame();
    // The second picture, a twenty-fifth of a second after the first, has the stamp; the sound starts at it.
    let movie = Movie::new(&stamped(&[(0xE0, None, &first), (0xE0, Some(9000), &second), (0xC0, Some(9000), &frame)])).expect("opens");
    assert_eq!(movie.pictures.offset, 0.0);
    assert!((movie.sounds.offset() - 0.04).abs() < 1e-9, "{}", movie.sounds.offset());
    // The same for sound: its second frame has the stamp, so the first one is a frame earlier.
    let movie = Movie::new(&stamped(&[(0xE0, Some(9000), &first), (0xC0, None, &frame), (0xC0, Some(9000), &frame)])).expect("opens");
    assert_eq!(movie.sounds.offset(), 0.0);
    assert!((movie.pictures.offset - 1152.0 / 44_100.0).abs() < 1e-9, "{}", movie.pictures.offset);
}

/// A group's header: whether it is closed, and whether its link to the group before is broken.
fn group(b: &mut Bits, closed: u32, broken: u32) {
    b.start(0xB8);
    b.put(0, 25);
    b.put(closed, 1);
    b.put(broken, 1);
}

/// A picture between two others that copies the average of both.
fn between_picture(b: &mut Bits, temporal: u32) {
    picture(b, temporal, 3);
    slice(b);
    for _ in 0..2 {
        b.code("1");
        b.code("10");
        b.code("1 1 1 1");
    }
}

#[test]
fn a_broken_links_leading_pictures_are_not_shown_and_keep_their_time() {
    let mut b = Bits::default();
    sequence(&mut b, 32, 16);
    intra_picture(&mut b, 0, 40, 20);
    group(&mut b, 0, 1);
    intra_picture(&mut b, 2, 60, 20);
    between_picture(&mut b, 0);
    between_picture(&mut b, 1);
    b.start(0xB7);
    let movie = Movie::new(&program(&b.bytes, &[])).expect("opens");
    let shown: Vec<(u8, f64)> = movie.pictures.map(|p| (p.y[0], p.time)).collect();
    assert_eq!(shown, [(168, 0.0), (188, 0.12)]);
}

#[test]
fn a_picture_that_is_not_whole_is_neither_shown_nor_followed() {
    // A later picture with nothing after its slice's header, and one with only the first of its two blocks.
    for blocks in 0..2 {
        let mut b = Bits::default();
        sequence(&mut b, 32, 16);
        intra_picture(&mut b, 0, 40, 20);
        picture(&mut b, 1, 2);
        slice(&mut b);
        for _ in 0..blocks {
            b.code("1");
            b.code("001");
            b.code("1 1");
        }
        b.start(0xB7);
        let movie = Movie::new(&program(&b.bytes, &[])).expect("opens");
        assert_eq!(movie.pictures.count(), 1, "{blocks} blocks");
    }
}

#[test]
fn a_file_too_large_to_be_a_movie_does_not_open() {
    let mut b = Bits::default();
    sequence(&mut b, 4095, 4095);
    assert!(Movie::new(&program(&b.bytes, &[])).is_none(), "a picture of 4095 by 4095");
    let mut b = Bits::default();
    sequence(&mut b, 1920, 1080);
    assert!(Movie::new(&program(&b.bytes, &[])).is_some());
    let whole = small_movie();
    let read = |limit| Movie::read_within(&whole[..], limit).unwrap().is_some();
    assert!(read(whole.len() as u64) && !read(whole.len() as u64 - 1));
}
