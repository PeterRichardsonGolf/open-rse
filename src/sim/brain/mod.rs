//! The elite operatives' rules (the `rainbow_ai elite` setting): each takes a plain situation and
//! gives a decision, and none reads the game. The squad's elite glue (`squad::elite`) fills the
//! situations from the game and turns the decisions into each member's keys.
//!
//! Every random choice a rule makes comes from `hash01`, never from the game's own dice, so a
//! run plays the same from the same seed and the game's draws are left as they were.

pub mod balance;
pub mod cover;
pub mod dominate;
pub mod entry;
pub mod fire;
pub mod perceive;
pub mod pinned;
pub mod react;
pub mod reload;
pub mod skill;
pub mod target;
pub mod utility;
pub mod watch;

/// One round of splitmix64
fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A number in [0, 1) made from three: the same three always give the same number, and any
/// change to one of them gives another. The brain draws with (member slot, tick, a salt of its
/// own for each kind of choice mixed with the run's seed).
pub fn hash01(a: u64, b: u64, salt: u64) -> f32 {
    let x = splitmix(splitmix(splitmix(salt) ^ a) ^ b);
    (x >> 40) as f32 / (1u64 << 24) as f32
}
