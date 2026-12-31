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

/// Where the squad's nav mesh is built (files under `src`): `mesh_sources` starts from them
pub const MESH_ROOTS: [&str; 3] = ["sim/tactical/mesh.rs", "sim/tactical/probe.rs", "sim/tactical/cache.rs"];

/// The files `mesh_sources` neither hashes nor follows, because what the mesh takes from them is
/// in the cache's key as data: the walk grid's builder (the key holds the grid's fingerprint), and
/// the game's state (`Sim`), which only holds the world, level, doors, ladders and visibility the
/// mesh reads (their own files are followed where the mesh's code names them). Nor the men's walk in
/// file, their team's pace and their posts, which the characters' own files name and no mesh is built
/// by: through them the whole of the squad's play would count
pub const MESH_INPUTS: [&str; 6] = ["net/tactics/mod.rs", "sim/mod.rs", "sim/squad/follow.rs", "sim/pace.rs", "sim/terrorist/team.rs", "sim/terrorist/post.rs"];

/// Where the squad's walk grid is built and kept, for its own table (src/sim/nav/store.rs): the
/// files are found from these as the mesh's are, `MESH_INPUTS` left out alike
pub const GRID_ROOTS: [&str; 2] = ["sim/nav.rs", "sim/nav/store.rs"];

/// The library's files (under `src`, as `a/b.rs`) whose code the squad's nav mesh is built by,
/// sorted: a change of their hash (`mesh_code`) has a test in src/sim/tactical/cache.rs ask for
/// the meshes to be compared again. They are found, not listed: `MESH_ROOTS`,
/// then every file the code of a file found names (a path from `crate::`, `super::`, `self::` or
/// one of its own child modules, `use` lists included; not its tests), but `MESH_INPUTS`. A file
/// whose code is only reached through a value's methods, named by no path, is not found.
pub fn mesh_sources(src: &std::path::Path) -> Vec<String> {
    sources_from(src, &MESH_ROOTS)
}

/// `mesh_sources` from other roots
pub fn sources_from(src: &std::path::Path, roots: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut todo: Vec<String> = roots.iter().map(|f| f.to_string()).collect();
    while let Some(file) = todo.pop() {
        if found.contains(&file) {
            continue;
        }
        let text = std::fs::read(src.join(&file)).unwrap_or_default();
        for path in named_paths(&file, &text) {
            if let Some(next) = module_file(src, &path).filter(|f| !MESH_INPUTS.contains(&f.as_str()) && !found.contains(f)) {
                todo.push(next);
            }
        }
        found.push(file);
    }
    found.sort();
    found
}

/// The file under `src` of the module a path from the crate's root names: its longest start that
/// is a module of its own (`a/b.rs` or `a/b/mod.rs`)
fn module_file(src: &std::path::Path, path: &[String]) -> Option<String> {
    (1..=path.len()).rev().find_map(|n| {
        let base = path[..n].join("/");
        [format!("{base}.rs"), format!("{base}/mod.rs")].into_iter().find(|f| src.join(f).is_file())
    })
}

/// The module path of `file` (`sim/nav.rs` and `sim/nav/mod.rs` are `sim::nav`; lib.rs the crate's root)
fn module_of(file: &str) -> Vec<String> {
    let mut path: Vec<String> = file.trim_end_matches(".rs").split('/').map(String::from).collect();
    if path.last().is_some_and(|l| l == "mod" || l == "lib") {
        path.pop();
    }
    path
}

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The word of `code` at `j`
fn word_at(code: &[u8], j: usize) -> &[u8] {
    &code[j..j + code[j..].iter().take_while(|&&b| ident_byte(b)).count()]
}

/// Where the next thing but blanks is in `code` from `j`
fn skip_space(code: &[u8], j: usize) -> usize {
    j + code[j..].iter().take_while(|b| b.is_ascii_whitespace()).count()
}

/// `text` with its comments, string and character literals made blanks, and its `#[cfg(test)]`
/// modules cut out
fn code_only(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, n: usize| out.extend(std::iter::repeat_n(b' ', n));
    while i < text.len() {
        let rest = &text[i..];
        let after_ident = i > 0 && ident_byte(text[i - 1]) && !(text[i - 1] == b'b' && (i < 2 || !ident_byte(text[i - 2])));
        let end = if rest.starts_with(b"//") {
            rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len())
        } else if rest.starts_with(b"/*") {
            let (mut depth, mut j) = (0, 0);
            while j < rest.len() {
                if rest[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if rest[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            j
        } else if rest[0] == b'r' && !after_ident && rest[1..].iter().position(|&b| b != b'#').is_some_and(|h| rest[1 + h] == b'"') {
            let hashes = rest[1..].iter().take_while(|&&b| b == b'#').count();
            let close: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
            let from = 2 + hashes;
            rest[from..].windows(close.len()).position(|w| w == close.as_slice()).map_or(rest.len(), |k| from + k + close.len())
        } else if rest[0] == b'"' {
            let mut j = 1;
            while j < rest.len() && rest[j] != b'"' {
                j += if rest[j] == b'\\' { 2 } else { 1 };
            }
            (j + 1).min(rest.len())
        } else if rest[0] == b'\'' && rest.get(1) == Some(&b'\\') {
            // An escape: the character after the backslash, then up to the closing quote
            rest.get(3..).and_then(|r| r.iter().position(|&b| b == b'\'')).map_or(rest.len(), |k| k + 4)
        } else if rest[0] == b'\'' && rest.get(2) == Some(&b'\'') {
            3
        } else {
            out.push(rest[0]);
            i += 1;
            continue;
        };
        blank(&mut out, end);
        i += end;
    }
    // The test modules: `#[cfg(test)]`, then `mod name {` to its closing brace
    let mut i = 0;
    while let Some(at) = out[i..].windows(12).position(|w| w == b"#[cfg(test)]").map(|k| i + k) {
        let mut j = skip_space(&out, at + 12);
        if out[j..].starts_with(b"pub") {
            j += 3;
            if out[j..].starts_with(b"(") {
                j += out[j..].iter().position(|&b| b == b')').map_or(0, |k| k + 1);
            }
            j = skip_space(&out, j);
        }
        let module = out[j..].starts_with(b"mod") && !out.get(j + 3).is_some_and(|&b| ident_byte(b));
        if module {
            j = skip_space(&out, j + 3);
            j = skip_space(&out, j + word_at(&out, j).len());
        }
        if !module || out.get(j) != Some(&b'{') {
            i = at + 12;
            continue;
        }
        let mut depth = 0;
        let mut k = j;
        while k < out.len() {
            match out[k] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        let end = (k + 1).min(out.len());
        out[at..end].fill(b' ');
        i = end;
    }
    out
}

/// The paths (from the crate's root) the code of `file` names: each path that starts with
/// `crate`, `super`, `self` or a child module the file declares (`mod name;`), a `use` list's
/// branches each on its own
fn named_paths(file: &str, text: &[u8]) -> Vec<Vec<String>> {
    let code = code_only(text);
    let here = module_of(file);
    // The child modules: `mod name;`
    let mut children: Vec<String> = Vec::new();
    for j in 0..code.len() {
        if code[j..].starts_with(b"mod") && (j == 0 || !ident_byte(code[j - 1])) && code.get(j + 3).is_some_and(|b| b.is_ascii_whitespace()) {
            let k = skip_space(&code, j + 3);
            let name = word_at(&code, k);
            if !name.is_empty() && code.get(skip_space(&code, k + name.len())) == Some(&b';') {
                children.push(String::from_utf8_lossy(name).into_owned());
            }
        }
    }
    // A use tree from `j`: a word, then `::` and a tree, or a `{ tree, ... }` list, or `*`
    fn tree(code: &[u8], j: usize) -> (Vec<Vec<String>>, usize) {
        let j = skip_space(code, j);
        if code.get(j) == Some(&b'{') {
            let (mut all, mut k) = (Vec::new(), j + 1);
            loop {
                k = skip_space(code, k);
                match code.get(k) {
                    None => return (all, k),
                    Some(b'}') => return (all, k + 1),
                    Some(b',') => k += 1,
                    Some(_) => {
                        let (branches, next) = tree(code, k);
                        if next == k {
                            return (all, k);
                        }
                        all.extend(branches);
                        k = next;
                    }
                }
            }
        }
        if code.get(j) == Some(&b'*') {
            return (vec![Vec::new()], j + 1);
        }
        let n = word_at(code, j).len();
        if n == 0 {
            return (vec![Vec::new()], j);
        }
        let word = String::from_utf8_lossy(&code[j..j + n]).into_owned();
        let k = skip_space(code, j + n);
        if code[k..].starts_with(b"::") {
            let (rest, end) = tree(code, k + 2);
            return (rest.into_iter().map(|r| std::iter::once(word.clone()).chain(r).collect()).collect(), end);
        }
        (vec![vec![word]], j + n)
    }
    let mut paths = Vec::new();
    for j in 0..code.len() {
        // A path's first word: not inside a word, and not after `::`
        if !ident_byte(code[j]) || (j > 0 && (ident_byte(code[j - 1]) || code[j - 1] == b':')) {
            continue;
        }
        let first = String::from_utf8_lossy(word_at(&code, j)).into_owned();
        let after = skip_space(&code, j + first.len());
        if !code[after..].starts_with(b"::") || !(["crate", "super", "self"].contains(&first.as_str()) || children.contains(&first)) {
            continue;
        }
        for path in tree(&code, j).0 {
            let mut root = if path[0] == "crate" { Vec::new() } else { here.clone() };
            let mut rest = path.into_iter().skip_while(|w| w == "crate").peekable();
            while let Some(w) = rest.next_if(|w| w == "super" || w == "self") {
                if w == "super" {
                    root.pop();
                }
            }
            root.extend(rest.filter(|w| w != "self"));
            paths.push(root);
        }
    }
    paths
}

/// FNV-1a over each of `mesh_sources`' names and code, in order: its comments, texts, test
/// modules and blanks apart, so that only a change of what runs counts
pub fn mesh_code(src: &std::path::Path) -> u64 {
    code_hash(src, mesh_sources(src))
}

/// The hash of the grid's code (`GRID_ROOTS`)
pub fn grid_code(src: &std::path::Path) -> u64 {
    code_hash(src, sources_from(src, &GRID_ROOTS))
}

/// The hash of the code of `files` under `src`, comments, strings and test modules left out
fn code_hash(src: &std::path::Path, files: Vec<String>) -> u64 {
    let files: Vec<(String, Vec<u8>)> = files.into_iter().map(|f| {
        let code = code_only(&std::fs::read(src.join(&f)).unwrap_or_default());
        let words: Vec<&[u8]> = code.split(u8::is_ascii_whitespace).filter(|w| !w.is_empty()).collect();
        (f, words.join(&b' '))
    }).collect();
    let parts: Vec<&[u8]> = files.iter().flat_map(|(f, t)| [f.as_bytes(), t.as_slice()]).collect();
    fnv(&parts)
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
    #[test]
    fn the_mesh_code_covers_every_file_its_build_names() {
        let src = std::path::Path::new("src");
        let files = mesh_sources(src);
        println!("hashed for the mesh ({}): {files:?}", files.len());
        // The mesh's own files, and those their code calls on: the floors' rays (combat.rs) and
        // the rooms' sides (map.rs) among them
        for f in ["sim/tactical/mesh.rs", "sim/tactical/probe.rs", "sim/tactical/cache.rs", "sim/nav.rs", "collision.rs",
            "visibility.rs", "door.rs", "combat.rs", "map.rs", "ladder.rs", "glass.rs", "cxp.rs", "level.rs"] {
            assert!(files.iter().any(|x| x == f), "{f} is not hashed: {files:?}");
        }
        // Not the whole game: what the key holds as data, the squad's play, the menus
        for f in MESH_INPUTS.into_iter().chain(["sim/squad.rs", "sim/tactical/rooms.rs", "sim/tactical/mod.rs", "shell/mod.rs", "main.rs"]) {
            assert!(!files.iter().any(|x| x == f), "{f} is hashed: {files:?}");
        }
        assert!(files.windows(2).all(|w| w[0] < w[1]), "sorted, once each");
        assert!(files.iter().all(|f| src.join(f).is_file()));
    }

    #[test]
    fn a_files_named_paths_are_its_codes_not_its_comments_strings_or_tests() {
        let text = br###"//! See crate::shell for the menus
use crate::map::{self, Map, rooms::{Room, Rooms}};
use super::probe::*;
mod child;
mod inline { }
/* crate::ui::nothing /* nested */ crate::ui::still */
fn f() -> &'static str {
    let c = '"'; let q = '\''; let e = '\\';
    let s = "crate::lobby::not \" crate::lobby::still";
    let r = r##"crate::hud::not "# crate::hud::still"##;
    child::go(crate::combat::ray_triangle(self::here(), super::super::up()));
    inline::x();
    "done"
}
#[cfg(test)]
mod tests {
    use crate::net::setup::build_sim;
}
"###;
        let paths: Vec<String> = named_paths("sim/tactical/mesh.rs", text).into_iter().map(|p| p.join("::")).collect();
        let want = ["map", "map::Map", "map::rooms::Room", "map::rooms::Rooms", "sim::tactical::probe", "sim::tactical::mesh::child::go",
            "combat::ray_triangle", "sim::tactical::mesh::here", "sim::up"];
        assert_eq!(paths, want);
    }

    #[test]
    fn a_comment_or_a_test_changed_is_no_change_of_the_mesh_code() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(MESH_ROOTS[0]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let hash = |text: &str| {
            std::fs::write(&file, text).unwrap();
            mesh_code(tmp.path())
        };
        let plain = hash("fn a() -> u32 {\n    1\n}\n");
        assert_eq!(plain, hash("/// Says what it does\nfn a() -> u32 {\n    1 // and why\n}\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\n"));
        assert_ne!(plain, hash("fn a() -> u32 {\n    2\n}\n"));
    }

    #[test]
    fn the_build_stamps_the_mesh_codes_hash() {
        assert_eq!(env!("RR_TACTICAL_CODE"), format!("{:016x}", mesh_code(std::path::Path::new("src"))));
    }
}
