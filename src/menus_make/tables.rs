//! The small tables of the game's program file: tools/exe_tables.py in Rust, so no Python is
//! needed. It writes the same file byte for byte; the Python stays as the second opinion, and a
//! change to a finder there is made here too.
//!
//! No table is at a fixed address: each is found by a text the program holds once and checked by
//! its shape. A table that is not found is left out of the file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::image::Image;
use super::index::Index;
use super::x86::{Insn, Opd, EAX, ECX, EDX};

/// The most entries a list of slides has: a longer run of names or times is no table
const MOST_SLIDES: u32 = 1024;
/// The most mission patterns and string keys paired: far more than any build's
const MOST_PATTERNS: usize = 64;
const MOST_KEYS: usize = 4096;

/// A value as the tables file writes it
enum V {
    Int(i64),
    Str(String),
    List(Vec<V>),
    Table(Vec<(&'static str, V)>),
}

type Body = Vec<(&'static str, V)>;

/// The text of the tables file of the program file `data`, whose file name is `exe_name`. An error
/// is a file that cannot be read as a program: no table is made from it.
pub fn tables(data: &[u8], exe_name: &str) -> Result<String, String> {
    // a fault in this code on a strange file must not take the launcher or the game with it
    let unreadable = || "it could not be read".to_string();
    std::panic::catch_unwind(|| {
        if data.len() as u64 > super::MOST_FILE {
            return Err("the file is far larger than any build of the game".to_string());
        }
        let img = Image::read_file(data)?;
        let ix = Index::new(&img)?;
        let finders: [(&str, fn(&Index) -> Body); 5] = [("splash", splash), ("music", music), ("credits", credits), ("missions", missions), ("tutorials", tutorials)];
        let mut out = format!("# Generated from the user's own program file. Do not commit.\n\n[source]\nexe_sha256 = {}\nbuild = {}\n", quoted(&crate::sha256::hex(data)), quoted(exe_name));
        for (name, find) in finders {
            // a finder that fails drops only its own table
            let Ok(body) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| find(&ix))) else {
                eprintln!("{name}: not read");
                continue;
            };
            if body.is_empty() {
                continue;
            }
            out.push_str(&format!("\n[{name}]\n"));
            for (key, v) in body {
                out.push_str(&format!("{key} = "));
                write(&mut out, &v);
                out.push('\n');
            }
        }
        Ok(out)
    })
    .unwrap_or_else(|_| Err(unreadable()))
}

fn quoted(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            c if c.is_ascii_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write(out: &mut String, v: &V) {
    match v {
        V::Int(n) => out.push_str(&n.to_string()),
        V::Str(s) => out.push_str(&quoted(s)),
        V::List(all) => {
            out.push('[');
            for (k, v) in all.iter().enumerate() {
                out.push_str(if k > 0 { ", " } else { "" });
                write(out, v);
            }
            out.push(']');
        }
        V::Table(all) => {
            out.push_str("{ ");
            for (k, (key, v)) in all.iter().enumerate() {
                out.push_str(if k > 0 { ", " } else { "" });
                out.push_str(&format!("{key} = "));
                write(out, v);
            }
            out.push_str(" }");
        }
    }
}

// ---------------------------------------------------------------- texts

/// The texts `matching` holds for, as (address, text) in address order
fn literals<'x>(ix: &'x Index, matching: impl Fn(&str) -> bool) -> Vec<(u32, &'x str)> {
    let mut out: Vec<(u32, &str)> = ix.string_at.iter().filter(|(_, s)| matching(s)).map(|(&a, s)| (a, s.as_str())).collect();
    out.sort_unstable();
    out
}

/// `literals` the program holds once
fn once<'x>(ix: &'x Index, matching: impl Fn(&str) -> bool) -> Vec<(u32, &'x str)> {
    literals(ix, matching).into_iter().filter(|(_, s)| ix.unique(s).is_some()).collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `s` without `tail`, the case of letters not counting
fn without<'s>(s: &'s str, tail: &str) -> Option<&'s str> {
    let at = s.len().checked_sub(tail.len())?;
    s.get(at..).filter(|t| t.eq_ignore_ascii_case(tail)).map(|_| &s[..at])
}

/// `s` without `head`, the case of letters not counting
fn after<'s>(s: &'s str, head: &str) -> Option<&'s str> {
    s.get(..head.len()).filter(|h| h.eq_ignore_ascii_case(head)).map(|_| &s[head.len()..])
}

/// The digits of `<head><digits><tail>`
fn numbered<'s>(s: &'s str, head: &str, tail: &str) -> Option<&'s str> {
    without(after(s, head)?, tail).filter(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))
}

/// `<head>` then capitals and underscores
fn key(s: &str, head: &str) -> bool {
    s.strip_prefix(head).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
}

// ---------------------------------------------------------------- splash

/// The default picture names (the loading screen's, and the debrief's for a lost and a won
/// mission) and the default splash list. A name found twice, or not at all, is left out
fn splash(ix: &Index) -> Body {
    let one = |tail: &str| {
        // the picture the code loads by name, not one only a table of names points at
        let hits: Vec<&str> = once(ix, |s| without(s, tail).is_some()).into_iter().filter(|&(a, _)| ix.code_refs(a).len() == 1).map(|(_, s)| s).collect();
        match hits[..] {
            [s] => Some(s),
            _ => None,
        }
    };
    let loading = one("_loading.bmp");
    let (mut fail, mut win) = (one("_DbFail.bmp"), one("_DbWin.bmp"));
    // the debrief's two pictures are chosen in one function
    if let (Some(f), Some(w)) = (fail, win) {
        let used = ix.funcs_using(f);
        if used.is_empty() || used != ix.funcs_using(w) {
            (fail, win) = (None, None);
        }
    }
    let mut out = Body::new();
    for (k, v) in [("loading", loading), ("fail", fail), ("win", win)] {
        out.extend(v.map(|v| (k, V::Str(v.to_string()))));
    }
    let lists = once(ix, |s| without(s, ".spl").is_some_and(|n| !n.is_empty() && n.chars().all(word)));
    for (k, head) in [("default_list", "default"), ("test_list", "test")] {
        let hits: Vec<&str> = lists.iter().map(|l| l.1).filter(|s| after(s, head).is_some()).collect();
        if let [s] = hits[..] {
            out.push((k, V::Str(s.to_string())));
        }
    }
    out
}

// ---------------------------------------------------------------- music

/// The sound files of the music folder and the three music calls' ranges.
///
/// The folder's files are named by a table of pointers, entry NN at base + 4 * NN. The one function
/// that loads that base is the music director; the functions that call it are the three music
/// calls, each loading two settings (the first and the last track it picks from) and pushing a
/// priority. The call the planning screen's function makes is the planning music; of the other
/// two, the one whose range lies in the sound files is the sting, the other the game's music
fn music(ix: &Index) -> Body {
    let mut wavs: BTreeMap<u64, u32> = BTreeMap::new();
    for (a, s) in once(ix, |s| numbered(s, "\\track", ".wav").is_some()) {
        if let Some(n) = numbered(s, "\\track", ".wav").and_then(|d| d.parse::<u32>().ok()) {
            wavs.insert(n.into(), a);
        }
    }
    if wavs.is_empty() {
        return Body::new();
    }
    let ints = |all: &[i64]| V::List(all.iter().map(|&n| V::Int(n)).collect());
    let mut out = vec![("wav_tracks", V::List(wavs.keys().map(|&n| V::Int(n as i64)).collect()))];
    if let Some((sting, planning, game)) = music_ranges(ix, &wavs) {
        out.extend([("sting", ints(&sting)), ("planning", ints(&planning)), ("game", ints(&game))]);
    }
    out
}

type Range = [i64; 2];

fn music_ranges(ix: &Index, wavs: &BTreeMap<u64, u32>) -> Option<(Range, Range, Range)> {
    let pointers = ix.data_pointers_of(&wavs.values().copied().collect());
    let bases: BTreeSet<i64> = wavs.iter().filter_map(|(&n, a)| match pointers.get(a).map(Vec::as_slice) {
        Some(&[p]) => Some(i64::from(p) - 4 * n as i64),
        _ => None,
    }).collect();
    let base = only(bases.into_iter())?;
    let loads_base = |i: &Insn| i.ops().iter().any(|o| match *o {
        Opd::Imm(v) => v == base,
        Opd::Mem { disp, .. } => i64::from(disp as u32) == base,
        _ => false,
    });
    let director = only(ix.functions().filter(|(_, body)| body.iter().any(loads_base)).map(|f| f.0))?;
    // each call with the two settings it loads
    let mut calls: Vec<(u32, [u32; 2])> = Vec::new();
    for w in ix.callers_of(director) {
        let mut disps = Vec::new();
        let mut priorities = 0;
        for i in ix.body(w) {
            match (i.op, i.at(0), i.at(1)) {
                ("mov", Opd::Reg(..), Opd::Mem { base: Some(EAX), disp, width: 4, .. }) if disp >= 0x100 => disps.push(disp as u32),
                ("push", Opd::Imm(_), _) => priorities += 1,
                _ => {}
            }
        }
        if let ([a, b], 1) = (&disps[..], priorities) {
            calls.push((w, [*a.min(b), *a.max(b)]));
        }
    }
    if calls.len() != 3 {
        return None;
    }
    let stores = settings_stores(ix, &calls.iter().flat_map(|c| c.1).collect())?;
    let range = |c: &(u32, [u32; 2])| -> Range { [stores[&c.1[0]], stores[&c.1[1]]] };
    // the planning screen's own function (it names its plan file) calls the planning music
    let names_a_plan = |f: u32| ix.body(f).iter().flat_map(Insn::ops).any(|o| match *o {
        Opd::Imm(v) => u32::try_from(v).ok().and_then(|v| ix.string_at.get(&v)).is_some_and(|s| without(s, ".pln").is_some()),
        _ => false,
    });
    let planning = only(calls.iter().filter(|c| ix.callers_of(c.0).into_iter().any(names_a_plan)))?;
    // of the other two, the sting picks from sound files, the game's music from the disc
    let rest: Vec<_> = calls.iter().filter(|c| c.0 != planning.0).collect();
    let sting = only(rest.iter().filter(|c| {
        let [lo, hi] = range(c);
        (lo..=hi).all(|n| u64::try_from(n).is_ok_and(|n| wavs.contains_key(&n)))
    }))?;
    let game = rest.iter().find(|c| c.0 != sting.0)?;
    Some((range(sting), range(planning), range(game)))
}

/// The item of a list of exactly one
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// The value each of `disps` is set to by the one function that sets all of them (the settings
/// constructor); None when no function or several do. The values are the constants stored, or the
/// constant a register was given a few instructions before (the constructor is straight-line code)
fn settings_stores(ix: &Index, disps: &HashSet<u32>) -> Option<HashMap<u32, i64>> {
    only(ix.functions().filter_map(|(_, body)| {
        let mut got: HashMap<u32, Vec<Option<i64>>> = HashMap::new();
        let mut regs: [Option<i64>; 8] = [None; 8];
        for i in body {
            if i.op == "call" {
                for r in [EAX, ECX, EDX] {
                    regs[usize::from(r)] = None;
                }
                continue;
            }
            if let ("mov", Opd::Mem { disp, width: 4, .. }) = (i.op, i.at(0)) {
                if disps.contains(&(disp as u32)) {
                    let v = match i.at(1) {
                        Opd::Imm(v) => Some(v),
                        Opd::Reg(r, _) => regs.get(usize::from(r)).copied().flatten(),
                        _ => None,
                    };
                    got.entry(disp as u32).or_default().push(v);
                }
            }
            if let Opd::Reg(r, _) = i.at(0) {
                let Some(held) = regs.get_mut(usize::from(r)) else { continue };
                match (i.op, i.at(1)) {
                    ("mov", Opd::Imm(v)) => *held = Some(v),
                    ("xor", other) if other == i.at(0) => *held = Some(0),
                    ("push" | "cmp" | "test", _) => {}
                    _ => *held = None,
                }
            }
        }
        if got.len() != disps.len() {
            return None;
        }
        got.into_iter().map(|(d, v)| match v[..] {
            [Some(v)] => Some((d, v)),
            _ => None,
        }).collect()
    }))
}

// ---------------------------------------------------------------- credits

/// The text a table's entry `k` points at
fn entry(img: &Image, table: u32, k: u32) -> Option<String> {
    img.cstr(img.u32(table.wrapping_add(4 * k)).unwrap_or(0))
}

/// A name with its digits alike
fn shape(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect()
}

/// How many names a table of slide pictures holds: pointers to names alike but for their digits.
/// None for a table with no end
fn slide_count(img: &Image, table: u32) -> Option<u32> {
    let like = shape(&entry(img, table, 0).unwrap_or_default());
    (0..=MOST_SLIDES).find(|&n| !entry(img, table, n).is_some_and(|name| !name.is_empty() && shape(&name) == like))
}

/// A duration: whole tenths of a second, in milliseconds
fn a_time(img: &Image, va: u32) -> bool {
    img.u32(va).is_some_and(|v| (1000..=600_000).contains(&v) && v % 100 == 0)
}

/// How many durations follow one another from `va`. None for a run with no end
fn times_run(img: &Image, va: u32) -> Option<u32> {
    (0..=MOST_SLIDES).find(|&n| !a_time(img, va.wrapping_add(4 * n)))
}

/// The credits slides. The program keeps its slide pictures as tables of pointers to names
/// `credits_N.bmp` (a short list and a longer one, laid one after the other) and the times, in
/// milliseconds, as tables of numbers; the one function that loads the tables holds both.
///
/// The number of slides of a list is the length of its table of times (a list's names end where the
/// next list's begin), so a name whose pointer is broken does not cut the list short: that slide
/// keeps its time and has no name (it shows no picture)
fn credits(ix: &Index) -> Body {
    let img = ix.img;
    let wanted = literals(ix, |s| numbered(s, "credits_", ".bmp").is_some()).iter().map(|l| l.0).collect();
    let names: HashSet<u32> = ix.data_pointers_of(&wanted).into_values().flatten().collect();
    if names.is_empty() {
        return Body::new();
    }
    // the function that loads the most of the names, and whether another loads as many
    let mut best: Option<(usize, Vec<u32>)> = None;
    let mut tied = false;
    for (_, body) in ix.functions() {
        let mut seen = Vec::new();
        let mut have = HashSet::new();
        for o in body.iter().flat_map(Insn::ops) {
            let v = match *o {
                Opd::Imm(v) => u32::try_from(v).ok(),
                Opd::Mem { base: None, disp, .. } => Some(disp as u32),
                _ => None,
            };
            if let Some(v) = v {
                if img.mapped(v) && !img.is_code(v) && have.insert(v) {
                    seen.push(v);
                }
            }
        }
        let mine = seen.iter().filter(|v| names.contains(v)).count();
        let most = best.as_ref().map_or(0, |b| b.0);
        if mine > most {
            (best, tied) = (Some((mine, seen)), false);
        } else if mine > 0 && mine == most {
            tied = true;
        }
    }
    let Some((_, seen)) = best.filter(|_| !tied) else { return Body::new() };
    let mut starts: Vec<u32> = seen.iter().copied().filter(|v| names.contains(v)).collect();
    starts.sort_unstable();
    // one table of times for each list of names, and no other table of numbers
    let no_text = |v: u32| img.u32(v).is_some_and(|w| img.cstr(w).is_none_or(|s| s.is_empty()));
    let mut times: Vec<u32> = seen.iter().copied().filter(|&v| !names.contains(&v) && no_text(v) && a_time(img, v)).collect();
    times.sort_unstable();
    if starts.len() > 2 || times.len() != starts.len() {
        return Body::new();
    }
    let mut counts = Vec::new();
    for (k, (&st, &tt)) in starts.iter().zip(&times).enumerate() {
        let (Some(have), Some(mut n)) = (slide_count(img, st), times_run(img, tt)) else { return Body::new() };
        if let Some(&next) = starts.get(k + 1) {
            n = n.min((next - st) / 4);
        }
        if have == 0 || n < have {
            return Body::new();
        }
        counts.push(n);
    }
    let mut out = Body::new();
    for (((key, st), tt), n) in ["short", "long"].into_iter().zip(starts).zip(times).zip(counts) {
        let slides = (0..n).map(|k| {
            let name = entry(img, st, k).unwrap_or_default();
            let bitmap = if numbered(&name, "credits_", ".bmp").is_some() { without(&name, ".bmp").unwrap_or("") } else { "" };
            V::Table(vec![("bitmap", V::Str(bitmap.to_string())), ("ms", V::Int(img.u32(tt.wrapping_add(4 * k)).unwrap_or(0).into()))])
        });
        out.push((key, V::List(slides.collect())));
    }
    out
}

// ---------------------------------------------------------------- missions

/// The custom mission types. Two forms are known.
///
/// Later builds hold a search pattern for each type's mission files (`*_asl.asl`) in a run of the
/// pool, and a string key for each type (`CMW_ASSAULT`) in another, both in the order of the list
/// the screen shows (the last first). A key belongs to a pattern when the extension's letters are
/// among its letters, in order; the types are the one way of pairing patterns with keys that keeps
/// both runs in the same order.
///
/// Rogue Spear holds a plain pattern (`*.tht`) next to `*.mis`, and its keys are `SPM_*`: a pattern
/// belongs to the one key (not a tooltip's or a help's) the extension's letters fit.
///
/// Anything less certain is left out
fn missions(ix: &Index) -> Body {
    let mut types = missions_later(ix);
    if types.is_empty() {
        types = missions_plain(ix);
    }
    if types.is_empty() {
        return Body::new();
    }
    let types = types.into_iter().map(|(k, e)| V::Table(vec![("key", V::Str(k.to_string())), ("ext", V::Str(e.to_string()))]));
    vec![("types", V::List(types.collect()))]
}

fn fits(ext: &str, name: &str) -> bool {
    let mut letters = name.chars().map(|c| c.to_ascii_lowercase()).filter(char::is_ascii_lowercase);
    ext.chars().all(|c| letters.any(|l| l == c))
}

/// (key, extension), in the list's order
fn missions_later<'x>(ix: &'x Index) -> Vec<(&'x str, &'x str)> {
    let extension = |s: &'x str| {
        let (a, b) = s.strip_prefix("*_")?.split_once('.')?;
        (!a.is_empty() && a.chars().all(word) && a.eq_ignore_ascii_case(b)).then_some(a)
    };
    let exts: Vec<&str> = once(ix, |s| s.starts_with("*_")).into_iter().filter_map(|(_, s)| extension(s)).collect();
    let keys: Vec<&str> = once(ix, |s| key(s, "CMW_")).into_iter().map(|k| k.1).collect();
    if exts.is_empty() || exts.len() > MOST_PATTERNS || keys.len() > MOST_KEYS {
        return Vec::new();
    }
    // ways[k][j]: how many ways (2 stands for more) the patterns from k on go with keys from j on
    let mut ways = vec![vec![0u8; keys.len() + 1]; exts.len() + 1];
    ways[exts.len()].fill(1);
    let takes: Vec<Vec<bool>> = exts.iter().map(|e| keys.iter().map(|k| fits(e, &k[4..])).collect()).collect();
    for k in (0..exts.len()).rev() {
        for j in (0..keys.len()).rev() {
            let with = if takes[k][j] { ways[k + 1][j + 1] } else { 0 };
            ways[k][j] = (ways[k][j + 1] + with).min(2);
        }
    }
    if ways[0][0] != 1 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut j = 0;
    for (k, &ext) in exts.iter().enumerate() {
        while !(takes[k][j] && ways[k + 1][j + 1] > 0) {
            j += 1;
        }
        out.push((keys[j], ext));
        j += 1;
    }
    out.reverse();
    out
}

fn missions_plain<'x>(ix: &'x Index) -> Vec<(&'x str, &'x str)> {
    let order = literals(ix, |_| true);
    let keys: Vec<&str> = once(ix, |s| key(s, "SPM_") && !s.ends_with("_TT") && !s.ends_with("_HELP")).into_iter().map(|k| k.1).collect();
    let patterns: Vec<(&str, bool)> = order
        .iter()
        .enumerate()
        .filter_map(|(k, &(_, s))| {
            let ext = s.strip_prefix("*.").filter(|e| e.len() == 3 && *e != "mis" && e.bytes().all(|c| c.is_ascii_lowercase()))?;
            ix.unique(s)?;
            let near = [k.checked_sub(1), Some(k + 1)];
            Some((ext, near.into_iter().flatten().any(|j| order.get(j).is_some_and(|o| o.1 == "*.mis"))))
        })
        .filter(|p| p.1)
        .collect();
    if patterns.len() > MOST_PATTERNS || keys.len() > MOST_KEYS {
        return Vec::new();
    }
    patterns.into_iter().filter_map(|(ext, _)| Some((only(keys.iter().copied().filter(|k| fits(ext, &k[4..])))?, ext))).collect()
}

// ---------------------------------------------------------------- tutorials

/// The training groups' string keys, as the program lists them (the pool holds them last group
/// first)
fn tutorials(ix: &Index) -> Body {
    let keys: Vec<V> = once(ix, |s| key(s, "TUT_GRP_")).into_iter().rev().map(|k| V::Str(k.1.to_string())).collect();
    if keys.is_empty() {
        return Body::new();
    }
    vec![("groups", V::List(keys))]
}

#[cfg(test)]
pub(crate) mod tests;
