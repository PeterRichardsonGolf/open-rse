//! The MPEG-1 program stream (ISO 11172-1): packs and packets.

use super::bits::start_code;

/// One elementary stream taken out of a program stream.
#[derive(Default)]
pub(crate) struct Stream {
    pub(crate) bytes: Vec<u8>,
    /// The first presentation time stamp, in ticks of 90 kHz, and the place in `bytes` where
    /// its packet's data begins: the stamp is that of what begins there or after.
    pub(crate) stamp: Option<(usize, u64)>,
    id: Option<u8>,
}

/// The first video and the first audio stream of a program stream; None when `data` is none.
pub(crate) fn split(data: &[u8]) -> Option<(Stream, Stream)> {
    let zeros = data.iter().take_while(|b| **b == 0).count();
    if zeros < 2 || !data[zeros..].starts_with(&[1, 0xBA]) {
        return None;
    }
    let (mut video, mut audio) = (Stream::default(), Stream::default());
    let mut at = 0;
    while let Some((start, id)) = start_code(data, at) {
        at = start + 4;
        // Pack headers and the end code have no length: the search goes on from here.
        if id < 0xBB {
            continue;
        }
        let Some(length) = data.get(at..at + 2) else { break };
        let end = (at + 2 + u16::from_be_bytes([length[0], length[1]]) as usize).min(data.len());
        let body = &data[at + 2..end];
        at = end;
        let stream = match id {
            0xE0..=0xEF => &mut video,
            0xC0..=0xDF => &mut audio,
            _ => continue,
        };
        if *stream.id.get_or_insert(id) != id {
            continue;
        }
        // Stuffing, then perhaps the buffer size, then the time stamps or the byte 0x0F.
        let mut head = body.iter().take_while(|b| **b == 0xFF).count();
        if body.get(head).is_some_and(|b| b >> 6 == 1) {
            head += 2;
        }
        let Some(mark) = body.get(head) else { continue };
        let skip = match mark >> 4 {
            2 => 5,
            3 => 10,
            _ => 1,
        };
        if skip > 1 && stream.stamp.is_none() {
            if let Some(t) = body.get(head..head + 5) {
                let t = t.iter().fold(0u64, |v, b| v << 8 | *b as u64);
                let time = (t >> 33 & 7) << 30 | (t >> 17 & 0x7FFF) << 15 | (t >> 1 & 0x7FFF);
                stream.stamp = Some((stream.bytes.len(), time));
            }
        }
        stream.bytes.extend_from_slice(body.get(head + skip..).unwrap_or(&[]));
    }
    Some((video, audio))
}
