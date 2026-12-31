//! Made-up small programs, one table each; strange files end in a refusal or an empty file.

use super::*;

const DATA: u32 = 0x40_4000;
const TEXT: u32 = 0x40_1000;
const TEXT_SIZE: usize = 0x2000;

/// A made-up program: one code section, one data section
pub(crate) struct Program {
    code: Vec<u8>,
    data: Vec<u8>,
}

impl Program {
    pub(crate) fn new() -> Program {
        // the data starts with a zero so the first text starts clean
        let mut p = Program { code: Vec::new(), data: vec![0; 4] };
        p.func(&[push(0), push(0)].concat());
        p
    }

    /// A text of the data section, each on a word of its own
    fn text(&mut self, s: &str) -> u32 {
        let at = DATA + self.data.len() as u32;
        self.data.extend(s.bytes());
        self.data.push(0);
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        at
    }

    fn words(&mut self, words: &[u32]) -> u32 {
        let at = DATA + self.data.len() as u32;
        words.iter().for_each(|w| self.data.extend(w.to_le_bytes()));
        at
    }

    fn here(&self) -> u32 {
        TEXT + self.code.len() as u32
    }

    /// A function of `body` and a return, padded after
    fn func(&mut self, body: &[u8]) -> u32 {
        let at = self.here();
        self.code.extend(body);
        self.code.push(0xC3);
        self.code.extend([0xCC; 8]);
        at
    }

    /// A function of `before`, a call of `to` and a return
    fn caller(&mut self, before: &[u8], to: u32) -> u32 {
        let after = self.here() + before.len() as u32 + 5;
        let call = [&[0xE8][..], &to.wrapping_sub(after).to_le_bytes()].concat();
        self.func(&[before, &call].concat())
    }

    pub(crate) fn file(&self) -> Vec<u8> {
        let mut d = vec![0u8; 0x400];
        d[0..2].copy_from_slice(b"MZ");
        d[0x3C] = 0x40;
        d[0x40..0x44].copy_from_slice(b"PE\0\0");
        d[0x46] = 2;
        d[0x54] = 0xE0;
        d[0x58 + 28..0x58 + 32].copy_from_slice(&0x40_0000u32.to_le_bytes());
        let size = self.data.len().next_multiple_of(0x200);
        let sections = [(b".text\0\0\0", TEXT - 0x40_0000, TEXT_SIZE, 0x400), (b".data\0\0\0", DATA - 0x40_0000, size, 0x400 + TEXT_SIZE)];
        for (k, (name, va, size, raw)) in sections.into_iter().enumerate() {
            let o = 0x58 + 0xE0 + 40 * k;
            d[o..o + 8].copy_from_slice(name);
            for (at, v) in [(8, size as u32), (12, va), (16, size as u32), (20, raw as u32)] {
                d[o + at..o + at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let mut code = self.code.clone();
        assert!(code.len() <= TEXT_SIZE);
        code.resize(TEXT_SIZE, 0xCC);
        d.extend(code);
        let mut data = self.data.clone();
        data.resize(size, 0);
        d.extend(data);
        d
    }
}

fn push(v: u32) -> Vec<u8> {
    [&[0x68][..], &v.to_le_bytes()].concat()
}

/// What follows the file's head, and the same from the Python when this machine has one
fn made(p: &Program) -> String {
    let data = p.file();
    let text = tables(&data, "made.exe").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("made.exe");
    std::fs::write(&exe, &data).unwrap();
    let out = dir.path().join("tables.toml");
    let tool = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/exe_tables.py");
    match std::process::Command::new("python3").arg("-I").arg(tool).arg("--exe").arg(&exe).arg("--out").arg(&out).output() {
        Ok(ran) => {
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(text, std::fs::read_to_string(&out).unwrap(), "the Python says otherwise");
        }
        Err(e) => eprintln!("SKIPPED: no python3 to compare with ({e})"),
    }
    let head = format!("# Generated from the user's own program file. Do not commit.\n\n[source]\nexe_sha256 = \"{}\"\nbuild = \"made.exe\"\n", crate::sha256::hex(&data));
    text.strip_prefix(&head).unwrap_or_else(|| panic!("{text}")).to_string()
}

fn splash(loads: usize, one_function: bool) -> Program {
    let mut p = Program::new();
    let loading = p.text("x_loading.bmp");
    let (fail, win) = (p.text("X_DbFail.bmp"), p.text("X_DbWin.bmp"));
    p.text("DefaultSplash.spl");
    p.text("test.spl");
    for _ in 0..loads {
        p.func(&push(loading));
    }
    if one_function {
        p.func(&[push(fail), push(win)].concat());
    } else {
        p.func(&push(fail));
        p.func(&push(win));
    }
    p
}

#[test]
fn the_splash_names_are_those_the_code_loads_once() {
    assert_eq!(
        made(&splash(1, true)),
        "\n[splash]\nloading = \"x_loading.bmp\"\nfail = \"X_DbFail.bmp\"\nwin = \"X_DbWin.bmp\"\ndefault_list = \"DefaultSplash.spl\"\ntest_list = \"test.spl\"\n"
    );
    assert_eq!(made(&splash(2, false)), "\n[splash]\ndefault_list = \"DefaultSplash.spl\"\ntest_list = \"test.spl\"\n");
}

/// Tracks 26, 27 and 31 to 33 on the disk folder; the calls pick 6-7, 26-27 and 31-33
fn music(planner: bool) -> Program {
    let mut p = Program::new();
    let mut table = [0u32; 34];
    for n in [26, 27, 31, 32, 33] {
        table[n] = p.text(&format!("\\track{n}.wav"));
    }
    let base = p.words(&table);
    let director = p.func(&[&[0xB8][..], &base.to_le_bytes()].concat());
    let load = |reg: u8, at: u32| [&[0x8B, reg][..], &at.to_le_bytes()].concat();
    // mov ecx/edx, [eax + setting]
    let calls: Vec<u32> = (0..3u32).map(|k| p.caller(&[load(0x88, 0x100 + 8 * k), load(0x90, 0x104 + 8 * k), vec![0x6A, 5]].concat(), director)).collect();
    let store = |at: u32, v: u32| [&[0xC7, 0x81][..], &at.to_le_bytes(), &v.to_le_bytes()].concat();
    let mut ctor = [store(0x100, 6), store(0x104, 7), store(0x108, 26), store(0x10C, 27)].concat();
    // mov edi, 31; mov [ecx + 0x110], edi; xor edx, edx; mov edx, 33 ; mov [ecx + 0x114], edx
    ctor.extend([0xBF, 31, 0, 0, 0, 0x89, 0xB9, 0x10, 1, 0, 0]);
    ctor.extend([0x31, 0xD2, 0xBA, 33, 0, 0, 0, 0x89, 0x91, 0x14, 1, 0, 0]);
    p.func(&ctor);
    if planner {
        let plan = p.text("mission.pln");
        p.caller(&push(plan), calls[1]);
    }
    p
}

#[test]
fn the_music_calls_are_told_apart() {
    let tracks = "\n[music]\nwav_tracks = [26, 27, 31, 32, 33]\n";
    assert_eq!(made(&music(true)), format!("{tracks}sting = [31, 33]\nplanning = [26, 27]\ngame = [6, 7]\n"));
    assert_eq!(made(&music(false)), tracks, "with no planning screen no range is guessed");
}

#[test]
fn the_credits_slides_have_their_names_and_times() {
    let mut p = Program::new();
    let short: Vec<u32> = (0..3).map(|k| p.text(&format!("credits_{k}.bmp"))).collect();
    let long: Vec<u32> = (1..3).map(|k| p.text(&format!("credits_{k:02}.bmp"))).collect();
    let short = p.words(&short);
    let long = p.words(&long);
    p.words(&[0]);
    let first = p.words(&[10000, 10000, 20000, 0]);
    let second = p.words(&[30000, 40000, 0]);
    p.func(&[push(short), push(long), push(first), push(second)].concat());
    assert_eq!(
        made(&p),
        "\n[credits]\nshort = [{ bitmap = \"credits_0\", ms = 10000 }, { bitmap = \"credits_1\", ms = 10000 }, { bitmap = \"credits_2\", ms = 20000 }]\nlong = [{ bitmap = \"credits_01\", ms = 30000 }, { bitmap = \"credits_02\", ms = 40000 }]\n"
    );
}

#[test]
fn the_mission_types_of_both_forms() {
    let mut later = Program::new();
    for s in ["*_asl.asl", "*_lwf.lwf", "CMW_ASSAULT", "CMW_LONE_WOLF", "CMW_OTHER"] {
        later.text(s);
    }
    assert_eq!(made(&later), "\n[missions]\ntypes = [{ key = \"CMW_LONE_WOLF\", ext = \"lwf\" }, { key = \"CMW_ASSAULT\", ext = \"asl\" }]\n");
    let mut plain = Program::new();
    for s in ["*.mis", "*.tht", "SPM_TERRORIST_HUNT", "SPM_TERRORIST_HUNT_TT"] {
        plain.text(s);
    }
    assert_eq!(made(&plain), "\n[missions]\ntypes = [{ key = \"SPM_TERRORIST_HUNT\", ext = \"tht\" }]\n");
}

#[test]
fn the_training_groups_last_first() {
    let mut p = Program::new();
    for s in ["TUT_GRP_B", "TUT_GRP_A", "TUT_GRP_TWICE", "TUT_GRP_TWICE"] {
        p.text(s);
    }
    assert_eq!(made(&p), "\n[tutorials]\ngroups = [\"TUT_GRP_A\", \"TUT_GRP_B\"]\n");
}

#[test]
fn a_program_with_none_of_it_says_only_what_it_was_made_from() {
    assert_eq!(made(&Program::new()), "");
}

#[test]
fn a_file_that_is_no_program_is_an_error() {
    let noise: Vec<u8> = (0..100_000u32).map(|k| (k.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    let whole = splash(1, true).file();
    for data in [&b""[..], b"MZ", b"not the game", &noise, &whole[..0x80]] {
        assert!(tables(data, "x.exe").is_err(), "{} bytes", data.len());
    }
    // cut anywhere and bent anywhere it ends, in an error or a file
    for cut in (0..whole.len()).step_by(211) {
        let _ = tables(&whole[..cut], "x.exe");
    }
    for k in (0..whole.len().min(0x400)).step_by(3) {
        let mut bent = whole.clone();
        bent[k] ^= 0xA5;
        let _ = tables(&bent, "x.exe");
    }
}

#[test]
fn a_table_with_no_end_or_too_many_names_is_left_out() {
    // slide tables that go on far past any game's
    let mut p = Program::new();
    let name = p.text("credits_0.bmp");
    let names = p.words(&vec![name; 5000]);
    p.words(&[0]);
    let times = p.words(&vec![10000; 5000]);
    p.func(&[push(names), push(times)].concat());
    let text = tables(&p.file(), "x.exe").unwrap();
    assert!(!text.contains("[credits]"), "{text}");
    // patterns that cannot be paired with the many keys: no search that never ends
    let mut p = Program::new();
    for k in 0..40u8 {
        let e = format!("{}{}", char::from(b'a' + k / 26), char::from(b'a' + k % 26));
        p.text(&format!("*_{e}.{e}"));
    }
    p.text("*_q.q");
    for k in 0..80 {
        p.text(&format!("CMW_AAAAAAAAAAAAAAAAAAAAAAAAAAABABCDEFGHIJKLMNOPQRSTUVWXYZ_{}", "X".repeat(k % 7)));
    }
    let start = std::time::Instant::now();
    let text = tables(&p.file(), "x.exe").unwrap();
    assert!(start.elapsed().as_secs() < 10 && !text.contains("[missions]"), "{text}");
}
