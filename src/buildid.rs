//! The build's ID: what results, dumps and `live.json` say about which code ran.
//!
//! The ID has to name OUR code. A build machine's clone sits at upstream's commit and gets our
//! changes as an uncommitted patch, so its own `HEAD` says nothing. `tools/remote.sh` therefore
//! passes the source checkout's `git describe --always --dirty` in `RR_BUILD_ID`; without it
//! (a plain `cargo build`) the ID is the checkout's `HEAD` plus, when the tree has changes, a
//! hash of them. `build.rs` includes this file, so what it stamps is tested here.

/// FNV-1a: the same answer on every machine
pub fn fnv(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &b in *part {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        // Where one part ends and the next begins counts
        h = (h ^ 0xff).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The ID to stamp. `env` is `RR_BUILD_ID`, `head` the checkout's short commit, and `changes` the
/// text of its uncommitted changes (empty when the tree is clean).
pub fn choose(env: Option<&str>, head: Option<&str>, changes: &[u8]) -> Option<String> {
    if let Some(id) = env.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(id.to_string());
    }
    let head = head.map(str::trim).filter(|s| !s.is_empty())?;
    if changes.is_empty() {
        return Some(head.to_string());
    }
    Some(format!("{head}-dirty.{:06x}", fnv(&[changes]) & 0xff_ffff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_env_var_wins_and_is_used_as_given() {
        assert_eq!(choose(Some("cd84d97-dirty.1a2b3c"), Some("83cf276"), b"a patch").as_deref(), Some("cd84d97-dirty.1a2b3c"));
        assert_eq!(choose(Some("  "), Some("83cf276"), b"").as_deref(), Some("83cf276"), "a blank one is none");
    }

    #[test]
    fn a_patch_over_upstream_is_not_upstreams_id() {
        let id = choose(None, Some("83cf276"), b"diff --git a/src/x.rs b/src/x.rs\n+changed\n").unwrap();
        assert_ne!(id, "83cf276");
        assert!(id.starts_with("83cf276-dirty."), "{id}");
        assert_eq!(choose(None, Some("83cf276"), b"").as_deref(), Some("83cf276"), "a clean tree is its commit");
        assert_eq!(choose(None, None, b"x"), None, "without git there is no ID");
    }

    #[test]
    fn different_changes_give_different_ids() {
        let a = choose(None, Some("83cf276"), b"one patch").unwrap();
        let b = choose(None, Some("83cf276"), b"another patch").unwrap();
        assert_ne!(a, b);
        assert_eq!(a, choose(None, Some("83cf276"), b"one patch").unwrap());
    }
}
