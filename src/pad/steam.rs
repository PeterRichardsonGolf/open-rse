//! Steam Input in the way of a pad. When Steam runs with its desktop layout on, it can turn the pad into a
//! keyboard and a mouse before this program sees it. What SDL can tell is two things: it finds Steam's virtual pad
//! (vendor 0x28de, product 0x11ff, which `detect::classify` knows), or Steam names its virtual pads' info file in
//! the `SteamVirtualGamepadInfo` environment variable (SDL reads them from it). The device choice (a real pad first,
//! Steam's virtual one when it is all there is) is `detect::preferred`.
//!
//! Nothing here tells Steam's keystrokes from real ones: SDL gives no such mark, so no key is ever dropped as an
//! echo, and keyboard use alone is never taken for a grabbed pad.

/// What the notice says
pub const NOTICE: &str = "Steam Input is controlling your pad: turn it off for this program in Steam, or close Steam";

/// Whether the notice is due: the setting is on, SDL reports a Steam virtual pad (the variable alone proves no device)
/// and no pad input has come through it
pub fn notice_due(pad_over_steam: bool, steam_pad_reported: bool, pad_input_seen: bool) -> bool {
    pad_over_steam && steam_pad_reported && !pad_input_seen
}

/// Whether Steam named its virtual pads' info file for this program (the variable SDL reads them from)
pub fn env_set() -> bool {
    std::env::var_os("SteamVirtualGamepadInfo").is_some()
}
