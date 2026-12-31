//! Strange files: refused, never a panic, never a hang. The tests with real program files are in
//! tests/menus_make.rs.

use super::*;

/// A PE file of one code section and one data section, filled by `code`
fn small_program(code: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 0x400];
    d[0] = b'M';
    d[1] = b'Z';
    d[0x3C] = 0x40;
    d[0x40..0x44].copy_from_slice(b"PE\0\0");
    d[0x46] = 2; // sections
    d[0x54] = 0xE0; // optional header size
    d[0x58 + 28..0x58 + 32].copy_from_slice(&0x40_0000u32.to_le_bytes());
    for (k, (name, va, size, raw)) in [(b".text\0\0\0", 0x1000u32, 0x1000u32, 0x400u32), (b".data\0\0\0", 0x2000, 0x200, 0x1400)].into_iter().enumerate() {
        let o = 0x58 + 0xE0 + 40 * k;
        d[o..o + 8].copy_from_slice(name);
        for (at, v) in [(8, size), (12, va), (16, size), (20, raw)] {
            d[o + at..o + at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let mut text = code.to_vec();
    text.resize(0x1000, 0xCC);
    d.extend(text);
    d.extend(vec![0; 0x200]);
    d
}

/// The same numbers on every run
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut s = seed | 1;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 24) as u8
        })
        .collect()
}

fn refused(data: &[u8]) -> Refusal {
    match extract(data, "x.exe") {
        Err(r) => r,
        Ok(_) => panic!("a strange file made a menus file"),
    }
}

#[test]
fn files_that_are_no_programs_are_refused() {
    for data in [&b""[..], b"not the game", b"MZ", &[0xFF; 64], &noise(1, 100_000)] {
        assert_eq!(refused(data), Refusal::Unreadable("not a PE file".into()));
    }
}

#[test]
fn a_program_that_is_not_the_game_is_reported_not_guessed() {
    let r = refused(&small_program(b"\xc3"));
    let Refusal::NotFound { missing, wanted } = &r else { panic!("{r:?}") };
    // the two that only need a data section are found in any program
    assert_eq!(missing.len(), *wanted - 2);
    let report = r.report("Other.exe");
    assert!(report.starts_with(&format!("Other.exe: {} of {wanted} things not found, nothing written:\n  api.OP_NEW", wanted - 2)), "{report}");
    assert!(report.contains("\n  main_menu.ctor"));
}

#[test]
fn cut_and_random_programs_never_crash_it() {
    let whole = small_program(&noise(2, 0x1000));
    for cut in (0..whole.len()).step_by(137) {
        refused(&whole[..cut]);
    }
    for seed in 3..40 {
        refused(&small_program(&noise(seed, 0x1000)));
        let mut bent = whole.clone();
        for (k, b) in noise(seed, 64).chunks(4).enumerate() {
            let at = usize::from(u16::from_le_bytes([b[0], b[1]])) % 0x200;
            bent[at] = b[2] ^ k as u8;
        }
        refused(&bent);
    }
}

#[test]
fn a_section_that_claims_to_be_huge_is_held_to_the_file() {
    let mut d = small_program(b"\xc3");
    for at in [8, 16] {
        let o = 0x58 + 0xE0 + at;
        d[o..o + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    refused(&d);
}
