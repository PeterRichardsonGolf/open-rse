//! The original's TEXTURE FILTERING and MIP SKIP: how a texture is sampled, how many smaller
//! levels it has, and what the smaller ones hold. Plain sums over texels; the uploads are the game's.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::cxp::Properties;

/// How a texture is read: enlarged, made smaller, and between its levels
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampling {
    /// Smooth when a texel covers more than a pixel
    pub enlarge_smooth: bool,
    /// Smooth when a texel covers less than a pixel
    pub reduce_smooth: bool,
    /// The smaller levels: not used, the nearest one, or a blend of the nearest two (true)
    pub levels: Option<bool>,
}

/// TEXTURE FILTERING's choice when nothing is saved: the smoothest (owner, 2027-01-01; as shipped it is Linear)
pub const DEFAULT_FILTERING: usize = 5;

static FILTERING: AtomicUsize = AtomicUsize::new(DEFAULT_FILTERING);
static MIP_SKIP: AtomicBool = AtomicBool::new(false);

/// Set as a level loads, before its textures are made
pub fn set(filtering: usize, mip_skip: bool) {
    FILTERING.store(filtering, Ordering::Relaxed);
    MIP_SKIP.store(mip_skip, Ordering::Relaxed);
}

pub fn filtering() -> usize {
    FILTERING.load(Ordering::Relaxed)
}

pub fn mip_skip() -> bool {
    MIP_SKIP.load(Ordering::Relaxed)
}

/// How a texture is sampled under TEXTURE FILTERING's `choice`. The choice is a ceiling: a texture
/// whose properties ask for smaller levels (`mipmapped`) asks for the smoothest sampling, any other
/// for plain smooth sampling with no levels, and each gets the lesser of the two. So only Nearest
/// changes a texture with no levels.
pub fn sampling(choice: usize, mipmapped: bool) -> Sampling {
    let asked = if mipmapped { 5 } else { 1 };
    match choice.min(asked) {
        0 => Sampling { enlarge_smooth: false, reduce_smooth: false, levels: None },
        1 => Sampling { enlarge_smooth: true, reduce_smooth: true, levels: None },
        2 => Sampling { enlarge_smooth: false, reduce_smooth: false, levels: Some(false) },
        3 => Sampling { enlarge_smooth: false, reduce_smooth: false, levels: Some(true) },
        // The original stopped its ceiling at 3, so its last two choices looked like Mip Linear
        4 => Sampling { enlarge_smooth: true, reduce_smooth: true, levels: Some(false) },
        _ => Sampling { enlarge_smooth: true, reduce_smooth: true, levels: Some(true) },
    }
}

/// How many levels a picture has, itself included, when its properties ask for `asked`: no more
/// than its shorter side can be halved
pub fn level_count(width: u32, height: u32, asked: i32) -> u32 {
    let halvings = width.min(height).checked_ilog2().unwrap_or(0);
    (asked.max(1) as u32).min(halvings).max(1)
}

/// The size a picture is loaded at: half under MIP SKIP, unless its properties say `nosubsample`.
/// A side is not halved below 8.
pub fn skipped_size(width: u32, height: u32, skip: bool, no_subsample: bool) -> (u32, u32) {
    if !skip || no_subsample {
        return (width, height);
    }
    let half = |side: u32| (side / 2).max(8).min(side);
    (half(width), half(height))
}

/// A picture (RGBA) made smaller: each texel is the average of those it covers, every channel. With
/// `keyed` a texel that covers any clear one is clear, so the key colour does not show at the edges
/// of what is cut out.
pub fn shrink(from: (u32, u32), rgba: &[u8], to: (u32, u32), keyed: bool) -> Vec<u8> {
    if to.0 >= from.0 && to.1 >= from.1 {
        return rgba.to_vec();
    }
    let ((w, h), (nw, nh)) = ((from.0 as usize, from.1 as usize), (to.0 as usize, to.1 as usize));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (mut sum, mut n, mut clear) = ([0u32; 4], 0u32, false);
            for sy in y * h / nh..(y + 1) * h / nh {
                for sx in x * w / nw..(x + 1) * w / nw {
                    let px = &rgba[(sy * w + sx) * 4..][..4];
                    clear |= px[3] == 0;
                    n += 1;
                    for (total, &c) in sum.iter_mut().zip(px) {
                        *total += u32::from(c);
                    }
                }
            }
            out.extend(if keyed && clear || n == 0 { [0; 4] } else { sum.map(|c| (c / n) as u8) });
        }
    }
    out
}

/// The pictures a texture is made of, the largest first, by its properties `p`: the whole picture (`size`,
/// `rgba`), halved under MIP SKIP, then its smaller levels. A level is the picture `p` names for it
/// (`named` reads one, RGBA) or else is made from the whole one.
pub fn levels_of(size: (u32, u32), rgba: &[u8], p: Option<&Properties>, skip: bool, named: impl Fn(&str) -> Option<(u32, u32, Vec<u8>)>) -> Vec<(u32, u32, Vec<u8>)> {
    let keyed = p.is_some_and(|p| p.color_key.is_some());
    let (w, h) = skipped_size(size.0, size.1, skip, p.is_some_and(|p| p.no_subsample));
    let mut out = vec![(w, h, shrink(size, rgba, (w, h), keyed))];
    let Some((asked, names)) = p.and_then(|p| p.mipmap.as_ref()) else { return out };
    for n in 1..level_count(w, h, *asked) {
        let to = (w >> n, h >> n);
        let own = names.get(n as usize - 1).and_then(|name| named(name)).filter(|own| own.0 >= to.0 && own.1 >= to.1);
        let px = match own {
            Some((ow, oh, px)) => shrink((ow, oh), &px, to, keyed),
            None => shrink((w, h), &out[0].2, to, keyed),
        };
        out.push((to.0, to.1, px));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_textures_pictures_follow_its_properties() {
        let grey = |w: u32, h: u32, c: u8| [c, c, c, 255].repeat((w * h) as usize);
        let none = |_: &str| None;
        let sizes = |l: &[(u32, u32, Vec<u8>)]| l.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>();
        let px = grey(64, 32, 40);
        assert_eq!(levels_of((64, 32), &px, None, false, none), [(64, 32, px.clone())]);
        let p = Properties { mipmap: Some((4, Vec::new())), ..Properties::default() };
        let l = levels_of((64, 32), &px, Some(&p), false, none);
        assert_eq!(sizes(&l), [(64, 32), (32, 16), (16, 8), (8, 4)]);
        assert!(l.iter().all(|l| l.2 == grey(l.0, l.1, 40)));
        assert_eq!(sizes(&levels_of((64, 32), &px, Some(&p), true, none)), [(32, 16), (16, 8), (8, 4), (4, 2)]);
        // A level the entry names a picture for is that picture
        let p = Properties { mipmap: Some((3, vec!["half.bmp".to_string()])), no_subsample: true, ..Properties::default() };
        let l = levels_of((64, 32), &px, Some(&p), true, |name| (name == "half.bmp").then(|| (32, 16, grey(32, 16, 90))));
        assert_eq!(l.iter().map(|l| (l.0, l.2[0])).collect::<Vec<_>>(), [(64, 40), (32, 90), (16, 40)]);
    }

    fn s(enlarge_smooth: bool, reduce_smooth: bool, levels: Option<bool>) -> Sampling {
        Sampling { enlarge_smooth, reduce_smooth, levels }
    }

    #[test]
    fn a_texture_with_smaller_levels_is_sampled_as_the_choice_says() {
        let at: Vec<Sampling> = (0..6).map(|c| sampling(c, true)).collect();
        assert_eq!(at, [
            s(false, false, None),
            s(true, true, None),
            s(false, false, Some(false)),
            s(false, false, Some(true)),
            // The original gave these two the choice above's sampling, so they were blocky up close
            s(true, true, Some(false)),
            s(true, true, Some(true)),
        ]);
    }

    #[test]
    fn a_texture_without_smaller_levels_is_smooth_unless_the_choice_is_nearest() {
        assert_eq!(sampling(0, false), s(false, false, None));
        for choice in 1..6 {
            assert_eq!(sampling(choice, false), s(true, true, None), "{choice}");
        }
    }

    #[test]
    fn a_texture_has_the_levels_its_entry_asks_for_but_no_more_than_its_shorter_side_halves() {
        assert_eq!(level_count(256, 256, 4), 4);
        assert_eq!(level_count(64, 16, 4), 4);
        assert_eq!(level_count(256, 8, 4), 3);
        assert_eq!(level_count(256, 256, 2), 2);
        for asked in [1, 0, -3] {
            assert_eq!(level_count(256, 256, asked), 1, "{asked}");
        }
        assert_eq!(level_count(1, 64, 4), 1, "the picture itself is always there");
    }

    #[test]
    fn mip_skip_halves_a_texture_that_does_not_forbid_it_and_none_below_8() {
        assert_eq!(skipped_size(256, 128, true, false), (128, 64));
        assert_eq!(skipped_size(256, 128, true, true), (256, 128));
        assert_eq!(skipped_size(256, 128, false, false), (256, 128));
        assert_eq!(skipped_size(64, 8, true, false), (32, 8));
        assert_eq!(skipped_size(4, 4, true, false), (4, 4));
    }

    #[test]
    fn a_smaller_picture_holds_the_average_of_the_texels_each_of_its_own_covers() {
        // Two blocks of 2 x 2, side by side
        let row = |a: [u8; 4], b: [u8; 4], c: [u8; 4], d: [u8; 4]| [a, b, c, d].concat();
        let px = [
            row([10, 0, 0, 255], [20, 0, 0, 255], [0, 100, 0, 0], [0, 100, 0, 255]),
            row([30, 0, 0, 255], [41, 0, 0, 255], [0, 100, 0, 255], [0, 100, 0, 255]),
        ].concat();
        // 101 / 4 is cut to 25; every channel is averaged, the alpha too
        assert_eq!(shrink((4, 2), &px, (2, 1), false), [25, 0, 0, 255, 0, 100, 0, 191]);
        // With a key colour, a block with a clear texel is clear, so no key colour shows at its edge
        assert_eq!(shrink((4, 2), &px, (2, 1), true)[4..], [0, 0, 0, 0]);
        assert_eq!(shrink((4, 2), &px, (4, 2), false), px, "the same size: the same picture");
    }
}
